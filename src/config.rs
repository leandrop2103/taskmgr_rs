//! Persistent user configuration stored in `%APPDATA%\TaskMgrRs\settings.ini`.
//! Zero external serialization dependencies — clean key=value format with round-trip tests.

use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ThemeMode {
    #[default]
    Auto,
    Dark,
    Light,
    HighContrast,
}

impl ThemeMode {
    pub fn as_str(self) -> &'static str {
        match self {
            ThemeMode::Auto => "auto",
            ThemeMode::Dark => "dark",
            ThemeMode::Light => "light",
            ThemeMode::HighContrast => "high_contrast",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "dark" => ThemeMode::Dark,
            "light" => ThemeMode::Light,
            "high_contrast" | "highcontrast" => ThemeMode::HighContrast,
            _ => ThemeMode::Auto,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AppConfig {
    pub interval_ms: u64,
    pub always_on_top: bool,
    pub minimize_to_tray: bool,
    pub start_minimized: bool,
    pub theme_mode: ThemeMode,
    pub probalance_enabled: bool,
    pub probalance_threshold: f32,
    pub game_mode_enabled: bool,
    pub auto_download_updates: bool,
    pub window_width: f32,
    pub window_height: f32,
    pub default_tab: u8,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            interval_ms: 1000,
            always_on_top: false,
            minimize_to_tray: true,
            start_minimized: false,
            theme_mode: ThemeMode::Auto,
            probalance_enabled: true,
            probalance_threshold: 70.0,
            game_mode_enabled: true,
            auto_download_updates: true,
            window_width: 1080.0,
            window_height: 680.0,
            default_tab: 0,
        }
    }
}

pub fn config_path() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
    let dir = base.join("TaskMgrRs");
    let _ = fs::create_dir_all(&dir);
    dir.join("settings.ini")
}

pub fn load() -> AppConfig {
    load_from(&config_path())
}

pub fn save(cfg: &AppConfig) {
    save_to(&config_path(), cfg);
}

pub fn load_from(path: &Path) -> AppConfig {
    let mut cfg = AppConfig::default();
    let Ok(content) = fs::read_to_string(path) else {
        return cfg;
    };
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let k = k.trim();
        let v = v.trim();
        match k {
            "interval_ms" => {
                if let Ok(n) = v.parse::<u64>()
                    && matches!(n, 500 | 1000 | 2000 | 4000)
                {
                    cfg.interval_ms = n;
                }
            }
            "always_on_top" => {
                if let Ok(b) = v.parse::<bool>() {
                    cfg.always_on_top = b;
                }
            }
            "minimize_to_tray" => {
                if let Ok(b) = v.parse::<bool>() {
                    cfg.minimize_to_tray = b;
                }
            }
            "start_minimized" => {
                if let Ok(b) = v.parse::<bool>() {
                    cfg.start_minimized = b;
                }
            }
            "theme_mode" => cfg.theme_mode = ThemeMode::from_str(v),
            "probalance_enabled" => {
                if let Ok(b) = v.parse::<bool>() {
                    cfg.probalance_enabled = b;
                }
            }
            "probalance_threshold" => {
                if let Ok(f) = v.parse::<f32>()
                    && f.is_finite()
                {
                    cfg.probalance_threshold = f.clamp(20.0, 95.0);
                }
            }
            "game_mode_enabled" => {
                if let Ok(b) = v.parse::<bool>() {
                    cfg.game_mode_enabled = b;
                }
            }
            "auto_download_updates" => {
                if let Ok(b) = v.parse::<bool>() {
                    cfg.auto_download_updates = b;
                }
            }
            "window_width" => {
                if let Ok(f) = v.parse::<f32>()
                    && f.is_finite()
                {
                    cfg.window_width = f.clamp(640.0, 3840.0);
                }
            }
            "window_height" => {
                if let Ok(f) = v.parse::<f32>()
                    && f.is_finite()
                {
                    cfg.window_height = f.clamp(420.0, 2160.0);
                }
            }
            "default_tab" => {
                if let Ok(t) = v.parse::<u8>() {
                    cfg.default_tab = t.min(13);
                }
            }
            _ => {}
        }
    }
    cfg
}

pub fn save_to(path: &Path, cfg: &AppConfig) {
    let out = format!(
        "# TaskMgr Rs Configuration\n\
         interval_ms={}\n\
         always_on_top={}\n\
         minimize_to_tray={}\n\
         start_minimized={}\n\
         theme_mode={}\n\
         probalance_enabled={}\n\
         probalance_threshold={:.1}\n\
         game_mode_enabled={}\n\
         auto_download_updates={}\n\
         window_width={:.0}\n\
         window_height={:.0}\n\
         default_tab={}\n",
        cfg.interval_ms,
        cfg.always_on_top,
        cfg.minimize_to_tray,
        cfg.start_minimized,
        cfg.theme_mode.as_str(),
        cfg.probalance_enabled,
        cfg.probalance_threshold,
        cfg.game_mode_enabled,
        cfg.auto_download_updates,
        cfg.window_width,
        cfg.window_height,
        cfg.default_tab,
    );
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(path, out);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_config_round_trip() {
        let tmp = std::env::temp_dir().join(format!("taskmgr_cfg_test_{}.ini", std::process::id()));
        let cfg = AppConfig {
            interval_ms: 500,
            always_on_top: true,
            minimize_to_tray: false,
            start_minimized: true,
            theme_mode: ThemeMode::Light,
            probalance_enabled: false,
            probalance_threshold: 82.5,
            game_mode_enabled: false,
            auto_download_updates: false,
            window_width: 1440.0,
            window_height: 900.0,
            default_tab: 2,
        };
        save_to(&tmp, &cfg);
        let loaded = load_from(&tmp);
        let _ = fs::remove_file(&tmp);

        assert_eq!(loaded.interval_ms, 500);
        assert!(loaded.always_on_top);
        assert!(!loaded.minimize_to_tray);
        assert!(loaded.start_minimized);
        assert_eq!(loaded.theme_mode, ThemeMode::Light);
        assert!(!loaded.probalance_enabled);
        assert!((loaded.probalance_threshold - 82.5).abs() < 0.01);
        assert!(!loaded.game_mode_enabled);
        assert!(!loaded.auto_download_updates);
        assert!((loaded.window_width - 1440.0).abs() < 1.0);
        assert!((loaded.window_height - 900.0).abs() < 1.0);
        assert_eq!(loaded.default_tab, 2);
    }

    #[test]
    fn test_theme_mode_parse() {
        assert_eq!(ThemeMode::from_str("auto"), ThemeMode::Auto);
        assert_eq!(ThemeMode::from_str("DARK"), ThemeMode::Dark);
        assert_eq!(ThemeMode::from_str("light"), ThemeMode::Light);
        assert_eq!(ThemeMode::from_str("high_contrast"), ThemeMode::HighContrast);
        assert_eq!(ThemeMode::from_str("unknown"), ThemeMode::Auto);
    }
}
