mod app;
mod config;
mod focus;
mod install;
mod library;
mod player;
mod stats;
mod ui;

use std::rc::Rc;

use adw::prelude::*;
use gtk4::{gio, glib};

use app::AppState;
use config::APP_ID;

fn main() {
    prefer_hardware_decode();

    let app = adw::Application::new(Some(APP_ID), gio::ApplicationFlags::FLAGS_NONE);
    let state = Rc::new(AppState::load());

    app.add_main_option(
        "background",
        glib::Char::from(b'b'),
        glib::OptionFlags::NONE,
        glib::OptionArg::None,
        "Start wallpapers without showing the window",
        None,
    );

    app.connect_handle_local_options(glib::clone!(
        #[strong]
        state,
        move |_, dict| {
            if dict.lookup_value("background", None).is_some() {
                state.start_hidden.set(true);
            }
            std::ops::ControlFlow::Continue(())
        }
    ));

    app.connect_startup(glib::clone!(
        #[strong]
        state,
        move |app| {
            if let Err(err) = install::install_icon() {
                eprintln!("live-wallpaper: icon: {err}");
            }
            if install::extension_installed() {
                if let Err(err) = install::install_extension() {
                    eprintln!("live-wallpaper: extension: {err}");
                }
            }
            gtk4::Window::set_default_icon_name(APP_ID);
            ui::load_css();
            add_actions(app, &state);
        }
    ));

    app.connect_activate(glib::clone!(
        #[strong]
        state,
        move |app| {
            on_activate(app, &state);
        }
    ));

    app.run();
}

/// GtkMediaFile uses GStreamer playbin. Prefer VA-API / NVDEC over libav
/// so a 4K wallpaper is decoded on the GPU.
fn prefer_hardware_decode() {
    const RANK: &str = "vah264dec:MAX,vah265dec:MAX,vavp9dec:MAX,vavp8dec:MAX,vaav1dec:MAX,nvh264dec:MAX,nvh265dec:MAX,nvvp9dec:MAX,vaapih264dec:MAX,vaapih265dec:MAX";
    match std::env::var("GST_PLUGIN_FEATURE_RANK") {
        Ok(existing) if !existing.is_empty() => {
            std::env::set_var("GST_PLUGIN_FEATURE_RANK", format!("{existing},{RANK}"));
        }
        _ => std::env::set_var("GST_PLUGIN_FEATURE_RANK", RANK),
    }

    if std::env::var_os("LIBVA_DRIVER_NAME").is_some() {
        return;
    }
    if !intel_needs_i965() {
        return;
    }
    let Some(dir) = install::ensure_va_driver() else {
        return;
    };
    std::env::set_var("LIBVA_DRIVERS_PATH", &dir);
    std::env::set_var("LIBVA_DRIVER_NAME", "i965");
    std::env::set_var("GST_VA_ALL_DRIVERS", "1");
}

/// i965 VA-API covers Intel Gen 5–9.5 (HD 630 / Kaby Lake through Coffee Lake).
/// Newer Intel needs the distro `intel-media-va-driver` package instead.
fn intel_needs_i965() -> bool {
    let Ok(entries) = std::fs::read_dir("/sys/class/drm") else {
        return false;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("card") || name.contains('-') {
            continue;
        }
        let vendor_path = entry.path().join("device/vendor");
        let device_path = entry.path().join("device/device");
        let Ok(vendor) = std::fs::read_to_string(vendor_path) else {
            continue;
        };
        if !vendor.trim().eq_ignore_ascii_case("0x8086") {
            continue;
        }
        let Ok(device) = std::fs::read_to_string(device_path) else {
            return true;
        };
        let id = u32::from_str_radix(device.trim().trim_start_matches("0x"), 16).unwrap_or(0);
        // Ice Lake (0x8Axx) and newer need iHD, not i965.
        return id < 0x8A00;
    }
    false
}

