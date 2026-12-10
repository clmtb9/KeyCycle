use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{fs, path::{Path, PathBuf}};

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ModelEntry {
    pub id: String,
    pub model_name: String,
    pub litellm_model: String,
    pub env_var: String,
    pub rpm: u32,
    pub enabled: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Fallback {
    pub from: String,
    pub to: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct RouterConfig {
    pub port: u16,
    pub litellm_path: String,
    pub models: Vec<ModelEntry>,
    pub routing_strategy: String,
    pub num_retries: u32,
    pub allowed_fails: u32,
    pub cooldown_time: u32,
    pub enable_pre_call_checks: bool,
    pub fallbacks: Vec<Fallback>,
}

fn m(id: &str, name: &str, model: &str, env: &str, rpm: u32) -> ModelEntry {
    ModelEntry {
        id: id.into(),
        model_name: name.into(),
        litellm_model: model.into(),
        env_var: env.into(),
        rpm,
        enabled: false,
    }
}

impl Default for RouterConfig {
    fn default() -> Self {
        Self {
            port: 4001,
            litellm_path: "litellm".into(),
            models: vec![
                m("gemini", "code-gratuit", "gemini/gemini-2.5-flash-lite", "GEMINI_API_KEY", 10),
                m("mistral", "code-gratuit", "mistral/codestral-latest", "MISTRAL_API_KEY", 15),
                m("groq", "code-gratuit", "groq/openai/gpt-oss-120b", "GROQ_API_KEY", 30),
                m("cerebras", "code-secours", "cerebras/gpt-oss-120b", "CEREBRAS_API_KEY", 30),
            ],
            routing_strategy: "simple-shuffle".into(),
            num_retries: 2,
            allowed_fails: 3,
            cooldown_time: 60,
            enable_pre_call_checks: true,
            fallbacks: vec![Fallback { from: "code-gratuit".into(), to: vec!["code-secours".into()] }],
        }
    }
}

pub fn migrate_legacy_cerebras_model(cfg: &mut RouterConfig) -> bool {
    let mut migrated = false;
    for model in &mut cfg.models {
        if model.id == "cerebras"
            && matches!(
                model.litellm_model.as_str(),
                "cerebras/llama3.3-70b" | "cerebras/llama-3.3-70b"
            )
        {
            model.litellm_model = "cerebras/gpt-oss-120b".into();
            migrated = true;
        }
    }
    migrated
}

pub fn config_json_path(dir: &Path) -> PathBuf { dir.join("router_config.json") }
pub fn config_yaml_path(dir: &Path) -> PathBuf { dir.join("config.yaml") }

pub fn load(dir: &Path) -> RouterConfig {
    fs::read_to_string(config_json_path(dir))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save(dir: &Path, cfg: &RouterConfig) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let s = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    fs::write(config_json_path(dir), s).map_err(|e| e.to_string())
}

/// Génère config.yaml (modèles activés seulement, clés via os.environ/).
pub fn generate_yaml(dir: &Path, cfg: &RouterConfig) -> Result<PathBuf, String> {
    let active: Vec<&ModelEntry> = cfg.models.iter().filter(|x| x.enabled).collect();
    let model_list: Vec<Value> = active
        .iter()
        .map(|x| {
            json!({
                "model_name": x.model_name,
                "litellm_params": {
                    "model": x.litellm_model,
                    "api_key": format!("os.environ/{}", x.env_var),
                    "rpm": x.rpm
                }
            })
        })
        .collect();
    let has = |n: &str| active.iter().any(|x| x.model_name == n);
    let fallbacks: Vec<Value> = cfg
        .fallbacks
        .iter()
        .filter(|f| has(&f.from))
        .filter_map(|f| {
            let to: Vec<&String> = f.to.iter().filter(|t| has(t)).collect();
            if to.is_empty() { None } else { Some(json!({ f.from.clone(): to })) }
        })
        .collect();
    let mut rs = json!({
        "routing_strategy": cfg.routing_strategy,
        "num_retries": cfg.num_retries,
        "allowed_fails": cfg.allowed_fails,
        "cooldown_time": cfg.cooldown_time,
        "enable_pre_call_checks": cfg.enable_pre_call_checks,
    });
    if !fallbacks.is_empty() {
        rs["fallbacks"] = Value::Array(fallbacks);
    }
    let doc = json!({
        "model_list": model_list,
        "router_settings": rs,
        "litellm_settings": { "callbacks": ["keycycle_observer.observer"] }
    });
    let yaml = serde_yaml::to_string(&doc).map_err(|e| e.to_string())?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    fs::write(dir.join("keycycle_observer.py"), include_str!("keycycle_observer.py"))
        .map_err(|e| e.to_string())?;
    let p = config_yaml_path(dir);
    fs::write(&p, yaml).map_err(|e| e.to_string())?;
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_config_loads_the_packaged_observer() {
        let dir = std::env::temp_dir().join(format!(
            "keycycle-v2-config-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        let mut cfg = RouterConfig::default();
        cfg.models[0].enabled = true;
        let path = generate_yaml(&dir, &cfg).unwrap();
        let yaml: Value = serde_yaml::from_str(&fs::read_to_string(path).unwrap()).unwrap();
        assert_eq!(yaml["litellm_settings"]["callbacks"][0], "keycycle_observer.observer");
        assert_eq!(yaml["model_list"].as_array().unwrap().len(), 1);
        assert_eq!(
            fs::read_to_string(dir.join("keycycle_observer.py")).unwrap(),
            include_str!("keycycle_observer.py")
        );
        fs::remove_file(dir.join("config.yaml")).unwrap();
        fs::remove_file(dir.join("keycycle_observer.py")).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn migrates_the_legacy_cerebras_model_id() {
        let mut cfg = RouterConfig::default();
        let cerebras = cfg.models.iter_mut().find(|m| m.id == "cerebras").unwrap();
        cerebras.litellm_model = "cerebras/llama3.3-70b".into();

        assert!(migrate_legacy_cerebras_model(&mut cfg));
        assert_eq!(
            cfg.models
                .iter()
                .find(|m| m.id == "cerebras")
                .unwrap()
                .litellm_model,
            "cerebras/gpt-oss-120b"
        );
        assert!(!migrate_legacy_cerebras_model(&mut cfg));
    }
}
