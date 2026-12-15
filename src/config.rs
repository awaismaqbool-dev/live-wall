use std::path::{Path, PathBuf};

use gtk4::glib;
use serde::{Deserialize, Serialize};

pub const APP_ID: &str = "com.awais.LiveWallpaper";
pub const EXTENSION_UUID: &str = "live-wallpaper@awais";
pub const DESKTOP_FILE_ID: &str = "com.awais.LiveWallpaper.desktop";
pub const WINDOW_TITLE_PREFIX: &str = "LiveWallpaper:";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub video_path: Option<String>,
    pub muted: bool,
    pub paused: bool,
    pub autostart: bool,
    pub lock_screen: bool,
    pub panel_icon: bool,
    pub pause_on_focus: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            video_path: None,
            muted: true,
            paused: false,
            autostart: false,
            lock_screen: true,
            panel_icon: true,
            pause_on_focus: false,
        }
    }
}

impl Config {
    pub fn dir() -> PathBuf {
        glib::user_config_dir().join("live-wallpaper")
    }

    pub fn path() -> PathBuf {
        Self::dir().join("config.json")
    }

    pub fn load() -> Self {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        if let Err(err) = self.save_inner() {
            eprintln!("live-wallpaper: could not save settings: {err}");
        }
    }

    fn save_inner(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(Self::dir())?;
        let json = serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".into());
        let tmp = Self::dir().join("config.json.tmp");
        std::fs::write(&tmp, json)?;
        std::fs::rename(tmp, Self::path())?;
        Ok(())
    }

    pub fn video_file(&self) -> Option<&Path> {
        self.video_path.as_deref().map(Path::new)
    }
}
