use crate::{config_gen::{self, RouterConfig}, secrets};
use serde::Serialize;
use std::{collections::HashMap, net::TcpListener, path::PathBuf, process::Stdio, sync::Arc, time::Duration};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::{io::{AsyncBufReadExt, AsyncRead, BufReader}, process::{Child, Command}, sync::Mutex};

pub struct Inner {
    pub child: Option<Child>,
    pub status: String, // stopped | starting | running | error
    pub port: u16,
}

#[derive(Clone)]
pub struct ProxyState(pub Arc<Mutex<Inner>>);

impl ProxyState {
    pub fn new() -> Self {
        Self(Arc::new(Mutex::new(Inner { child: None, status: "stopped".into(), port: 4000 })))
    }
}

#[derive(Serialize)]
pub struct ConfigView {
    config: RouterConfig,
    has_key: HashMap<String, bool>,
    status: String,
}

fn data_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let d = app.path().app_data_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    Ok(d)
}

fn set_status(app: &AppHandle, inner: &mut Inner, s: &str) {
    inner.status = s.into();
    let _ = app.emit("proxy-status", s);
}

#[tauri::command]
pub async fn get_config(app: AppHandle, state: State<'_, ProxyState>) -> Result<ConfigView, String> {
    let dir = data_dir(&app)?;
    let mut config = config_gen::load(&dir);
    let migrated = config_gen::migrate_legacy_cerebras_model(&mut config);
    if migrated || !config_gen::config_json_path(&dir).exists() {
        config_gen::save(&dir, &config)?;
    }
    let has_key = config.models.iter().map(|m| (m.env_var.clone(), secrets::has_api_key(&m.env_var))).collect();
    let status = state.0.lock().await.status.clone();
    Ok(ConfigView { config, has_key, status })
}

#[tauri::command]
pub async fn save_config(app: AppHandle, config: RouterConfig) -> Result<(), String> {
    config_gen::save(&data_dir(&app)?, &config)
}

#[tauri::command]
pub fn set_api_key(env_var: String, value: String) -> Result<bool, String> {
    secrets::set_api_key(&env_var, &value)?;
    Ok(secrets::has_api_key(&env_var))
}

#[tauri::command]
pub fn delete_api_key(env_var: String) -> Result<bool, String> {
    secrets::delete_api_key(&env_var)?;
    Ok(secrets::has_api_key(&env_var))
}

fn pipe_logs<R: AsyncRead + Unpin + Send + 'static>(app: AppHandle, r: R) {
    tauri::async_runtime::spawn(async move {
        let mut lines = BufReader::new(r).lines();
        while let Ok(Some(l)) = lines.next_line().await {
            let _ = app.emit("proxy-log", l);
        }
    });
}

async fn health_ok(port: u16) -> bool {
    let c = match reqwest::Client::builder().timeout(Duration::from_secs(2)).build() {
        Ok(c) => c,
        Err(_) => return false,
    };
    for path in ["health/liveliness", "health"] {
        if let Ok(r) = c.get(format!("http://localhost:{port}/{path}")).send().await {
            // 401 = serveur vivant (health protégé par clé)
            if r.status().is_success() || r.status().as_u16() == 401 {
                return true;
            }
        }
    }
    false
}

#[tauri::command]
pub async fn start_proxy(app: AppHandle, state: State<'_, ProxyState>) -> Result<(), String> {
    let mut g = state.0.lock().await;
    if g.child.is_some() {
        return Err("Le proxy est déjà démarré".into());
    }
    let dir = data_dir(&app)?;
    let mut cfg = config_gen::load(&dir);
    if config_gen::migrate_legacy_cerebras_model(&mut cfg) {
        config_gen::save(&dir, &cfg)?;
    }
    let active: Vec<_> = cfg.models.iter().filter(|m| m.enabled).collect();
    if active.is_empty() {
        return Err("Aucun modèle actif".into());
    }
    let vars: Vec<String> = active.iter().map(|m| m.env_var.clone()).collect();
    let secrets_v = secrets::collect_secrets(&vars);
    if !active.iter().any(|m| secrets_v.iter().any(|(v, _)| v == &m.env_var)) {
        return Err("Aucun modèle actif n'a de clé API enregistrée".into());
    }
    if TcpListener::bind(("127.0.0.1", cfg.port)).is_err() {
        return Err(format!("Le port {} est déjà utilisé", cfg.port));
    }
    let yaml = config_gen::generate_yaml(&dir, &cfg)?;
    let bin = if cfg.litellm_path.trim().is_empty() { "litellm".to_string() } else { cfg.litellm_path.clone() };

    let mut cmd = Command::new(&bin);
    cmd.arg("--config").arg(&yaml).arg("--host").arg("127.0.0.1").arg("--port").arg(cfg.port.to_string())
        .envs(secrets_v)
        .env("LITELLM_DANGEROUSLY_PERMIT_WEAK_OR_UNSET_MASTER_KEY", "true")
        .env("PYTHONUNBUFFERED", "1")
        .env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8")
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = cmd.spawn().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            format!("Binaire '{bin}' introuvable. Installez-le (uv tool install 'litellm[proxy]') ou configurez le chemin.")
        } else {
            format!("Échec du lancement de '{bin}': {e}")
        }
    })?;
    if let Some(o) = child.stdout.take() { pipe_logs(app.clone(), o); }
    if let Some(e) = child.stderr.take() { pipe_logs(app.clone(), e); }
    g.child = Some(child);
    g.port = cfg.port;
    set_status(&app, &mut g, "starting");
    drop(g);

    // Superviseur : détecte la sortie du process et passe en "running" quand sain.
    let st = state.0.clone();
    let port = cfg.port;
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(800)).await;
            let status = {
                let mut g = st.lock().await;
                let Some(c) = g.child.as_mut() else { return };
                match c.try_wait() {
                    Ok(Some(code)) => {
                        g.child = None;
                        let ok = code.success();
                        let _ = app.emit("proxy-log", format!("[app] litellm terminé ({code})"));
                        set_status(&app, &mut g, if ok { "stopped" } else { "error" });
                        return;
                    }
                    Ok(None) => g.status.clone(),
                    Err(_) => return,
                }
            };
            if status == "starting" && health_ok(port).await {
                let mut g = st.lock().await;
                if g.child.is_some() && g.status == "starting" {
                    set_status(&app, &mut g, "running");
                }
            }
        }
    });
    Ok(())
}

pub async fn kill_child(state: &ProxyState) {
    let mut g = state.0.lock().await;
    if let Some(mut c) = g.child.take() {
        let _ = c.kill().await;
    }
}

#[tauri::command]
pub async fn stop_proxy(app: AppHandle, state: State<'_, ProxyState>) -> Result<(), String> {
    kill_child(&state).await;
    let mut g = state.0.lock().await;
    set_status(&app, &mut g, "stopped");
    Ok(())
}

#[tauri::command]
pub async fn check_health(state: State<'_, ProxyState>) -> Result<bool, String> {
    let (port, alive) = {
        let g = state.0.lock().await;
        (g.port, g.child.is_some())
    };
    Ok(alive && health_ok(port).await)
}
