use std::cell::{Cell, RefCell};

use crate::config::Config;
use crate::library::Library;
use crate::stats::Sampler;
use crate::ui::Ui;

pub struct AppState {
    pub config: RefCell<Config>,
    pub library: RefCell<Library>,
    pub media: RefCell<Option<gtk4::MediaFile>>,
    pub start_hidden: Cell<bool>,
    pub fullscreen_pause: Cell<bool>,
    pub window_focus_pause: Cell<bool>,
    pub windows_visible_pause: Cell<bool>,
    pub last_playback: Cell<Option<bool>>,
    pub updating_ui: Cell<bool>,
    pub monitors_hooked: Cell<bool>,
    pub focus_watch_started: Cell<bool>,
    pub focus_watch_pid: Cell<u32>,
    pub stats_timer: Cell<bool>,
    pub stats: RefCell<Sampler>,
    pub ui: RefCell<Option<Ui>>,
}

impl AppState {
    pub fn load() -> Self {
        Self {
            config: RefCell::new(Config::load()),
            library: RefCell::new(Library::load()),
            media: RefCell::new(None),
            start_hidden: Cell::new(false),
            fullscreen_pause: Cell::new(false),
            window_focus_pause: Cell::new(false),
            windows_visible_pause: Cell::new(false),
            last_playback: Cell::new(None),
            updating_ui: Cell::new(false),
            monitors_hooked: Cell::new(false),
            focus_watch_started: Cell::new(false),
            focus_watch_pid: Cell::new(0),
            stats_timer: Cell::new(false),
            stats: RefCell::new(Sampler::new()),
            ui: RefCell::new(None),
        }
    }

    pub fn wants_playing(&self) -> bool {
        let config = self.config.borrow();
        if config.paused || self.fullscreen_pause.get() {
            return false;
        }
        if config.pause_on_focus
            && (self.window_focus_pause.get() || self.windows_visible_pause.get())
        {
            return false;
        }
        true
    }
}
