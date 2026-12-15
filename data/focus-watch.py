# Prints 1 when a visible app window should pause the wallpaper, else 0.
# Used so pause-on-focus works without reloading the GNOME Shell extension.

import sys

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, GLib

SKIP_APPS = {"gnome-shell", "gjs"}


def should_pause():
    desktop = Atspi.get_desktop(0)
    for i in range(desktop.get_child_count()):
        app = desktop.get_child_at_index(i)
        if not app:
            continue
        app_name = (app.get_name() or "").lower()
        if app_name in SKIP_APPS:
            continue
        for j in range(app.get_child_count()):
            window = app.get_child_at_index(j)
            if not window:
                continue
            role = window.get_role_name()
            if role not in ("frame", "window", "dialog"):
                continue
            title = window.get_name() or ""
            if title.startswith("LiveWallpaper:"):
                continue
            states = window.get_state_set()
            if states.contains(Atspi.StateType.ICONIFIED):
                continue
            if not states.contains(Atspi.StateType.SHOWING):
                continue
            if not states.contains(Atspi.StateType.VISIBLE):
                continue
            return True
    return False


def main():
    last = None

    def tick(_=None):
        nonlocal last
        try:
            pause = should_pause()
        except Exception as err:
            print(f"e {err}", flush=True)
            return True
        if pause != last:
            last = pause
            print("1" if pause else "0", flush=True)
        return True

    def on_event(_event):
        tick()

    tick()
    GLib.timeout_add(300, tick)
    for name in (
        "window:activate",
        "window:deactivate",
        "window:minimize",
        "window:restore",
        "window:create",
        "window:destroy",
        "object:state-changed:iconified",
        "object:state-changed:showing",
        "object:state-changed:visible",
    ):
        listener = Atspi.EventListener.new(on_event)
        listener.register(name)
    GLib.MainLoop().run()


if __name__ == "__main__":
    try:
        main()
    except KeyboardInterrupt:
        sys.exit(0)
