use std::path::{Path, PathBuf};

pub fn clean_windows_path(p: &Path) -> PathBuf {
    let raw = p.to_string_lossy();
    if let Some(stripped) = raw.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{stripped}"));
    }
    if let Some(stripped) = raw.strip_prefix(r"\\?\") {
        return PathBuf::from(stripped);
    }
    p.to_path_buf()
}

pub fn format_autostart_command(exe_path: &Path, workdir: &Path, config_path: &Path) -> String {
    let exe = clean_windows_path(exe_path);
    let wd = clean_windows_path(workdir);
    let cfg = clean_windows_path(config_path);
    format!(
        "\"{}\" --minimized --workdir \"{}\" --config \"{}\"",
        exe.display(),
        wd.display(),
        cfg.display()
    )
}

#[cfg(target_os = "windows")]
mod platform {
    use std::path::Path;

    use anyhow::{Context, Result};
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE};
    use winreg::RegKey;

    use super::format_autostart_command;

    const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const VALUE_NAME: &str = "LHMCServer";

    pub fn is_enabled() -> bool {
        current_command().is_some()
    }

    pub fn current_command() -> Option<String> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let key = hkcu.open_subkey_with_flags(RUN_SUBKEY, KEY_READ).ok()?;
        let val: String = key.get_value(VALUE_NAME).ok()?;
        let trimmed = val.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    }

    pub fn set_enabled(enabled: bool, workdir: &Path, config_path: &Path) -> Result<()> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        if enabled {
            let (key, _) = hkcu
                .create_subkey_with_flags(RUN_SUBKEY, KEY_WRITE)
                .context("Windows-Autostart-Registryschlüssel konnte nicht geöffnet werden")?;
            let exe = std::env::current_exe()
                .context("Pfad der ausführbaren Datei konnte nicht ermittelt werden")?;
            let cmd = format_autostart_command(&exe, workdir, config_path);
            key.set_value(VALUE_NAME, &cmd)
                .context("Autostart-Eintrag konnte nicht in die Registry geschrieben werden")?;
        } else if let Ok(key) = hkcu.open_subkey_with_flags(RUN_SUBKEY, KEY_WRITE) {
            match key.delete_value(VALUE_NAME) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    return Err(e).context("Autostart-Eintrag konnte nicht entfernt werden");
                }
            }
        }
        Ok(())
    }
}

#[cfg(not(target_os = "windows"))]
mod platform {
    use std::path::{Path, PathBuf};

    use anyhow::Result;

    fn desktop_file_path() -> Option<PathBuf> {
        if let Ok(cfg) = std::env::var("XDG_CONFIG_HOME") {
            return Some(PathBuf::from(cfg).join("autostart/lhmc-server.desktop"));
        }
        std::env::var("HOME")
            .ok()
            .map(|h| PathBuf::from(h).join(".config/autostart/lhmc-server.desktop"))
    }

    pub fn is_enabled() -> bool {
        desktop_file_path().map(|p| p.exists()).unwrap_or(false)
    }

    pub fn current_command() -> Option<String> {
        let p = desktop_file_path()?;
        std::fs::read_to_string(p).ok()
    }

    pub fn set_enabled(enabled: bool, workdir: &Path, config_path: &Path) -> Result<()> {
        let Some(path) = desktop_file_path() else {
            return Ok(());
        };
        if enabled {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let exe = std::env::current_exe()?;
            let exec_line = super::format_autostart_command(&exe, workdir, config_path);
            let content = format!(
                "[Desktop Entry]\nType=Application\nName=LHMC Server\nExec={exec_line}\nTerminal=false\nX-GNOME-Autostart-enabled=true\n"
            );
            std::fs::write(path, content)?;
        } else if path.exists() {
            std::fs::remove_file(path)?;
        }
        Ok(())
    }
}

pub use platform::{current_command, is_enabled, set_enabled};

/// If autostart is currently enabled and points to a different (e.g. moved) executable or workdir,
/// update the OS autostart entry to match the current release installation path.
pub fn sync_if_enabled(workdir: &Path, config_path: &Path) -> anyhow::Result<bool> {
    let Some(existing) = current_command() else {
        return Ok(false);
    };
    let exe = std::env::current_exe()?;
    let expected = format_autostart_command(&exe, workdir, config_path);
    if existing.trim() == expected.trim() || existing.contains(&expected) {
        return Ok(false);
    }
    set_enabled(true, workdir, config_path)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_unicode_paths_without_verbatim_prefix() {
        let exe = PathBuf::from(r"\\?\C:\Apps\LHMC – Local Host Media Centre\target\release\lhmc-server.exe");
        let wd = PathBuf::from(r"\\?\C:\Apps\LHMC – Local Host Media Centre");
        let cfg = PathBuf::from(r"\\?\C:\Apps\LHMC – Local Host Media Centre\lhmc.toml");

        let cmd = format_autostart_command(&exe, &wd, &cfg);
        assert!(!cmd.contains(r"\\?\"));
        assert!(cmd.contains("--minimized"));
        assert!(cmd.contains(r#""C:\Apps\LHMC – Local Host Media Centre\target\release\lhmc-server.exe""#));
        assert!(cmd.contains(r#"--workdir "C:\Apps\LHMC – Local Host Media Centre""#));
        assert!(cmd.contains(r#"--config "C:\Apps\LHMC – Local Host Media Centre\lhmc.toml""#));
    }
}
