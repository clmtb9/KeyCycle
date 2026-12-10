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
        Self(Arc::new(Mutex::new(Inner { child: None, status: "stopped".into(), port: 4001 })))
    }
}

#[derive(Serialize)]
pub struct ConfigView {
    config: RouterConfig,
    has_key: HashMap<String, bool>,
    status: String,
}

#[derive(Clone, Serialize)]
pub struct ModelCheck {
    id: String,
    model: String,
    valid: Option<bool>,
    message: String,
}

#[derive(Serialize)]
pub struct ModelVerification {
    models: Vec<ModelCheck>,
    recommended_model: Option<String>,
}

#[derive(Clone)]
enum ModelListError {
    RejectedCredentials,
    Unavailable(String),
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
            if let Some(data) = l.strip_prefix("[keycycle-event] ") {
                match serde_json::from_str::<serde_json::Value>(data) {
                    Ok(event) => { let _ = app.emit("proxy-observation", event); }
                    Err(e) => { let _ = app.emit("proxy-log", format!("[app] Observation invalide : {e}")); }
                }
                continue;
            }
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

fn parse_model_ids(provider: &str, body: &serde_json::Value) -> Option<Vec<String>> {
    let (list_key, id_key) = if provider == "gemini" {
        ("models", "name")
    } else {
        ("data", "id")
    };
    let entries = body.get(list_key)?.as_array()?;
    Some(
        entries
            .iter()
            .filter(|entry| {
                provider != "gemini"
                    || entry
                        .get("supportedGenerationMethods")
                        .and_then(serde_json::Value::as_array)
                        .map_or(true, |methods| {
                            methods
                                .iter()
                                .any(|method| method.as_str() == Some("generateContent"))
                        })
            })
            .filter_map(|entry| entry.get(id_key)?.as_str().map(str::to_owned))
            .collect(),
    )
}

fn parameter_count(model: &str) -> u32 {
    let bytes = model.as_bytes();
    for (start, byte) in bytes.iter().enumerate() {
        if !byte.is_ascii_digit() {
            continue;
        }
        let mut end = start;
        while end < bytes.len() && bytes[end].is_ascii_digit() {
            end += 1;
        }
        if bytes
            .get(end)
            .is_some_and(|suffix| suffix.eq_ignore_ascii_case(&b'b'))
        {
            if let Ok(count) = model[start..end].parse() {
                return count;
            }
        }
    }
    0
}

fn normalized_model_id<'a>(provider: &str, model: &'a str) -> &'a str {
    if provider == "gemini" {
        model.strip_prefix("models/").unwrap_or(model)
    } else {
        model
    }
}

fn best_coding_model(models: &[String]) -> Option<String> {
    models
        .iter()
        .filter(|model| {
            let name = model.to_lowercase();
            ![
                "embedding",
                "whisper",
                "transcribe",
                "speech",
                "audio",
                "moderation",
                "guard",
            ]
            .iter()
            .any(|token| name.contains(token))
        })
        .max_by_key(|model| {
            let name = model.to_lowercase();
            let coding_specialized = ["codestral", "coder", "starcoder", "deepseek-coder", "code-"]
                .iter()
                .any(|token| name.contains(token));
            let high_capability = [
                "latest",
                "pro",
                "max",
                "ultra",
                "large",
                "reasoning",
                "gpt-oss",
            ]
            .iter()
            .any(|token| name.contains(token));
            (
                coding_specialized,
                high_capability,
                parameter_count(&name),
                name,
            )
        })
        .cloned()
}

