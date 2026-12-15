use std::io::{BufRead, BufReader};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

use gtk4::glib;

use crate::app::AppState;
use crate::install;
use crate::player;

fn kill_leftover_watchers() {
    let _ = Command::new("pkill")
        .args(["-f", "live-wallpaper/focus-watch.py"])
        .status();
}

pub fn start(state: &Rc<AppState>) {
    if state.focus_watch_started.get() {
        return;
    }
    state.focus_watch_started.set(true);
    kill_leftover_watchers();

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
        .env("NO_AT_BRIDGE", "1")
        .env_remove("GTK_MODULES")
        .process_group(0)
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
    let stderr = child.stderr.take();
    state.focus_watch_pid.set(child.id());

    std::thread::spawn(move || {
        let _ = child.wait();
    });
    if let Some(stderr) = stderr {
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                if !line.trim().is_empty() {
                    eprintln!("live-wallpaper: focus watch: {line}");
                }
            }
        });
    }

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
                let changed = state.windows_visible_pause.get() != pause;
                state.windows_visible_pause.set(pause);
                if changed {
                    eprintln!("live-wallpaper: pause-on-focus windows-open={pause}");
                }
                player::apply_playback(&state);
            }
            glib::ControlFlow::Continue
        }
    });
}

pub fn stop(state: &AppState) {
    let pid = state.focus_watch_pid.get();
    if pid != 0 {
        let _ = Command::new("kill")
            .args(["-TERM", &format!("-{pid}")])
            .status();
        state.focus_watch_pid.set(0);
    }
    kill_leftover_watchers();
}
