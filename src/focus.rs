use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

use gtk4::glib;

use crate::app::AppState;
use crate::install;
use crate::player;

pub fn start(state: &Rc<AppState>) {
    if state.focus_watch_started.get() {
        return;
    }
    state.focus_watch_started.set(true);

    let script = match install::ensure_focus_watch_script() {
        Ok(path) => path,
        Err(err) => {
            eprintln!("live-wallpaper: focus watch: {err}");
            return;
        }
    };

    let mut child = match Command::new("python3")
        .args(["-u", &script.to_string_lossy()])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(err) => {
            eprintln!("live-wallpaper: focus watch: {err}");
            return;
        }
    };

    let stdout = match child.stdout.take() {
        Some(stdout) => stdout,
        None => {
            let _ = child.kill();
            return;
        }
    };
    state.focus_watch_pid.set(child.id());

    std::thread::spawn(move || {
        let _ = child.wait();
    });

    let (tx, rx) = mpsc::channel::<bool>();
    std::thread::spawn(move || {
        let reader = BufReader::new(stdout);
        for line in reader.lines() {
            let Ok(line) = line else {
                break;
            };
            let line = line.trim();
            if line == "1" {
                let _ = tx.send(true);
            } else if line == "0" {
                let _ = tx.send(false);
            } else if !line.is_empty() {
                eprintln!("live-wallpaper: focus watch: {line}");
            }
        }
    });

    glib::timeout_add_local(Duration::from_millis(80), {
        let state = Rc::clone(state);
        move || {
            let mut latest = None;
            while let Ok(pause) = rx.try_recv() {
                latest = Some(pause);
            }
            if let Some(pause) = latest {
                if state.window_focus_pause.get() != pause {
                    state.window_focus_pause.set(pause);
                    player::apply_playback(&state);
                }
            }
            glib::ControlFlow::Continue
        }
    });
}

pub fn stop(state: &AppState) {
    let pid = state.focus_watch_pid.get();
    if pid != 0 {
        let _ = Command::new("kill")
            .args(["-TERM", &pid.to_string()])
            .status();
        state.focus_watch_pid.set(0);
    }
}
