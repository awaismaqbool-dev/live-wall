# Live Wallpaper

Play a video as your GNOME wallpaper. The app plays the file; a small GNOME Shell extension puts that video **behind your windows**, in the overview, and on the lock screen.

Works on **GNOME Shell 50 and 51** (Wayland). It is not a KDE or X11 wallpaper tool.

## Requirements

- GNOME Shell **50** or **51**
- GTK 4 and libadwaita
- Rust (`cargo`) to build
- A video file: MP4, WebM, MKV, or MOV
- User extensions enabled in GNOME (the app can turn them on)

## Build

```bash
cargo build --release
```

Binary: `target/release/live-wallpaper`

## Install and first run

1. Run the app:

   ```bash
   cargo run --release
   ```

   Or copy the binary somewhere on your `PATH` (the app also copies itself to `~/.local/bin/live-wallpaper` when you install the extension or turn on autostart).

2. In the window, click **Install** on the banner (or under **GNOME extension**). That writes the extension to:

   `~/.local/share/gnome-shell/extensions/live-wallpaper@awais/`

   and enables it.

3. **Log out and log back in once.** GNOME only loads a newly installed extension after a session restart. Alt+F2 `r` is not enough on Wayland.

4. Open Live Wallpaper again, choose a video, and it should sit behind your windows.

If the wallpaper still sits on top of windows, the extension is not loaded yet — log out once more.

## Settings

| Option | What it does |
|---|---|
| **Video** | Pick the wallpaper file |
| **Pause** | Freeze on the current frame |
| **Pause while using apps** | Play when every window is minimized; pause when a window is focused |
| **Mute** | Play without sound (on by default) |
| **Start at login** | Launch in the background after you log in |
| **Lock screen** | Keep the video on the GNOME lock screen |
| **Panel icon** | Show a top-bar menu (pause, mute, open, quit) |
| **GNOME extension** | Install / enable the Shell extension |

Closing the window hides it; the wallpaper keeps running. **Quit** from the menu or `Ctrl+Q` stops everything.

Background-only start (used by autostart):

```bash
live-wallpaper --background
```

## GNOME versions

`extension/metadata.json` lists:

```json
"shell-version": ["50", "51"]
```

GNOME will refuse to load the extension on any other Shell version. To try an older or newer GNOME, add that version string there, reinstall from the app, then log out.

## Project layout

```
src/            GTK 4 / libadwaita app (player, settings, install)
extension/      GNOME Shell extension (clones the video onto the desktop)
data/           .desktop template
```

Config is stored at `~/.config/live-wallpaper/config.json`.
