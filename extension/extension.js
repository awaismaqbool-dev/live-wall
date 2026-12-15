// Live Wallpaper — GNOME Shell extension.
//
// The Live Wallpaper app plays the video in an undecorated window titled
// "LiveWallpaper:x,y". This extension keeps those windows out of the way and
// paints a live clone of them inside GNOME's own background actors.

import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import GObject from 'gi://GObject';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';
import St from 'gi://St';

import {Extension, InjectionManager} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as Background from 'resource:///org/gnome/shell/ui/background.js';
import * as PanelMenu from 'resource:///org/gnome/shell/ui/panelMenu.js';
import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';
import {Workspace} from 'resource:///org/gnome/shell/ui/workspace.js';
import {WorkspaceThumbnail} from 'resource:///org/gnome/shell/ui/workspaceThumbnail.js';

const TITLE_RE = /^LiveWallpaper:(-?\d+),(-?\d+)(?::|$)/;
const APP_BUS_NAME = 'com.awais.LiveWallpaper';
const APP_OBJECT_PATH = '/com/awais/LiveWallpaper';
const APP_DESKTOP_ID = 'com.awais.LiveWallpaper.desktop';
const FADE_MS = 350;

function isRenderer(window) {
    const title = window?.get_title?.();
    return typeof title === 'string' && TITLE_RE.test(title);
}

function isVisibleAppWindow(window) {
    if (!window || isRenderer(window) || window.minimized)
        return false;
    if (window.showing === false)
        return false;
    try {
        if (window.get_hidden?.())
            return false;
    } catch (_error) {}
    const actor = window.get_compositor_private();
    if (!actor || actor.visible === false)
        return false;
    if (actor.mapped === false)
        return false;
    const type = window.get_window_type();
    if (type === Meta.WindowType.DESKTOP ||
        type === Meta.WindowType.DOCK ||
        type === Meta.WindowType.TOOLBAR ||
        type === Meta.WindowType.MENU ||
        type === Meta.WindowType.DROPDOWN_MENU ||
        type === Meta.WindowType.POPUP_MENU ||
        type === Meta.WindowType.TOOLTIP ||
        type === Meta.WindowType.NOTIFICATION ||
        type === Meta.WindowType.COMBO ||
        type === Meta.WindowType.DND)
        return false;
    const wm = (window.get_wm_class?.() ?? '').toLowerCase();
    if (wm === 'ding' || wm === 'gnome-shell')
        return false;
    return type === Meta.WindowType.NORMAL ||
        type === Meta.WindowType.DIALOG ||
        type === Meta.WindowType.MODAL_DIALOG ||
        type === Meta.WindowType.UTILITY;
}

function hasFocusedApp() {
    if (Main.overview?.visible)
        return false;
    const actors = global.get_window_actors?.() ?? [];
    for (const actor of actors) {
        const window = actor.metaWindow ?? actor.meta_window ?? actor.get_meta_window?.();
        if (isVisibleAppWindow(window))
            return true;
    }
    return isVisibleAppWindow(global.display.focus_window);
}

function rendererOrigin(window) {
    const match = TITLE_RE.exec(window.get_title() ?? '');
    return match ? [parseInt(match[1], 10), parseInt(match[2], 10)] : null;
}

function monitorIndexAt([x, y]) {
    return Main.layoutManager.monitors.findIndex(monitor => monitor.x === x && monitor.y === y);
}

class Settings {
    constructor(onChange) {
        this._onChange = onChange;
        this.lockScreen = true;
        this.panelIcon = true;
        this._file = Gio.File.new_for_path(
            GLib.build_filenamev([GLib.get_user_config_dir(), 'live-wallpaper', 'config.json']));
        this._read();
        try {
            this._monitor = this._file.monitor_file(Gio.FileMonitorFlags.WATCH_MOVES, null);
            this._monitor.connect('changed', () => {
                this._read();
                this._onChange();
            });
        } catch (error) {
            console.warn(`Live Wallpaper: cannot watch settings: ${error}`);
        }
    }

