# Prints 1 when a real app window should pause the wallpaper, else 0.
# Also notifies the GTK app over D-Bus so a missed stdout line cannot stick.

import subprocess
import sys

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, GLib

SKIP_APPS = {
    "gnome-shell",
    "gjs",
}


def is_ours(app_name, title):
    name = (app_name or "").lower()
    title = title or ""
    if title.startswith("LiveWallpaper:"):
        return True
    if title in {"Lumen", "Live Wallpaper"}:
        return True
    if any(skip in name for skip in SKIP_APPS):
        return True
    return False


def window_is_app(window):
    role = window.get_role_name()
    return role in ("frame", "window", "dialog")


def should_pause():
    desktop = Atspi.get_desktop(0)
    focused = False
    visible = False
    for i in range(desktop.get_child_count()):
        app = desktop.get_child_at_index(i)
        if not app:
            continue
        app_name = app.get_name() or ""
        for j in range(app.get_child_count()):
            window = app.get_child_at_index(j)
            if not window or not window_is_app(window):
                continue
            title = window.get_name() or ""
            if is_ours(app_name, title):
                continue
            states = window.get_state_set()
            if states.contains(Atspi.StateType.ICONIFIED):
                continue
            # VISIBLE stays true for hidden/minimized frames; SHOWING is on-screen.
            if not states.contains(Atspi.StateType.SHOWING):
                continue
            visible = True
            if states.contains(Atspi.StateType.ACTIVE) or states.contains(
                Atspi.StateType.FOCUSED
            ):
                focused = True
    return focused or visible


def notify_app(pause):
    print("1" if pause else "0", flush=True)
    param = "true" if pause else "false"
    try:
        subprocess.Popen(
            [
                "gdbus",
                "call",
                "--session",
                "--dest",
                "com.awais.LiveWallpaper",
                "--object-path",
                "/com/awais/LiveWallpaper",
                "--method",
                "org.gtk.Actions.Activate",
                "windows-visible",
                f"[<{param}>]",
                "{}",
            ],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            start_new_session=True,
        )
    except OSError:
        pass


def main():
    last = None

    def tick(_=None):
        nonlocal last
        try:
            pause = should_pause()
        except Exception as err:
            print(f"e {err}", flush=True)
            return True
        print("1" if pause else "0", flush=True)
        if pause != last:
            last = pause
            notify_app(pause)
        return True

    tick()
    GLib.timeout_add(250, tick)
    GLib.MainLoop().run()


if __name__ == "__main__":
    try:
        main()
    except KeyboardInterrupt:
        sys.exit(0)
