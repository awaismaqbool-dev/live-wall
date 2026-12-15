use std::io::{self, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use gtk4::gio::prelude::*;
use gtk4::{gio, glib};

use crate::config::{APP_ID, DESKTOP_FILE_ID, EXTENSION_UUID};

const METADATA: &str = include_str!("../extension/metadata.json");
const EXTENSION_JS: &str = include_str!("../extension/extension.js");
const DESKTOP_TEMPLATE: &str = include_str!("../data/com.awais.LiveWallpaper.desktop");
const ICON_128: &[u8] =
    include_bytes!("../data/icons/hicolor/128x128/apps/com.awais.LiveWallpaper.png");
const ICON_256: &[u8] =
    include_bytes!("../data/icons/hicolor/256x256/apps/com.awais.LiveWallpaper.png");
const ICON_512: &[u8] =
    include_bytes!("../data/icons/hicolor/512x512/apps/com.awais.LiveWallpaper.png");
const VA_I965: &[u8] = include_bytes!("../data/va/i965_drv_video.so");
const FOCUS_WATCH: &str = include_str!("../data/focus-watch.py");

pub fn extension_dir() -> PathBuf {
    glib::user_data_dir()
        .join("gnome-shell")
        .join("extensions")
        .join(EXTENSION_UUID)
}

pub fn extension_installed() -> bool {
    extension_dir().join("metadata.json").is_file()
        && extension_dir().join("extension.js").is_file()
}

fn shell_settings() -> Option<gio::Settings> {
    let source = gio::SettingsSchemaSource::default()?;
    source.lookup("org.gnome.shell", true)?;
    Some(gio::Settings::new("org.gnome.shell"))
}

pub fn extension_enabled() -> bool {
    let Some(settings) = shell_settings() else {
        return false;
    };
    if settings.boolean("disable-user-extensions") {
        return false;
    }
    settings
        .strv("enabled-extensions")
        .iter()
        .any(|uuid| uuid.as_str() == EXTENSION_UUID)
}

pub fn user_extensions_disabled() -> bool {
    shell_settings()
        .map(|settings| settings.boolean("disable-user-extensions"))
        .unwrap_or(false)
}

pub fn install_extension() -> Result<(), String> {
    let dir = extension_dir();
    std::fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
    write_file(dir.join("metadata.json"), METADATA)?;
    write_file(dir.join("extension.js"), EXTENSION_JS)?;
    write_bytes(dir.join("icon.png"), ICON_128)?;
    install_icon()?;
    Ok(())
}

pub fn enable_extension() -> Result<(), String> {
    if user_extensions_disabled() {
        let settings =
            shell_settings().ok_or_else(|| "Could not open GNOME Shell settings".to_string())?;
        settings
            .set_boolean("disable-user-extensions", false)
            .map_err(|err| err.to_string())?;
    }

    let status = Command::new("gnome-extensions")
        .args(["enable", EXTENSION_UUID])
        .status()
        .map_err(|err| err.to_string())?;
    if !status.success() {
        enable_via_gsettings()?;
    }
    Ok(())
}

fn enable_via_gsettings() -> Result<(), String> {
    let settings =
        shell_settings().ok_or_else(|| "Could not open GNOME Shell settings".to_string())?;
    let mut enabled: Vec<String> = settings
        .strv("enabled-extensions")
        .iter()
        .map(|s| s.to_string())
        .collect();
    if !enabled.iter().any(|uuid| uuid == EXTENSION_UUID) {
        enabled.push(EXTENSION_UUID.to_string());
        settings
            .set_strv("enabled-extensions", enabled)
            .map_err(|err| err.to_string())?;
    }
    Ok(())
}

pub fn installed_binary() -> PathBuf {
    glib::home_dir().join(".local/bin/live-wallpaper")
}

pub fn install_binary_and_desktop() -> Result<PathBuf, String> {
    let dest = installed_binary();
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }

    let src = std::env::current_exe().map_err(|err| err.to_string())?;
    copy_binary(&src, &dest).map_err(|err| err.to_string())?;

    let desktop_dir = glib::user_data_dir().join("applications");
    std::fs::create_dir_all(&desktop_dir).map_err(|err| err.to_string())?;
    let desktop_path = desktop_dir.join(DESKTOP_FILE_ID);
    let body = DESKTOP_TEMPLATE.replace("@EXEC@", &dest.to_string_lossy());
    write_file(desktop_path, &body)?;
    install_icon()?;

    let _ = Command::new("update-desktop-database")
        .arg(desktop_dir)
        .status();
    Ok(dest)
}

