use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk4::{gdk, gio, glib};
use serde::Deserialize;
use webkit6::javascriptcore;
use webkit6::prelude::*;

use crate::app::AppState;
use crate::config::APP_ID;
use crate::install;
use crate::library;
use crate::player;

pub struct Ui {
    pub window: adw::ApplicationWindow,
    pub overlay: adw::ToastOverlay,
    pub webview: webkit6::WebView,
}

#[derive(Debug, Deserialize)]
struct BridgeMsg {
    cmd: String,
    path: Option<String>,
    value: Option<bool>,
    page: Option<String>,
}

pub fn present(app: &adw::Application, state: &Rc<AppState>) {
    if let Some(window) = state.ui.borrow().as_ref().map(|ui| ui.window.clone()) {
        window.present();
        refresh(state);
        return;
    }
    build(app, state);
}

fn build(app: &adw::Application, state: &Rc<AppState>) {
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Aether")
        .icon_name(APP_ID)
        .default_width(1280)
        .default_height(840)
        .hide_on_close(true)
        .build();
    window.add_css_class("live-wallpaper-settings");

    let header = adw::HeaderBar::new();
    header.add_css_class("flat");
    let menu = gio::Menu::new();
    menu.append(Some("Quit"), Some("app.quit"));
    let menu_button = gtk4::MenuButton::builder()
        .icon_name("open-menu-symbolic")
        .tooltip_text("Menu")
        .menu_model(&menu)
        .build();
    header.pack_end(&menu_button);

    let manager = webkit6::UserContentManager::new();
    manager.register_script_message_handler("liveWallpaper", None);
    manager.connect_script_message_received(
        Some("liveWallpaper"),
        glib::clone!(
            #[strong]
            state,
            #[weak]
            app,
            #[weak]
            window,
            move |_, value| {
                let json = js_to_string(value);
                handle_bridge(&app, &window, &state, &json);
            }
        ),
    );

    let webview = webkit6::WebView::builder()
        .user_content_manager(&manager)
        .hexpand(true)
        .vexpand(true)
        .build();
    webview.set_background_color(&gdk::RGBA::new(0.043, 0.071, 0.125, 1.0));
    if let Some(settings) = webkit6::prelude::WebViewExt::settings(&webview) {
        settings.set_javascript_can_access_clipboard(true);
        settings.set_allow_file_access_from_file_urls(true);
        settings.set_allow_top_navigation_to_data_urls(true);
        settings.set_enable_developer_extras(true);
    }

    webview.connect_load_changed(glib::clone!(
        #[strong]
        state,
        move |view, event| {
            if event == webkit6::LoadEvent::Finished {
                push_state(&state, view);
                push_stats(&state, view);
            }
        }
    ));

    let overlay = adw::ToastOverlay::new();
    overlay.set_child(Some(&webview));

    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&overlay));
    window.set_content(Some(&toolbar));

    state.ui.replace(Some(Ui {
        window: window.clone(),
        overlay,
        webview: webview.clone(),
    }));

    if !load_ui_page(state, &webview, "library") {
        show_toast(
            state,
            "Could not find wallpaper_library_aether.html next to the project.",
        );
    }

    start_stats_timer(state);
    window.present();
}

fn start_stats_timer(state: &Rc<AppState>) {
    if state.stats_timer.get() {
        return;
    }
    state.stats_timer.set(true);
    state.stats.borrow_mut().sample();
    glib::timeout_add_local(Duration::from_millis(1000), {
        let state = Rc::clone(state);
        move || {
            state.stats.borrow_mut().sample();
            if let Some(ui) = state.ui.borrow().as_ref() {
                push_stats(&state, &ui.webview);
            }
            glib::ControlFlow::Continue
        }
    });
}

fn push_stats(state: &AppState, webview: &webkit6::WebView) {
    let payload = state.stats.borrow().to_json().to_string();
    let script = format!(
        r#"(function(s){{
  var el=document.getElementById('engine-load-label');
  if(el) el.textContent=s.gpu_label;
  var bar=document.getElementById('engine-load-bar');
  if(bar) bar.style.width=Math.max(3, Math.min(100, s.gpu))+'%';
  if(window.LIVE_WALL_APPLY_STATS) window.LIVE_WALL_APPLY_STATS(s);
}})({payload});"#
    );
    webview.evaluate_javascript(&script, None, None, None::<&gio::Cancellable>, |_| {});
}

pub fn refresh(state: &Rc<AppState>) {
    let ui = state.ui.borrow();
    let Some(ui) = ui.as_ref() else {
        return;
    };
    push_state(state, &ui.webview);
}

fn push_state(state: &AppState, webview: &webkit6::WebView) {
    let payload = ui_state_json(state);
    let script = format!("window.LIVE_WALL_APPLY_STATE && window.LIVE_WALL_APPLY_STATE({payload});");
    webview.evaluate_javascript(
        &script,
        None,
        None,
        None::<&gio::Cancellable>,
        |_| {},
    );
}