fn on_activate(app: &adw::Application, state: &Rc<AppState>) {
    player::ensure_media(state);
    player::sync_windows(app, state);
    focus::start(state);
    seed_library(state);

    let show_window = !state.start_hidden.get();
    state.start_hidden.set(false);
    if show_window {
        ui::present(app, state);
    }
}

fn seed_library(state: &Rc<AppState>) {
    let Some(path) = state.config.borrow().video_file().map(ToOwned::to_owned) else {
        return;
    };
    if !path.is_file() {
        return;
    }
    state.library.borrow_mut().remember(&path);
    let state_done = Rc::clone(state);
    library::capture_preview_async(path, move || {
        *state_done.library.borrow_mut() = library::Library::load();
        ui::refresh(&state_done);
    });
}

fn add_actions(app: &adw::Application, state: &Rc<AppState>) {
    let show = gio::SimpleAction::new("show", None);
    show.connect_activate(glib::clone!(
        #[weak]
        app,
        #[strong]
        state,
        move |_, _| {
            ui::present(&app, &state);
        }
    ));
    app.add_action(&show);

    let quit = gio::SimpleAction::new("quit", None);
    quit.connect_activate(glib::clone!(
        #[weak]
        app,
        #[strong]
        state,
        move |_, _| {
            focus::stop(&state);
            app.quit();
        }
    ));
    app.add_action(&quit);
    app.set_accels_for_action("app.quit", &["<Control>q"]);

    let paused =
        gio::SimpleAction::new_stateful("paused", None, &state.config.borrow().paused.to_variant());
    paused.connect_change_state(glib::clone!(
        #[strong]
        state,
        move |action, value| {
            let Some(value) = value else {
                return;
            };
            let paused = value.get::<bool>().unwrap_or(false);
            action.set_state(value);
            state.config.borrow_mut().paused = paused;
            state.config.borrow().save();
            player::apply_playback(&state);
            ui::refresh(&state);
        }
    ));
    app.add_action(&paused);

    let muted =
        gio::SimpleAction::new_stateful("muted", None, &state.config.borrow().muted.to_variant());
    muted.connect_change_state(glib::clone!(
        #[strong]
        state,
        move |action, value| {
            let Some(value) = value else {
                return;
            };
            let muted = value.get::<bool>().unwrap_or(true);
            action.set_state(value);
            state.config.borrow_mut().muted = muted;
            state.config.borrow().save();
            player::apply_playback(&state);
            ui::refresh(&state);
        }
    ));
    app.add_action(&muted);

    let fullscreen = gio::SimpleAction::new("fullscreen-active", Some(glib::VariantTy::BOOLEAN));
    fullscreen.connect_activate(glib::clone!(
        #[strong]
        state,
        move |_, arg| {
            let Some(active) = arg.and_then(|value| value.get::<bool>()) else {
                return;
            };
            state.fullscreen_pause.set(active);
            player::apply_playback(&state);
        }
    ));
    app.add_action(&fullscreen);

    let window_focused = gio::SimpleAction::new("window-focused", Some(glib::VariantTy::BOOLEAN));
    window_focused.connect_activate(glib::clone!(
        #[strong]
        state,
        move |_, arg| {
            let Some(focused) = arg.and_then(|value| value.get::<bool>()) else {
                return;
            };
            state.window_focus_pause.set(focused);
            player::apply_playback(&state);
        }
    ));
    app.add_action(&window_focused);

    let windows_visible =
        gio::SimpleAction::new("windows-visible", Some(glib::VariantTy::BOOLEAN));
    windows_visible.connect_activate(glib::clone!(
        #[strong]
        state,
        move |_, arg| {
            let Some(visible) = arg.and_then(|value| value.get::<bool>()) else {
                return;
            };
            if state.windows_visible_pause.get() != visible {
                eprintln!("live-wallpaper: pause-on-focus windows-open={visible}");
            }
            state.windows_visible_pause.set(visible);
            player::apply_playback(&state);
        }
    ));
    app.add_action(&windows_visible);
}