    _read() {
        try {
            const [ok, bytes] = this._file.load_contents(null);
            if (!ok)
                return;
            const parsed = JSON.parse(new TextDecoder().decode(bytes));
            this.lockScreen = parsed.lock_screen ?? true;
            this.panelIcon = parsed.panel_icon ?? true;
        } catch (_error) {
            // Keep defaults until the app writes a config file.
        }
    }

    destroy() {
        this._monitor?.cancel();
        this._monitor = null;
    }
}

class RendererKeeper {
    constructor(onChange) {
        this._onChange = onChange;
        this._windows = new Map();
        this._pendingMinimize = new Map();
    }

    enable() {
        this._mapId = global.window_manager.connect_after('map',
            (_wm, actor) => this._track(actor.meta_window));
        for (const actor of global.get_window_actors())
            this._track(actor.meta_window);
    }

    disable() {
        if (this._mapId)
            global.window_manager.disconnect(this._mapId);
        this._mapId = 0;
        for (const window of [...this._windows.keys()])
            this._release(window);
    }

    _track(window) {
        if (!window || this._windows.has(window) || !isRenderer(window))
            return;

        const ids = [
            window.connect('notify::minimized', () => {
                if (!window.minimized && !this._pendingMinimize.has(window))
                    window.minimize();
            }),
            window.connect('raised', () => window.lower()),
            window.connect('position-changed', () => this._place(window)),
            window.connect('unmanaged', () => {
                this._cancelMinimize(window);
                this._windows.delete(window);
                this._onChange();
            }),
        ];
        this._windows.set(window, ids);

        const actor = window.get_compositor_private();
        if (actor)
            actor.opacity = 0;
        this._place(window);
        window.lower();

        // Hide the source after its first paint so Mutter's Wayland fullscreen
        // path has a real allocation. Minimizing during map can offset the clone.
        if (actor && !window.minimized) {
            const pending = {paintId: 0, laterId: 0};
            this._pendingMinimize.set(window, pending);
            pending.paintId = global.stage.connect('after-paint', () => {
                if (!actor.is_mapped())
                    return;
                global.stage.disconnect(pending.paintId);
                pending.paintId = 0;
                pending.laterId = global.compositor.get_laters().add(
                    Meta.LaterType.BEFORE_REDRAW, () => {
                        this._pendingMinimize.delete(window);
                        window.minimize();
                        return GLib.SOURCE_REMOVE;
                    });
            });
        } else {
            window.minimize();
        }

        this._onChange();
        for (const delay of [500, 1500, 4000]) {
            GLib.timeout_add(GLib.PRIORITY_DEFAULT, delay, () => {
                if (this._windows.has(window))
                    this._onChange();
                return GLib.SOURCE_REMOVE;
            });
        }
    }

    _place(window) {
        const origin = rendererOrigin(window);
        if (!origin || window.is_fullscreen())
            return;
        const rect = window.get_frame_rect();
        if (rect.x !== origin[0] || rect.y !== origin[1])
            window.move_frame(true, origin[0], origin[1]);
    }

    _release(window) {
        this._cancelMinimize(window);
        for (const id of this._windows.get(window) ?? [])
            window.disconnect(id);
        this._windows.delete(window);
        const actor = window.get_compositor_private();
        if (actor)
            actor.opacity = 255;
    }

    _cancelMinimize(window) {
        const pending = this._pendingMinimize.get(window);
        if (!pending)
            return;
        if (pending.paintId)
            global.stage.disconnect(pending.paintId);
        if (pending.laterId)
            global.compositor.get_laters().remove(pending.laterId);
        this._pendingMinimize.delete(window);
    }

    rendererFor(monitorIndex) {
        for (const window of this._windows.keys()) {
            const origin = rendererOrigin(window);
            if (origin && monitorIndexAt(origin) === monitorIndex)
                return window.get_compositor_private();
        }
        return null;
    }
}

