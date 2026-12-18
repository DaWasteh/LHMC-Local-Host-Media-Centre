use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppPrefs {
    pub theme: String,
    pub minimize_to_tray_on_close: bool,
    pub start_minimized: bool,
    pub log_level_filter: String,
}

impl Default for AppPrefs {
    fn default() -> Self {
        Self {
            theme: "dark".to_string(),
            minimize_to_tray_on_close: true,
            start_minimized: false,
            log_level_filter: "all".to_string(),
        }
    }
}

impl AppPrefs {
    pub fn prefs_path(workdir: &Path) -> PathBuf {
        workdir.join("data").join("server-app-prefs.json")
    }

    pub fn load(workdir: &Path) -> Self {
        let path = Self::prefs_path(workdir);
        if let Ok(raw) = std::fs::read_to_string(path) {
            let clean = raw.trim_start_matches('\u{feff}');
            if let Ok(mut parsed) = serde_json::from_str::<AppPrefs>(clean) {
                if parsed.theme != "light" && parsed.theme != "dark" {
                    parsed.theme = "dark".to_string();
                }
                return parsed;
            }
        }
        Self::default()
    }

    pub fn save(&self, workdir: &Path) -> std::io::Result<()> {
        let path = Self::prefs_path(workdir);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".to_string());
        std::fs::write(path, json)
    }
}