fn ui_state_json(state: &AppState) -> String {
    let config = state.config.borrow().clone();
    let items: Vec<serde_json::Value> = state
        .library
        .borrow()
        .items
        .iter()
        .map(|item| {
            serde_json::json!({
                "path": item.path,
                "title": item.title,
                "preview": preview_src(item.preview.as_deref()),
                "applied": config.video_path.as_deref() == Some(item.path.as_str()),
            })
        })
        .collect();
    let video_name = config
        .video_file()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .unwrap_or("Choose a video")
        .to_string();
    let current_preview = config
        .video_path
        .as_ref()
        .and_then(|path| {
            state
                .library
                .borrow()
                .items
                .iter()
                .find(|item| &item.path == path)
                .and_then(|item| preview_src(item.preview.as_deref()))
        });
    let (extension_badge, extension_subtitle, extension_button) = extension_status();
    serde_json::json!({
        "current_path": config.video_path,
        "video_name": video_name,
        "current_preview": current_preview,
        "paused": config.paused,
        "muted": config.muted,
        "pause_on_focus": config.pause_on_focus,
        "autostart": install::autostart_enabled(),
        "lock_screen": config.lock_screen,
        "panel_icon": config.panel_icon,
        "extension_badge": extension_badge,
        "extension_subtitle": extension_subtitle,
        "extension_button": extension_button,
        "items": items,
        "stats": state.stats.borrow().to_json(),
    })
    .to_string()
}

fn extension_status() -> (&'static str, &'static str, &'static str) {
    if install::user_extensions_disabled() {
        (
            "Disabled",
            "Turn on GNOME user extensions, then install Live Wallpaper.",
            "Enable",
        )
    } else if !install::extension_installed() {
        (
            "Missing",
            "Needed on Ubuntu GNOME / Wayland so the video sits behind windows.",
            "Install",
        )
    } else if !install::extension_enabled() {
        (
            "Installed",
            "Enable it, then log out once so GNOME can load it.",
            "Enable",
        )
    } else {
        (
            "Active",
            "Shell bridge for lock screen playback and top bar controls.",
            "Reinstall",
        )
    }
}

fn preview_src(path: Option<&str>) -> Option<String> {
    let path = path.filter(|p| Path::new(p).is_file())?;
    let bytes = std::fs::read(path).ok()?;
    Some(format!(
        "data:image/jpeg;base64,{}",
        base64::Engine::encode(&base64::engine::general_purpose::STANDARD, bytes)
    ))
}

fn ui_dir() -> Option<PathBuf> {
    let candidates = [
        glib::home_dir().join("awais-projects/live-wall"),
        PathBuf::from(env!("CARGO_MANIFEST_DIR")),
        glib::user_data_dir().join("live-wallpaper").join("ui"),
    ];
    candidates
        .into_iter()
        .find(|dir| dir.join("wallpaper_library_aether.html").is_file())
}

fn ui_page_file(page: &str) -> Option<PathBuf> {
    let dir = ui_dir()?;
    let name = match page {
        "settings" => "settings_aether.html",
        "performance" => "performance_system_stats_aether.html",
        _ => "wallpaper_library_aether.html",
    };
    let path = dir.join(name);
    path.is_file().then_some(path)
}

fn load_ui_page(state: &AppState, webview: &webkit6::WebView, page: &str) -> bool {
    let Some(path) = ui_page_file(page) else {
        return false;
    };
    match glib::filename_to_uri(&path, None) {
        Ok(uri) => {
            webview.load_uri(&uri);
            true
        }
        Err(err) => {
            show_toast(state, &format!("Could not open the Aether UI: {err}"));
            false
        }
    }
}

fn js_to_string(value: &javascriptcore::Value) -> String {
    if value.is_string() {
        value.to_str().to_string()
    } else {
        value.to_json(0).map(|s| s.to_string()).unwrap_or_default()
    }
}

