use std::path::Path;
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{gdk, glib};

use crate::app::AppState;
use crate::config::WINDOW_TITLE_PREFIX;
use crate::install;

pub fn ensure_media(state: &Rc<AppState>) {
    let path = state.config.borrow().video_path.clone();
    let Some(path) = path.filter(|p| Path::new(p).is_file()) else {
        state.media.replace(None);
        return;
    };

    let already_loaded = state
        .media
        .borrow()
        .as_ref()
        .and_then(|media| media.file())
        .and_then(|file| file.path())
        .is_some_and(|loaded| loaded == Path::new(&path));
    if already_loaded {
        apply_playback(state);
        return;
    }

    let media = gtk4::MediaFile::for_filename(&path);
    media.set_loop(true);
    media.set_muted(state.config.borrow().muted);
    media.set_playing(state.wants_playing());
    media.connect_notify_local(
        Some("error"),
        glib::clone!(
            #[strong]
            path,
            move |media, _| {
                if let Some(err) = gtk4::prelude::MediaStreamExt::error(media) {
                    eprintln!("live-wallpaper: could not play {path}: {err}");
                }
            }
        ),
    );
    state.media.replace(Some(media));
}

pub fn apply_playback(state: &AppState) {
    let muted = state.config.borrow().muted;
    let playing = state.wants_playing();
    if let Some(media) = state.media.borrow().as_ref() {
        media.set_muted(muted);
        media.set_playing(playing);
    }
}

pub fn sync_windows(app: &adw::Application, state: &Rc<AppState>) {
    destroy_wallpaper_windows(app);

    let extension_ok = install::extension_enabled();
    let media = state.media.borrow().clone();
    let Some(media) = media.filter(|_| extension_ok) else {
        return;
    };

    let Some(display) = gdk::Display::default() else {
        return;
    };
    let monitors = display.monitors();
    for index in 0..monitors.n_items() {
        let Some(monitor) = monitors.item(index).and_downcast::<gdk::Monitor>() else {
            continue;
        };
        spawn_window(app, &monitor, &media);
    }

    if !state.monitors_hooked.get() {
        state.monitors_hooked.set(true);
        monitors.connect_items_changed(glib::clone!(
            #[weak]
            app,
            #[strong]
            state,
            move |_, _, _, _| {
                sync_windows(&app, &state);
            }
        ));
    }
}

pub fn refresh_preview(state: &AppState) {
    let ui = state.ui.borrow();
    let Some(ui) = ui.as_ref() else {
        return;
    };
    let media = state.media.borrow();
    ui.preview
        .set_paintable(media.as_ref().map(|m| m.upcast_ref::<gdk::Paintable>()));
}

fn spawn_window(app: &adw::Application, monitor: &gdk::Monitor, media: &gtk4::MediaFile) {
    let geom = monitor.geometry();
    let picture = gtk4::Picture::for_paintable(media);
    picture.set_content_fit(gtk4::ContentFit::Cover);
    picture.set_hexpand(true);
    picture.set_vexpand(true);

    let window = gtk4::Window::builder()
        .application(app)
        .title(format!("{WINDOW_TITLE_PREFIX}{},{}", geom.x(), geom.y()))
        .decorated(false)
        .deletable(false)
        .resizable(false)
        .default_width(geom.width())
        .default_height(geom.height())
        .child(&picture)
        .build();
    window.add_css_class("live-wallpaper-surface");
    window.set_can_focus(false);
    window.connect_close_request(|_| glib::Propagation::Stop);
    window.fullscreen_on_monitor(monitor);
    window.present();
}

fn destroy_wallpaper_windows(app: &adw::Application) {
    for window in app.windows() {
        if window.has_css_class("live-wallpaper-surface") {
            window.destroy();
        }
    }
}