const CoverLayout = GObject.registerClass(
class LiveWallpaperCoverLayout extends Clutter.LayoutManager {
    vfunc_get_preferred_width(_container, _forHeight) {
        return [0, 0];
    }

    vfunc_get_preferred_height(_container, _forWidth) {
        return [0, 0];
    }

    vfunc_allocate(container, box) {
        const width = box.get_width();
        const height = box.get_height();
        for (const child of container.get_children()) {
            const source = child.source;
            const sourceWidth = source?.width ?? 0;
            const sourceHeight = source?.height ?? 0;
            const childBox = new Clutter.ActorBox();
            if (width && height && sourceWidth && sourceHeight) {
                const scale = Math.max(width / sourceWidth, height / sourceHeight);
                const x = box.x1 + (width - sourceWidth * scale) / 2;
                const y = box.y1 + (height - sourceHeight * scale) / 2;
                childBox.set_origin(x, y);
                childBox.set_size(sourceWidth * scale, sourceHeight * scale);
            }
            child.allocate(childBox);
        }
    }
});

class LiveLayer {
    constructor(backgroundActor, keeper) {
        this._background = backgroundActor;
        this._keeper = keeper;
        this._clone = null;
        this._sourceIds = [];
        this.actor = new Clutter.Actor({
            layout_manager: new CoverLayout(),
            clip_to_allocation: true,
            reactive: false,
            opacity: 0,
        });
        this.actor.add_constraint(new Clutter.BindConstraint({
            source: backgroundActor,
            coordinate: Clutter.BindCoordinate.SIZE,
        }));
        backgroundActor.add_child(this.actor);
        this._destroyId = backgroundActor.connect('destroy', () => this.destroy());
        this.refresh();
    }

    refresh() {
        if (!this.actor)
            return;
        const source = this._keeper.rendererFor(this._background.monitor);
        if (source === (this._clone?.source ?? null)) {
            this.actor.queue_relayout();
            return;
        }
        this._dropClone();
        if (!source) {
            this.actor.opacity = 0;
            return;
        }
        this._clone = new Clutter.Clone({source});
        this.actor.add_child(this._clone);
        this._sourceIds = [
            source.connect('notify::width', () => this.actor?.queue_relayout()),
            source.connect('notify::height', () => this.actor?.queue_relayout()),
            source.connect('destroy', () => {
                this._sourceIds = [];
                this._dropClone(true);
                this.actor?.set_opacity(0);
            }),
        ];
        this.actor.queue_relayout();
        this.actor.remove_all_transitions();
        this.actor.ease({
            opacity: 255,
            duration: FADE_MS,
            mode: Clutter.AnimationMode.EASE_OUT_QUAD,
        });
    }

    _dropClone(sourceGone = false) {
        if (!this._clone)
            return;
        if (!sourceGone) {
            for (const id of this._sourceIds)
                this._clone.source?.disconnect(id);
        }
        this._sourceIds = [];
        this._clone.destroy();
        this._clone = null;
    }

    destroy() {
        if (!this.actor)
            return;
        this._dropClone();
        this._background.disconnect(this._destroyId);
        this.actor.destroy();
        this.actor = null;
        this.onDestroy?.();
    }
}

class AppLink {
    constructor(onChange) {
        this._onChange = onChange;
        this.running = false;
        this.paused = false;
        this.muted = true;
        this._watchId = Gio.bus_watch_name(
            Gio.BusType.SESSION, APP_BUS_NAME, Gio.BusNameWatcherFlags.NONE,
            () => {
                this.running = true;
                this._refresh('paused', value => {
                    this.paused = value;
                });
                this._refresh('muted', value => {
                    this.muted = value;
                });
                this._onChange();
                this.onAppeared?.();
            },
            () => {
                this.running = false;
                this.paused = false;
                this._onChange();
            });
        this._signalId = Gio.DBus.session.signal_subscribe(
            APP_BUS_NAME, 'org.gtk.Actions', 'Changed', APP_OBJECT_PATH, null,
            Gio.DBusSignalFlags.NONE,
            (_conn, _sender, _path, _iface, _signal, params) => {
                const [, , stateChanges] = params.deepUnpack();
                if ('paused' in stateChanges) {
                    this.paused = stateChanges.paused.unpack();
                    this._onChange();
                }
                if ('muted' in stateChanges) {
                    this.muted = stateChanges.muted.unpack();
                    this._onChange();
                }
            });
    }