async fn list_provider_models(
    provider: &str,
    api_key: &str,
) -> Result<Vec<String>, ModelListError> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .build()
        .map_err(|_| ModelListError::Unavailable("Client HTTP indisponible".into()))?;

    let request = match provider {
        "gemini" => client
            .get("https://generativelanguage.googleapis.com/v1beta/models")
            .query(&[("pageSize", "1000")])
            .header("x-goog-api-key", api_key),
        "mistral" => client
            .get("https://api.mistral.ai/v1/models")
            .bearer_auth(api_key),
        "groq" => client
            .get("https://api.groq.com/openai/v1/models")
            .bearer_auth(api_key),
        "cerebras" => client
            .get("https://api.cerebras.ai/v1/models")
            .bearer_auth(api_key),
        _ => {
            return Err(ModelListError::Unavailable(format!(
                "Vérification non prise en charge pour {provider}"
            )))
        }
    };

    let response = request
        .send()
        .await
        .map_err(|_| ModelListError::Unavailable(format!("API {provider} injoignable")))?;
    if response.status() == reqwest::StatusCode::UNAUTHORIZED
        || response.status() == reqwest::StatusCode::FORBIDDEN
    {
        return Err(ModelListError::RejectedCredentials);
    }
    if !response.status().is_success() {
        return Err(ModelListError::Unavailable(format!(
            "API {provider}: HTTP {}",
            response.status()
        )));
    }

    let body = response
        .text()
        .await
        .map_err(|_| ModelListError::Unavailable("Réponse API illisible".into()))?;
    let body: serde_json::Value = serde_json::from_str(&body)
        .map_err(|_| ModelListError::Unavailable("Réponse API JSON invalide".into()))?;
    parse_model_ids(provider, &body)
        .ok_or_else(|| ModelListError::Unavailable("Liste de modèles absente".into()))
}

fn validate_model(
    model: &crate::config_gen::ModelEntry,
    result: &Result<Vec<String>, ModelListError>,
) -> ModelCheck {
    let Some((provider, requested_model)) = model.litellm_model.split_once('/') else {
        return ModelCheck {
            id: model.id.clone(),
            model: model.litellm_model.clone(),
            valid: None,
            message: "Format attendu : fournisseur/modèle".into(),
        };
    };

    let listed = match result {
        Ok(models) => models,
        Err(ModelListError::RejectedCredentials) => {
            return ModelCheck {
                id: model.id.clone(),
                model: model.litellm_model.clone(),
                valid: Some(false),
                message: "Clé API refusée par le fournisseur".into(),
            }
        }
        Err(ModelListError::Unavailable(message)) => {
            return ModelCheck {
                id: model.id.clone(),
                model: model.litellm_model.clone(),
                valid: None,
                message: message.clone(),
            }
        }
    };
    let requested_model = normalized_model_id(provider, requested_model);
    let found = listed
        .iter()
        .any(|id| normalized_model_id(provider, id) == requested_model);

    ModelCheck {
        id: model.id.clone(),
        model: model.litellm_model.clone(),
        valid: Some(found),
        message: if found {
            "Modèle disponible".into()
        } else {
            "Modèle absent de la liste du fournisseur".into()
        },
    }
}

async fn validate_models(
    models: &[crate::config_gen::ModelEntry],
    api_keys: &[(String, String)],
) -> ModelVerification {
    let mut checks = Vec::with_capacity(models.len());
    let mut model_lists: HashMap<(String, String), Result<Vec<String>, ModelListError>> =
        HashMap::new();
    for model in models {
        let (provider, _) = model.litellm_model.split_once('/').unwrap_or(("", ""));
        let cache_key = (provider.to_owned(), model.env_var.clone());
        if !model_lists.contains_key(&cache_key) {
            let api_key = api_keys
                .iter()
                .find(|(env_var, _)| env_var == &model.env_var)
                .map(|(_, key)| key.as_str());
            let result = if provider.is_empty() {
                Err(ModelListError::Unavailable(
                    "Format attendu : fournisseur/modèle".into(),
                ))
            } else if let Some(api_key) = api_key {
                list_provider_models(provider, api_key).await
            } else {
                Err(ModelListError::Unavailable("Clé API absente".into()))
            };
            model_lists.insert(cache_key.clone(), result);
        }
        checks.push(validate_model(
            model,
            model_lists
                .get(&cache_key)
                .expect("model list is cached before validation"),
        ));
    }
    let candidates: Vec<String> = model_lists
        .iter()
        .filter_map(|((provider, _), result)| {
            result.as_ref().ok().map(|models| {
                models
                    .iter()
                    .map(|model| {
                        format!("{provider}/{}", normalized_model_id(provider, model))
                    })
                    .collect::<Vec<_>>()
            })
        })
        .flatten()
        .collect();
    ModelVerification {
        models: checks,
        recommended_model: best_coding_model(&candidates),
    }
}

