use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use gtk4::glib;
use serde::{Deserialize, Serialize};

const MAX_ITEMS: usize = 40;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryItem {
    pub path: String,
    pub title: String,
    pub preview: Option<String>,
    pub applied_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Library {
    pub items: Vec<LibraryItem>,
}

impl Library {
    pub fn file() -> PathBuf {
        glib::user_config_dir()
            .join("live-wallpaper")
            .join("library.json")
    }

    pub fn previews_dir() -> PathBuf {
        glib::user_data_dir()
            .join("live-wallpaper")
            .join("previews")
    }

    pub fn load() -> Self {
        std::fs::read_to_string(Self::file())
            .ok()
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        if let Err(err) = self.save_inner() {
            eprintln!("live-wallpaper: library: {err}");
        }
    }

    fn save_inner(&self) -> std::io::Result<()> {
        let dir = Self::file().parent().map(Path::to_path_buf).unwrap_or_default();
        std::fs::create_dir_all(&dir)?;
        let json = serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".into());
        let tmp = dir.join("library.json.tmp");
        std::fs::write(&tmp, json)?;
        std::fs::rename(tmp, Self::file())?;
        write_design_copy(self);
        Ok(())
    }

    pub fn remember(&mut self, video: &Path) -> LibraryItem {
        let path = video.to_string_lossy().into_owned();
        let title = video
            .file_stem()
            .and_then(|n| n.to_str())
            .unwrap_or("Video")
            .to_string();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);

        if let Some(index) = self.items.iter().position(|item| item.path == path) {
            let mut item = self.items.remove(index);
            item.applied_at = now;
            if item.title.is_empty() {
                item.title = title;
            }
            self.items.insert(0, item.clone());
            self.trim();
            self.save();
            return item;
        }

        let preview = preview_path_for(video);
        let item = LibraryItem {
            path,
            title,
            preview: preview.exists().then(|| preview.to_string_lossy().into_owned()),
            applied_at: now,
        };
        self.items.insert(0, item.clone());
        self.trim();
        self.save();
        item
    }

    fn trim(&mut self) {
        if self.items.len() > MAX_ITEMS {
            self.items.truncate(MAX_ITEMS);
        }
    }
}

fn preview_path_for(video: &Path) -> PathBuf {
    let mut hasher = DefaultHasher::new();
    video.to_string_lossy().hash(&mut hasher);
    Library::previews_dir().join(format!("{:x}.jpg", hasher.finish()))
}

fn write_design_copy(library: &Library) {
    let dir = glib::home_dir().join("awais-projects/live-wall");
    if !dir.join("wallpaper_library_aether.html").is_file() {
        return;
    }
    let json = serde_json::to_string_pretty(library).unwrap_or_else(|_| "{}".into());
    let _ = std::fs::write(dir.join("library.json"), &json);
    let _ = std::fs::write(
        dir.join("library.js"),
        format!("window.LIVE_WALL_LIBRARY = {json};\n"),
    );
}

/// Grab a still JPEG — not the video — so the library stays light.
pub fn capture_preview(video: &Path) -> Option<PathBuf> {
    if !video.is_file() {
        return None;
    }
    let dest = preview_path_for(video);
    if dest.is_file() {
        return Some(dest);
    }
    if let Some(parent) = dest.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let dest_str = dest.to_string_lossy().into_owned();
    let video_str = video.to_string_lossy().into_owned();
    let ok = Command::new("ffmpeg")
        .args([
            "-y",
            "-ss",
            "0.8",
            "-i",
            &video_str,
            "-frames:v",
            "1",
            "-vf",
            "scale=640:-2",
            "-q:v",
            "5",
            &dest_str,
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if ok && dest.is_file() {
        Some(dest)
    } else {
        let _ = std::fs::remove_file(&dest);
        None
    }
}

pub fn capture_preview_async(video: PathBuf, on_done: impl FnOnce() + 'static) {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    std::thread::spawn(move || {
        if let Some(preview) = capture_preview(&video) {
            let mut library = Library::load();
            let path = video.to_string_lossy();
            if let Some(entry) = library.items.iter_mut().find(|i| i.path == path) {
                entry.preview = Some(preview.to_string_lossy().into_owned());
                library.save();
            }
        }
        let _ = tx.send(());
    });
    let mut on_done = Some(on_done);
    glib::timeout_add_local(std::time::Duration::from_millis(80), move || {
        match rx.try_recv() {
            Ok(()) | Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                if let Some(callback) = on_done.take() {
                    callback();
                }
                glib::ControlFlow::Break
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
        }
    });
}
