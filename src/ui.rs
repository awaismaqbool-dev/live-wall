use std::rc::Rc;

use adw::prelude::*;
use gtk4::{gdk, gio, glib};

use crate::app::AppState;
use crate::config::APP_ID;
use crate::install;
use crate::player;

pub struct Ui {
    pub window: adw::ApplicationWindow,
    pub overlay: adw::ToastOverlay,
    pub banner: adw::Banner,
    pub preview: gtk4::Picture,
    pub video_row: adw::ActionRow,
    pub mute_row: adw::SwitchRow,
    pub pause_row: adw::SwitchRow,
    pub pause_on_focus_row: adw::SwitchRow,
    pub autostart_row: adw::SwitchRow,
    pub lock_screen_row: adw::SwitchRow,
    pub panel_icon_row: adw::SwitchRow,
    pub ext_row: adw::ActionRow,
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
        .title("Live Wallpaper")
        .icon_name(APP_ID)
        .default_width(520)
        .default_height(680)
        .hide_on_close(true)
        .build();
    window.add_css_class("live-wallpaper-settings");

    let header = adw::HeaderBar::new();
    let menu = gio::Menu::new();
    menu.append(Some("Quit"), Some("app.quit"));
    let menu_button = gtk4::MenuButton::builder()
        .icon_name("open-menu-symbolic")
        .tooltip_text("Menu")
        .menu_model(&menu)
        .build();
    header.pack_end(&menu_button);

    let banner = adw::Banner::builder()
        .title("A GNOME extension is required so the video can sit behind your windows.")
        .button_label("Install")
        .revealed(true)
        .build();
    banner.connect_button_clicked(glib::clone!(
        #[strong]
        state,
        #[weak]
        app,
        move |_| {
            install_and_enable(&app, &state);
        }
    ));

    let preview = gtk4::Picture::new();
    preview.set_content_fit(gtk4::ContentFit::Cover);
    preview.set_can_shrink(true);
    preview.set_hexpand(true);
    preview.set_vexpand(true);

    // Clip the preview so a 1080p video paintable cannot stretch the
    // settings window and push Pause/Mute/etc. below the fold.
    let preview_clip = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .hexpand(true)
        .overflow(gtk4::Overflow::Hidden)
        .build();
    preview_clip.add_css_class("wallpaper-preview");
    preview_clip.set_size_request(-1, 240);
    preview_clip.set_valign(gtk4::Align::Start);
    preview_clip.append(&preview);

    let video_row = adw::ActionRow::builder()
        .title("Video")
        .subtitle("Choose an MP4, WebM, MKV or MOV file")
        .build();
    let choose = gtk4::Button::builder()
        .label("Choose…")
        .valign(gtk4::Align::Center)
        .build();
    choose.add_css_class("suggested-action");
    choose.connect_clicked(glib::clone!(
        #[strong]
        state,
        #[weak]
        app,
        #[weak]
        window,
        move |_| {
            pick_video(&app, &window, &state);
        }
    ));
    video_row.add_suffix(&choose);
    video_row.set_activatable_widget(Some(&choose));

    let pause_row = adw::SwitchRow::builder()
        .title("Pause")
        .subtitle("Freeze the wallpaper on the current frame")
        .build();
    pause_row.connect_active_notify(glib::clone!(
        #[strong]
        state,
        #[weak]
        app,
        move |row| {
            if state.updating_ui.get() {
                return;
            }
            let paused = row.is_active();
            if let Some(action) = app.lookup_action("paused") {
                action.change_state(&paused.to_variant());
            }
        }
    ));

    let mute_row = adw::SwitchRow::builder()
        .title("Mute")
        .subtitle("Play the wallpaper without sound")
        .build();
    mute_row.connect_active_notify(glib::clone!(
        #[strong]
        state,
        #[weak]
        app,
        move |row| {
            if state.updating_ui.get() {
                return;
            }
            let muted = row.is_active();
            if let Some(action) = app.lookup_action("muted") {
                action.change_state(&muted.to_variant());
            }
        }
    ));

    let pause_on_focus_row = adw::SwitchRow::builder()
        .title("Pause while using apps")
        .subtitle("Play when every window is minimized; pause when a window is focused")
        .build();
    pause_on_focus_row.connect_active_notify(glib::clone!(
        #[strong]
        state,
        move |row| {
            if state.updating_ui.get() {
                return;
            }
            state.config.borrow_mut().pause_on_focus = row.is_active();
            state.config.borrow().save();
            player::apply_playback(&state);
        }
    ));

    let autostart_row = adw::SwitchRow::builder()
        .title("Start at login")
        .subtitle("Keep the wallpaper running after you log in")
        .build();
    autostart_row.connect_active_notify(glib::clone!(
        #[strong]
        state,
        move |row| {
            if state.updating_ui.get() {
                return;
            }
            match install::set_autostart(row.is_active()) {
                Ok(()) => {
                    state.config.borrow_mut().autostart = row.is_active();
                    state.config.borrow().save();
                }
                Err(err) => {
                    eprintln!("live-wallpaper: autostart: {err}");
                    state.updating_ui.set(true);
                    row.set_active(!row.is_active());
                    state.updating_ui.set(false);
                }
            }
        }
    ));

