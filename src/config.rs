use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use tauri::{AppHandle, Manager};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct XAccountConfig {
    pub handle: String,
    pub enabled: bool,
    #[serde(default)]
    pub label: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub x_accounts: Vec<XAccountConfig>,
    pub currencies: Vec<String>,
    pub impacts: Vec<String>,
    pub date_range: String, // "upcoming" | "today" | "tomorrow" | "week"
    pub notify_enabled: bool,
    pub notify_release: bool,
    pub notify_minutes_before: i64,
    pub notify_impacts: Vec<String>,
    pub pinned: bool,
    pub x_refresh_secs: u64,
    pub calendar_refresh_secs: u64,
    pub x_fetch_mode: String, // "combined" | "profiles"
    pub active_tab: String,   // "calendar" | "earnings" | "feed" | "split"
    pub autostart_initialized: bool, // start with Windows was switched on once; the user decides after that
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            x_accounts: vec![
                XAccountConfig {
                    handle: "FirstSquawk".into(),
                    enabled: true,
                    label: Some("Breaking FX & Macro".into()),
                },
                XAccountConfig {
                    handle: "DeItaone".into(),
                    enabled: true,
                    label: Some("Walter Bloomberg".into()),
                },
                XAccountConfig {
                    handle: "KobeissiLetter".into(),
                    enabled: true,
                    label: Some("Global Markets".into()),
                },
                XAccountConfig {
                    handle: "WatcherGuru".into(),
                    enabled: true,
                    label: Some("Market Alerts".into()),
                },
                XAccountConfig {
                    handle: "financialjuice".into(),
                    enabled: true,
                    label: Some("FinancialJuice".into()),
                },
            ],
            currencies: vec![
                "USD".into(),
                "EUR".into(),
                "GBP".into(),
                "TRY".into(),
                "JPY".into(),
                "AUD".into(),
                "CAD".into(),
                "CHF".into(),
                "CNY".into(),
            ],
            impacts: vec!["high".into(), "medium".into(), "low".into(), "holiday".into()],
            date_range: "upcoming".into(),
            notify_enabled: true,
            notify_release: true,
            notify_minutes_before: 15,
            notify_impacts: vec!["high".into()],
            pinned: false,
            x_refresh_secs: 90,
            calendar_refresh_secs: 120,
            x_fetch_mode: "combined".into(),
            active_tab: "calendar".into(),
            autostart_initialized: false,
        }
    }
}

pub fn app_data_path(app: &AppHandle) -> PathBuf {
    let dir = app
        .path()
        .app_data_dir()
        .unwrap_or_else(|_| PathBuf::from("."));
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn config_file_path(app: &AppHandle) -> PathBuf {
    app_data_path(app).join("config.json")
}

pub fn load_config(app: &AppHandle) -> AppConfig {
    let path = config_file_path(app);
    if let Ok(raw) = fs::read_to_string(&path) {
        if let Ok(mut cfg) = serde_json::from_str::<AppConfig>(&raw) {
            cfg.x_refresh_secs = cfg.x_refresh_secs.clamp(45, 600);
            cfg.calendar_refresh_secs = cfg.calendar_refresh_secs.clamp(60, 900);
            cfg.notify_minutes_before = cfg.notify_minutes_before.clamp(1, 120);
            return cfg;
        }
    }
    let cfg = AppConfig::default();
    let _ = save_config(app, &cfg);
    cfg
}

pub fn save_config(app: &AppHandle, cfg: &AppConfig) -> Result<(), String> {
    let path = config_file_path(app);
    let json = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    fs::write(path, json).map_err(|e| e.to_string())
}

pub fn sanitize_handle(raw: &str) -> Option<String> {
    let trimmed = raw
        .trim()
        .trim_start_matches("https://x.com/")
        .trim_start_matches("http://x.com/")
        .trim_start_matches("https://twitter.com/")
        .trim_start_matches("http://twitter.com/")
        .trim_start_matches('@')
        .split('/')
        .next()
        .unwrap_or("")
        .split('?')
        .next()
        .unwrap_or("")
        .trim();

    if trimmed.is_empty() || trimmed.len() > 30 {
        return None;
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return None;
    }
    Some(trimmed.to_string())
}

#[cfg(test)]
mod tests {
    use super::sanitize_handle;

    #[test]
    fn sanitizes_handles_and_urls() {
        assert_eq!(sanitize_handle("@FirstSquawk"), Some("FirstSquawk".into()));
        assert_eq!(sanitize_handle("https://x.com/DeItaone?s=20"), Some("DeItaone".into()));
        assert_eq!(sanitize_handle("https://twitter.com/KobeissiLetter/status/123"), Some("KobeissiLetter".into()));
        assert_eq!(sanitize_handle("  Watcher_Guru  "), Some("Watcher_Guru".into()));
        assert_eq!(sanitize_handle(""), None);
        assert_eq!(sanitize_handle("bad handle!"), None);
    }
}