    _call(method, params, callback) {
        Gio.DBus.session.call(
            APP_BUS_NAME, APP_OBJECT_PATH, 'org.gtk.Actions',
            method, params, null, Gio.DBusCallFlags.NONE, -1, null,
            (connection, result) => {
                try {
                    const reply = connection.call_finish(result);
                    callback?.(reply);
                } catch (error) {
                    console.debug(`Live Wallpaper: ${method} failed: ${error.message}`);
                }
            });
    }

    activate(name, parameter = null) {
        this._call('Activate',
            new GLib.Variant('(sava{sv})', [name, parameter ? [parameter] : [], {}]));
    }

    setState(name, value) {
        this._call('SetState', new GLib.Variant('(sva{sv})', [name, value, {}]));
    }

    _refresh(name, apply) {
        this._call('Describe', new GLib.Variant('(s)', [name]), result => {
            const [[, , state]] = result.deepUnpack();
            if (state.length) {
                apply(state[0].unpack());
                this._onChange();
            }
        });
    }

    launch() {
        try {
            const info = Gio.DesktopAppInfo.new(APP_DESKTOP_ID);
            if (info) {
                info.launch([], global.create_app_launch_context(0, -1));
                return;
            }
        } catch (error) {
            console.debug(`Live Wallpaper: desktop launch failed: ${error.message}`);
        }
        GLib.spawn_command_line_async('live-wallpaper');
    }

    destroy() {
        Gio.bus_unwatch_name(this._watchId);
        Gio.DBus.session.signal_unsubscribe(this._signalId);
    }
}

function panelIcon(extensionPath) {
    const file = Gio.File.new_for_path(GLib.build_filenamev([extensionPath, 'icon.png']));
    if (file.query_exists(null))
        return new St.Icon({
            gicon: new Gio.FileIcon({file}),
            style_class: 'system-status-icon',
        });
    return new St.Icon({
        icon_name: 'com.awais.LiveWallpaper',
        style_class: 'system-status-icon',
    });
}

const Indicator = GObject.registerClass(
class LiveWallpaperIndicator extends PanelMenu.Button {
    _init(link, extensionPath) {
        super._init(0.0, 'Live Wallpaper');
        this._link = link;
        this.add_child(panelIcon(extensionPath));

        this._status = new PopupMenu.PopupMenuItem('', {reactive: false});
        this.menu.addMenuItem(this._status);

        this._pause = new PopupMenu.PopupSwitchMenuItem('Pause wallpaper', false);
        this._pause.connect('toggled', (_item, value) =>
            this._link.setState('paused', GLib.Variant.new_boolean(value)));
        this.menu.addMenuItem(this._pause);

        this._mute = new PopupMenu.PopupSwitchMenuItem('Mute', true);
        this._mute.connect('toggled', (_item, value) =>
            this._link.setState('muted', GLib.Variant.new_boolean(value)));
        this.menu.addMenuItem(this._mute);

        this.menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
        this._open = this.menu.addAction('Open Live Wallpaper', () => {
            if (this._link.running)
                this._link.activate('show');
            else
                this._link.launch();
        });
        this._quit = this.menu.addAction('Quit', () => this._link.activate('quit'));
        this.sync();
    }

    sync() {
        const {running, paused, muted} = this._link;
        this._status.label.text = !running
            ? 'Live Wallpaper is not running'
            : paused ? 'Wallpaper paused' : 'Wallpaper playing';
        this._pause.visible = running;
        this._pause.setToggleState(paused);
        this._mute.visible = running;
        this._mute.setToggleState(muted);
        this._quit.visible = running;
        this._open.label.text = running ? 'Open Live Wallpaper' : 'Start Live Wallpaper';
    }
});

