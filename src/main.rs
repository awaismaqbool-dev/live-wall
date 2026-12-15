mod app;
mod config;
mod install;
mod player;
mod ui;

use std::rc::Rc;

use adw::prelude::*;
use gtk4::{gio, glib};

use app::AppState;
use config::APP_ID;

fn main() {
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

fn on_activate(app: &adw::Application, state: &Rc<AppState>) {
    player::ensure_media(state);
    player::sync_windows(app, state);

    let show_window = !state.start_hidden.get();
    state.start_hidden.set(false);
    if show_window {
        ui::present(app, state);
    }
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
        move |_, _| {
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
}
