use std::cell::{Cell, RefCell};

use crate::config::Config;
use crate::ui::Ui;

pub struct AppState {
    pub config: RefCell<Config>,
    pub media: RefCell<Option<gtk4::MediaFile>>,
    pub start_hidden: Cell<bool>,
    pub fullscreen_pause: Cell<bool>,
    pub updating_ui: Cell<bool>,
    pub monitors_hooked: Cell<bool>,
    pub ui: RefCell<Option<Ui>>,
}

impl AppState {
    pub fn load() -> Self {
        Self {
            config: RefCell::new(Config::load()),
            media: RefCell::new(None),
            start_hidden: Cell::new(false),
            fullscreen_pause: Cell::new(false),
            updating_ui: Cell::new(false),
            monitors_hooked: Cell::new(false),
            ui: RefCell::new(None),
        }
    }

    pub fn wants_playing(&self) -> bool {
        !self.config.borrow().paused && !self.fullscreen_pause.get()
    }
}