pub fn va_driver_dir() -> PathBuf {
    glib::user_data_dir()
        .join("live-wallpaper")
        .join("dri")
}

/// Install the bundled Intel i965 VA-API driver so GtkMediaFile can GPU-decode
/// on Kaby Lake / Coffee Lake iGPUs without a distro package.
pub fn ensure_va_driver() -> Option<PathBuf> {
    let dir = va_driver_dir();
    let dest = dir.join("i965_drv_video.so");
    if dest.is_file() && dest.metadata().ok()?.len() == VA_I965.len() as u64 {
        return Some(dir);
    }
    write_bytes(dest, VA_I965).ok()?;
    Some(dir)
}

pub fn ensure_focus_watch_script() -> Result<PathBuf, String> {
    let path = glib::user_data_dir()
        .join("live-wallpaper")
        .join("focus-watch.py");
    write_bytes(path.clone(), FOCUS_WATCH.as_bytes())?;
    let mut perms = std::fs::metadata(&path)
        .map_err(|err| err.to_string())?
        .permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&path, perms).map_err(|err| err.to_string())?;
    Ok(path)
}

pub fn install_icon() -> Result<(), String> {
    let hicolor = glib::user_data_dir().join("icons").join("hicolor");
    for (size, bytes) in [
        ("128x128", ICON_128),
        ("256x256", ICON_256),
        ("512x512", ICON_512),
    ] {
        write_bytes(
            hicolor
                .join(size)
                .join("apps")
                .join(format!("{APP_ID}.png")),
            bytes,
        )?;
    }
    if extension_installed() {
        write_bytes(extension_dir().join("icon.png"), ICON_128)?;
    }
    patch_installed_desktop_icon();
    let _ = Command::new("gtk-update-icon-cache")
        .args(["-f", "-t"])
        .arg(&hicolor)
        .status();
    Ok(())
}

pub fn autostart_path() -> PathBuf {
    glib::user_config_dir()
        .join("autostart")
        .join(DESKTOP_FILE_ID)
}

pub fn autostart_enabled() -> bool {
    autostart_path().is_file()
}

pub fn set_autostart(enabled: bool) -> Result<(), String> {
    let path = autostart_path();
    if !enabled {
        if path.exists() {
            std::fs::remove_file(path).map_err(|err| err.to_string())?;
        }
        return Ok(());
    }

    let exec = install_binary_and_desktop()?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    let body = DESKTOP_TEMPLATE.replace("@EXEC@", &format!("{} --background", exec.display()))
        + "X-GNOME-Autostart-enabled=true\n";
    write_file(path, &body)?;
    Ok(())
}

fn copy_binary(src: &Path, dest: &Path) -> io::Result<()> {
    if src.canonicalize().ok().as_deref() == Some(dest) {
        return Ok(());
    }
    let tmp = dest.with_extension("new");
    std::fs::copy(src, &tmp)?;
    let mut perms = std::fs::metadata(&tmp)?.permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&tmp, perms)?;
    std::fs::rename(tmp, dest)?;
    Ok(())
}

fn patch_installed_desktop_icon() {
    let path = glib::user_data_dir().join("applications").join(DESKTOP_FILE_ID);
    let Ok(body) = std::fs::read_to_string(&path) else {
        return;
    };
    let updated = body.replace(
        "Icon=preferences-desktop-wallpaper",
        &format!("Icon={APP_ID}"),
    );
    if updated != body {
        let _ = write_file(path, &updated);
    }
}

fn write_file(path: PathBuf, contents: &str) -> Result<(), String> {
    write_bytes(path, contents.as_bytes())
}

fn write_bytes(path: PathBuf, contents: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    let mut file = std::fs::File::create(&path).map_err(|err| err.to_string())?;
    file.write_all(contents).map_err(|err| err.to_string())?;
    Ok(())
}