fn handle_bridge(
    app: &adw::Application,
    window: &adw::ApplicationWindow,
    state: &Rc<AppState>,
    json: &str,
) {
    let Ok(msg) = serde_json::from_str::<BridgeMsg>(json) else {
        eprintln!("live-wallpaper: bad bridge message: {json}");
        return;
    };
    match msg.cmd.as_str() {
        "import" => pick_video(app, window, state),
        "apply" => {
            let Some(path) = msg.path.map(PathBuf::from) else {
                return;
            };
            if !path.is_file() {
                show_toast(state, "That video is no longer on disk.");
                return;
            }
            apply_video(app, state, path);
        }
        "pause" => {
            if let Some(value) = msg.value {
                if let Some(action) = app.lookup_action("paused") {
                    action.change_state(&value.to_variant());
                }
            }
        }
        "mute" => {
            if let Some(value) = msg.value {
                if let Some(action) = app.lookup_action("muted") {
                    action.change_state(&value.to_variant());
                }
            }
        }
        "pause_on_focus" => {
            if let Some(value) = msg.value {
                state.config.borrow_mut().pause_on_focus = value;
                state.config.borrow().save();
                player::apply_playback(state);
                refresh(state);
            }
        }
        "autostart" => {
            if let Some(value) = msg.value {
                match install::set_autostart(value) {
                    Ok(()) => {
                        state.config.borrow_mut().autostart = value;
                        state.config.borrow().save();
                    }
                    Err(err) => show_toast(state, &format!("Could not change autostart: {err}")),
                }
                refresh(state);
            }
        }
        "lock_screen" => {
            if let Some(value) = msg.value {
                state.config.borrow_mut().lock_screen = value;
                state.config.borrow().save();
                refresh(state);
            }
        }
        "panel_icon" => {
            if let Some(value) = msg.value {
                state.config.borrow_mut().panel_icon = value;
                state.config.borrow().save();
                refresh(state);
            }
        }
        "navigate" => {
            let page = msg.page.as_deref().unwrap_or("library");
            let ui = state.ui.borrow();
            let Some(ui) = ui.as_ref() else {
                return;
            };
            if !load_ui_page(state, &ui.webview, page) {
                show_toast(state, "That Aether screen is not available yet.");
            }
        }
        "install" => install_and_enable(app, state),
        other => eprintln!("live-wallpaper: unknown bridge cmd {other}"),
    }
}

fn pick_video(app: &adw::Application, window: &adw::ApplicationWindow, state: &Rc<AppState>) {
    let filter = gtk4::FileFilter::new();
    filter.set_name(Some("Videos"));
    for mime in [
        "video/mp4",
        "video/webm",
        "video/x-matroska",
        "video/quicktime",
        "video/*",
    ] {
        filter.add_mime_type(mime);
    }
    for pattern in ["*.mp4", "*.webm", "*.mkv", "*.mov", "*.avi"] {
        filter.add_pattern(pattern);
    }
    let filters = gio::ListStore::new::<gtk4::FileFilter>();
    filters.append(&filter);

    let dialog = gtk4::FileDialog::builder()
        .title("Choose a video")
        .modal(true)
        .filters(&filters)
        .build();

    dialog.open(
        Some(window),
        None::<&gio::Cancellable>,
        glib::clone!(
            #[strong]
            state,
            #[weak]
            app,
            move |result| {
                let Ok(file) = result else {
                    return;
                };
                let Some(path) = file.path() else {
                    return;
                };
                apply_video(&app, &state, path);
            }
        ),
    );
}

fn apply_video(app: &adw::Application, state: &Rc<AppState>, path: PathBuf) {
    state.config.borrow_mut().video_path = Some(path.to_string_lossy().into_owned());
    state.config.borrow().save();
    state.library.borrow_mut().remember(&path);
    player::ensure_media(state);
    player::sync_windows(app, state);
    refresh(state);
    let state_done = Rc::clone(state);
    library::capture_preview_async(path, move || {
        *state_done.library.borrow_mut() = library::Library::load();
        refresh(&state_done);
    });
}

fn install_and_enable(app: &adw::Application, state: &Rc<AppState>) {
    if let Err(err) = install::install_extension() {
        show_toast(state, &format!("Could not install the extension: {err}"));
        return;
    }
    if let Err(err) = install::enable_extension() {
        show_toast(state, &format!("Could not enable the extension: {err}"));
        refresh(state);
        return;
    }
    let _ = install::install_binary_and_desktop();
    player::sync_windows(app, state);
    refresh(state);
    show_toast(
        state,
        "Extension installed. Log out and back in once, then open a video.",
    );
}

fn show_toast(state: &AppState, message: &str) {
    let ui = state.ui.borrow();
    let Some(ui) = ui.as_ref() else {
        eprintln!("live-wallpaper: {message}");
        return;
    };
    ui.overlay
        .add_toast(adw::Toast::builder().title(message).timeout(5).build());
}

pub fn load_css() {
    let provider = gtk4::CssProvider::new();
    provider.load_from_string(
        r#"
        window.live-wallpaper-surface {
            background: #000;
        }
        window.live-wallpaper-settings {
            background-color: #0B1220;
        }
        window.live-wallpaper-settings headerbar {
            background-color: #0B1220;
            color: #EDF0FF;
            min-height: 40px;
        }
        window.live-wallpaper-settings headerbar windowcontrols button {
            color: #EDF0FF;
        }
        "#,
    );
    if let Some(display) = gdk::Display::default() {
        gtk4::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}