export default class LiveWallpaperExtension extends Extension {
    enable() {
        this._layers = new Set();
        this._settings = new Settings(() => this._syncIndicator());
        this._keeper = new RendererKeeper(() => this._refreshLayers());
        this._keeper.enable();

        this._monitorsId = Main.layoutManager.connect('monitors-changed', () => {
            this._refreshLayers();
            this._monitorsTimeout = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 700, () => {
                this._monitorsTimeout = 0;
                this._refreshLayers();
                return GLib.SOURCE_REMOVE;
            });
        });

        this._injections = new InjectionManager();
        this._injectBackgrounds();
        this._hideRenderers();
        this._patchFullscreen();
        Main.layoutManager._updateBackgrounds?.();

        this._link = new AppLink(() => this._indicator?.sync());
        this._link.onAppeared = () => {
            this._reportFullscreen(true);
            this._reportWindowFocus(true);
        };
        this._fullscreenId = global.display.connect('in-fullscreen-changed',
            () => this._reportFullscreen());
        this._focusId = global.display.connect('notify::focus-window',
            () => this._queueFocusReport());
        this._restackId = global.display.connect('restacked',
            () => this._queueFocusReport());
        this._wmIds = ['minimize', 'unminimize', 'map', 'destroy'].map(signal =>
            global.window_manager.connect(signal, () => this._queueFocusReport()));
        this._overviewShowingId = Main.overview.connect('showing',
            () => this._queueFocusReport());
        this._overviewHidingId = Main.overview.connect('hidden',
            () => this._queueFocusReport());
        this._sessionId = Main.sessionMode.connect('updated', () => this._syncIndicator());
        this._syncIndicator();
    }

    disable() {
        if (this._fullscreenId)
            global.display.disconnect(this._fullscreenId);
        this._fullscreenId = 0;
        if (this._focusId)
            global.display.disconnect(this._focusId);
        this._focusId = 0;
        if (this._restackId)
            global.display.disconnect(this._restackId);
        this._restackId = 0;
        for (const id of this._wmIds ?? [])
            global.window_manager.disconnect(id);
        this._wmIds = [];
        if (this._focusTimeout) {
            GLib.source_remove(this._focusTimeout);
            this._focusTimeout = 0;
        }
        if (this._overviewShowingId)
            Main.overview.disconnect(this._overviewShowingId);
        this._overviewShowingId = 0;
        if (this._overviewHidingId)
            Main.overview.disconnect(this._overviewHidingId);
        this._overviewHidingId = 0;
        if (this._sessionId)
            Main.sessionMode.disconnect(this._sessionId);
        this._sessionId = 0;

        this._indicator?.destroy();
        this._indicator = null;
        this._link?.destroy();
        this._link = null;

        if (this._monitorsId)
            Main.layoutManager.disconnect(this._monitorsId);
        this._monitorsId = 0;
        if (this._monitorsTimeout)
            GLib.source_remove(this._monitorsTimeout);
        this._monitorsTimeout = 0;

        this._injections?.clear();
        this._injections = null;
        this._unpatchFullscreen();
        for (const layer of [...this._layers ?? []])
            layer.destroy();
        this._layers = null;
        this._keeper?.disable();
        this._keeper = null;
        this._settings?.destroy();
        this._settings = null;
        Main.layoutManager._updateBackgrounds?.();
    }

    _refreshLayers() {
        for (const layer of this._layers ?? [])
            layer.refresh();
    }

    _injectBackgrounds() {
        const self = this;
        this._injections.overrideMethod(
            Background.BackgroundManager.prototype,
            '_createBackgroundActor',
            original => function (...args) {
                const backgroundActor = original.call(this, ...args);
                const onLockScreen = this._container?.style_class?.includes('screen-shield-background') ?? false;
                if (onLockScreen && !self._settings.lockScreen)
                    return backgroundActor;
                const layer = new LiveLayer(backgroundActor, self._keeper);
                self._layers.add(layer);
                layer.onDestroy = () => self._layers?.delete(layer);
                return backgroundActor;
            });
    }

    _hideRenderers() {
        const injections = this._injections;
        injections.overrideMethod(Shell.Global.prototype, 'get_window_actors', original =>
            function (...args) {
                return original.call(this, ...args).filter(actor => !isRenderer(actor.meta_window));
            });
        injections.overrideMethod(Workspace.prototype, '_isOverviewWindow', original =>
            function (window) {
                return !isRenderer(window) && original.call(this, window);
            });
        injections.overrideMethod(WorkspaceThumbnail.prototype, '_isOverviewWindow', original =>
            function (actor) {
                return !isRenderer(actor.get_meta_window()) && original.call(this, actor);
            });
        injections.overrideMethod(Meta.Display.prototype, 'get_tab_list', original =>
            function (...args) {
                return original.call(this, ...args).filter(window => !isRenderer(window));
            });
        injections.overrideMethod(Shell.App.prototype, 'get_windows', original =>
            function (...args) {
                return original.call(this, ...args).filter(window => !isRenderer(window));
            });
        injections.overrideMethod(Shell.App.prototype, 'get_n_windows', () =>
            function () {
                return this.get_windows().length;
            });
        injections.overrideMethod(Shell.AppSystem.prototype, 'get_running', original =>
            function (...args) {
                return original.call(this, ...args).filter(app =>
                    app.get_id() !== APP_DESKTOP_ID || app.get_n_windows() > 0);
            });
        if (typeof Main.wm._shouldAnimateActor === 'function') {
            injections.overrideMethod(Main.wm, '_shouldAnimateActor', original =>
                function (actor, ...rest) {
                    return !isRenderer(actor?.meta_window) && original.call(this, actor, ...rest);
                });
        }
    }

    _patchFullscreen() {
        const proto = Object.getPrototypeOf(Main.layoutManager.primaryMonitor ?? {});
        const original = Object.getOwnPropertyDescriptor(proto, 'inFullscreen');
        if (!original?.get)
            return;
        this._fullscreenProto = proto;
        this._fullscreenOriginal = original;
        Object.defineProperty(proto, 'inFullscreen', {
            configurable: true,
            get() {
                if (!original.get.call(this))
                    return false;
                return global.display.list_all_windows().some(window => {
                    if (isRenderer(window) || window.minimized || window.get_monitor() !== this.index)
                        return false;
                    if (window.is_fullscreen())
                        return true;
                    const rect = window.get_frame_rect();
                    return rect.x === this.x && rect.y === this.y &&
                        rect.width === this.width && rect.height === this.height;
                });
            },
        });
        Main.layoutManager._updateFullscreen?.();
    }

    _unpatchFullscreen() {
        if (this._fullscreenProto && this._fullscreenOriginal) {
            Object.defineProperty(this._fullscreenProto, 'inFullscreen',
                this._fullscreenOriginal);
        }
        this._fullscreenProto = this._fullscreenOriginal = null;
        Main.layoutManager._updateFullscreen?.();
    }

    _reportFullscreen(force = false) {
        const fullscreen = Main.layoutManager.monitors.some(monitor => monitor.inFullscreen);
        if (!force && fullscreen === this._lastFullscreen)
            return;
        this._lastFullscreen = fullscreen;
        if (this._link?.running)
            this._link.activate('fullscreen-active', GLib.Variant.new_boolean(fullscreen));
    }

    _queueFocusReport() {
        if (this._focusTimeout)
            return;
        this._focusTimeout = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 80, () => {
            this._focusTimeout = 0;
            this._reportWindowFocus();
            return GLib.SOURCE_REMOVE;
        });
    }

    _reportWindowFocus(force = false) {
        const focused = hasFocusedApp();
        if (!force && focused === this._lastWindowFocus)
            return;
        this._lastWindowFocus = focused;
        if (this._link?.running)
            this._link.activate('window-focused', GLib.Variant.new_boolean(focused));
    }

    _syncIndicator() {
        const wanted = this._settings?.panelIcon && !Main.sessionMode.isLocked;
        if (wanted && !this._indicator) {
            this._indicator = new Indicator(this._link, this.path);
            Main.panel.addToStatusArea(this.uuid, this._indicator);
        } else if (!wanted && this._indicator) {
            this._indicator.destroy();
            this._indicator = null;
        } else {
            this._indicator?.sync();
        }
    }
}
