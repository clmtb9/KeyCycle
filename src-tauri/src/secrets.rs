use keyring::Entry;

const SERVICE: &str = "litellm-local-router";

fn entry(var: &str) -> Result<Entry, String> {
    Entry::new(SERVICE, var).map_err(|e| e.to_string())
}

pub fn set_api_key(var: &str, value: &str) -> Result<(), String> {
    if value.trim().is_empty() {
        return Err("Clé vide".into());
    }
    entry(var)?.set_password(value.trim()).map_err(|e| e.to_string())
}

pub fn has_api_key(var: &str) -> bool {
    matches!(entry(var).and_then(|e| e.get_password().map_err(|e| e.to_string())), Ok(s) if !s.is_empty())
}

pub fn delete_api_key(var: &str) -> Result<(), String> {
    match entry(var)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

/// Lit les secrets uniquement au lancement du sous-processus.
pub fn collect_secrets(vars: &[String]) -> Vec<(String, String)> {
    vars.iter()
        .filter_map(|v| entry(v).ok()?.get_password().ok().map(|s| (v.clone(), s)))
        .collect()
}