    let lock_screen_row = adw::SwitchRow::builder()
        .title("Lock screen")
        .subtitle("Show the video on the lock screen")
        .build();
    lock_screen_row.connect_active_notify(glib::clone!(
        #[strong]
        state,
        move |row| {
            if state.updating_ui.get() {
                return;
            }
            state.config.borrow_mut().lock_screen = row.is_active();
            state.config.borrow().save();
        }
    ));

    let panel_icon_row = adw::SwitchRow::builder()
        .title("Panel icon")
        .subtitle("Show Live Wallpaper in the top bar")
        .build();
    panel_icon_row.connect_active_notify(glib::clone!(
        #[strong]
        state,
        move |row| {
            if state.updating_ui.get() {
                return;
            }
            state.config.borrow_mut().panel_icon = row.is_active();
            state.config.borrow().save();
        }
    ));

    let ext_row = adw::ActionRow::builder()
        .title("GNOME extension")
        .subtitle("Needed on Ubuntu GNOME / Wayland")
        .build();
    let ext_button = gtk4::Button::builder()
        .label("Install")
        .valign(gtk4::Align::Center)
        .build();
    ext_button.connect_clicked(glib::clone!(
        #[strong]
        state,
        #[weak]
        app,
        move |_| {
            install_and_enable(&app, &state);
        }
    ));
    ext_row.add_suffix(&ext_button);
    ext_row.set_activatable_widget(Some(&ext_button));

    let playback = adw::PreferencesGroup::builder().title("Wallpaper").build();
    playback.add(&video_row);
    playback.add(&pause_row);
    playback.add(&pause_on_focus_row);
    playback.add(&mute_row);

    let desktop = adw::PreferencesGroup::builder().title("Desktop").build();
    desktop.add(&autostart_row);
    desktop.add(&lock_screen_row);
    desktop.add(&panel_icon_row);
    desktop.add(&ext_row);

    let page = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(18)
        .margin_top(12)
        .margin_bottom(24)
        .margin_start(12)
        .margin_end(12)
        .valign(gtk4::Align::Start)
        .build();
    page.append(&preview_clip);
    page.append(&playback);
    page.append(&desktop);

    let clamp = adw::Clamp::builder()
        .maximum_size(560)
        .tightening_threshold(400)
        .child(&page)
        .build();
    let scrolled = gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .child(&clamp)
        .build();

    let content = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .build();
    content.append(&banner);
    content.append(&scrolled);

    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&content));
    let overlay = adw::ToastOverlay::new();
    overlay.set_child(Some(&toolbar));
    window.set_content(Some(&overlay));

    state.ui.replace(Some(Ui {
        window: window.clone(),
        overlay,
        banner,
        preview,
        video_row,
        mute_row,
        pause_row,
        pause_on_focus_row,
        autostart_row,
        lock_screen_row,
        panel_icon_row,
        ext_row,
    }));

    refresh(state);
    window.present();
}

pub fn refresh(state: &AppState) {
    let ui = state.ui.borrow();
    let Some(ui) = ui.as_ref() else {
        return;
    };
    state.updating_ui.set(true);

    let config = state.config.borrow().clone();
    if let Some(path) = config.video_file() {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("Video");
        ui.video_row.set_subtitle(name);
    } else {
        ui.video_row
            .set_subtitle("Choose an MP4, WebM, MKV or MOV file");
    }
    ui.mute_row.set_active(config.muted);
    ui.pause_row.set_active(config.paused);
    ui.pause_on_focus_row.set_active(config.pause_on_focus);
    ui.autostart_row.set_active(install::autostart_enabled());
    ui.lock_screen_row.set_active(config.lock_screen);
    ui.panel_icon_row.set_active(config.panel_icon);

    let installed = install::extension_installed();
    let enabled = install::extension_enabled();
    let (banner_text, banner_button, show_banner, ext_subtitle) =
        if install::user_extensions_disabled() {
            (
                "Turn on GNOME user extensions, then install Live Wallpaper.",
                "Enable",
                true,
                "User extensions are currently disabled",
            )
        } else if !installed {
            (
                "Install the GNOME extension so the video can sit behind your windows.",
                "Install",
                true,
                "Not installed",
            )
        } else if !enabled {
            (
                "Extension installed. Enable it, then log out once so GNOME can load it.",
                "Enable",
                true,
                "Installed, not enabled yet",
            )
        } else {
            (
                "Log out and back in once if the wallpaper is not behind windows yet.",
                "Install",
                false,
                "Installed and enabled — log out once if this is the first time",
            )
        };
    ui.banner.set_title(banner_text);
    ui.banner.set_button_label(Some(banner_button));
    ui.banner.set_revealed(show_banner);
    ui.ext_row.set_subtitle(ext_subtitle);

    player::refresh_preview(state);
    state.updating_ui.set(false);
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
                state.config.borrow_mut().video_path = Some(path.to_string_lossy().into_owned());
                state.config.borrow().save();
                player::ensure_media(&state);
                player::sync_windows(&app, &state);
                refresh(&state);
            }
        ),
    );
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
        .wallpaper-preview {
            background: #111;
            min-height: 240px;
            border-radius: 12px;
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