#[tauri::command]
pub async fn verify_models(config: RouterConfig) -> Result<ModelVerification, String> {
    let env_vars: Vec<String> = config
        .models
        .iter()
        .map(|model| model.env_var.clone())
        .collect();
    let api_keys = secrets::collect_secrets(&env_vars);
    Ok(validate_models(&config.models, &api_keys).await)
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
    let active: Vec<_> = cfg.models.iter().filter(|m| m.enabled).cloned().collect();
    if active.is_empty() {
        return Err("Aucun modèle actif".into());
    }
    let vars: Vec<String> = active.iter().map(|m| m.env_var.clone()).collect();
    let secrets_v = secrets::collect_secrets(&vars);
    let missing_keys: Vec<_> = active
        .iter()
        .filter(|model| {
            !secrets_v
                .iter()
                .any(|(env_var, _)| env_var == &model.env_var)
        })
        .map(|model| model.litellm_model.as_str())
        .collect();
    if !missing_keys.is_empty() {
        return Err(format!(
            "Clé API manquante pour : {}",
            missing_keys.join(", ")
        ));
    }
    let verification = validate_models(&active, &secrets_v).await;
    let invalid: Vec<_> = verification
        .models
        .iter()
        .filter(|check| check.valid == Some(false))
        .map(|check| format!("{} ({})", check.model, check.message))
        .collect();
    if !invalid.is_empty() {
        return Err(format!(
            "Vérification des modèles échouée : {}",
            invalid.join(", ")
        ));
    }
    for check in verification
        .models
        .iter()
        .filter(|check| check.valid.is_none())
    {
        let _ = app.emit(
            "proxy-log",
            format!(
                "[app] Modèle {} non vérifié : {}",
                check.model, check.message
            ),
        );
    }
    if let Some(recommended_model) = verification.recommended_model.as_deref() {
        let _ = app.emit(
            "proxy-log",
            format!(
                "[app] Meilleure recommandation disponible pour la programmation : {}",
                recommended_model
            ),
        );
    }
    if TcpListener::bind(("127.0.0.1", cfg.port)).is_err() {
        return Err(format!("Le port {} est déjà utilisé", cfg.port));
    }
    let yaml = config_gen::generate_yaml(&dir, &cfg)?;
    let bin = if cfg.litellm_path.trim().is_empty() { "litellm".to_string() } else { cfg.litellm_path.clone() };

    let mut cmd = Command::new(&bin);
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_google_and_openai_compatible_model_lists() {
        let google = json!({
            "models": [
                { "name": "models/gemini-chat", "supportedGenerationMethods": ["generateContent"] },
                { "name": "models/gemini-embedding", "supportedGenerationMethods": ["embedContent"] }
            ]
        });
        assert_eq!(
            parse_model_ids("gemini", &google).unwrap(),
            vec!["models/gemini-chat"]
        );

        let openai_compatible = json!({ "data": [{ "id": "openai/gpt-oss-120b" }] });
        assert_eq!(
            parse_model_ids("cerebras", &openai_compatible).unwrap(),
            vec!["openai/gpt-oss-120b"]
        );
    }

    #[test]
    fn ranks_code_specialists_before_general_models() {
        let candidates = vec![
            "mistral-large-latest".into(),
            "codestral-latest".into(),
            "open-coder-32b".into(),
        ];
        assert_eq!(best_coding_model(&candidates).as_deref(), Some("codestral-latest"));

        let general = vec![
            "cerebras/gpt-oss-20b".into(),
            "groq/openai/gpt-oss-120b".into(),
        ];
        assert_eq!(
            best_coding_model(&general).as_deref(),
            Some("groq/openai/gpt-oss-120b")
        );
    }
}
