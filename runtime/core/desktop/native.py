#!/usr/bin/python3 -I
"""Isolated GTK 3 provider for std.gui.Native. All GTK work runs on the main loop."""
from collections import deque
import json
import os
import sys
import threading


def respond(value):
    sys.stdout.buffer.write(json.dumps(value, ensure_ascii=False).encode("utf-8") + b"\n")
    sys.stdout.buffer.flush()


def initialize():
    if not (os.getenv("WAYLAND_DISPLAY") or os.getenv("DISPLAY", "").startswith(":")):
        return False
    import gi
    gi.require_version("Gtk", "3.0")
    gi.require_version("Gdk", "3.0")
    global Gtk, Gdk, GLib, Content
    from gi.repository import Gtk, Gdk, GLib

    class Content(Gtk.Fixed):
        # Child rectangles describe the previous frame. They must not set
        # the minimum size of the next frame when the user shrinks a window.
        def do_get_request_mode(self):
            return Gtk.SizeRequestMode.CONSTANT_SIZE

        def do_get_preferred_width(self):
            return 1, 1

        def do_get_preferred_height(self):
            return 1, 1

    return Gtk.init_check()[0]


class Window:
    def __init__(self, request):
        self.id = request["id"]
        self.revision = 0
        self.events = deque()
        self.controls = {}
        self.busy = False
        self.closed = False
        self.overflow = False
        self.preedit = ""
        self.top = Gtk.Window(title=request["title"])
        self.area = Content()
        self.last_size = None
        self.content_size = (request["w"], request["h"])
        self.top.add(self.area)
        self.top.set_default_size(request["w"], request["h"])
        self.top.connect("delete-event", self.request)
        self.top.connect("focus-in-event", lambda *_: self.emit("focus", flag=True))
        self.top.connect("focus-out-event", lambda *_: self.emit("focus", flag=False))
        self.area.connect("size-allocate", self.allocated)
        self.top.connect("notify::scale-factor", self.resize)
        self.top.connect("key-press-event", self.key)
        if not config["hidden"]:
            self.top.show_all()
        else:
            self.top.realize()
            self.resize()

    def emit(self, kind, **fields):
        if self.busy or self.closed:
            return
        if len(self.events) >= 256:
            self.overflow = True
            return
        self.events.append(dict(id=self.id, rev=self.revision, kind=kind, **fields))

    def allocated(self, _, allocation):
        if not config["hidden"]:
            self.content_size = allocation.width, allocation.height
            self.resize()

    def resize(self, *_):
        if self.busy or self.closed:
            return
        w, h = self.content_size
        scale = self.top.get_scale_factor() * 1000
        if w > 0 and h > 0 and self.last_size != (w, h, scale):
            self.emit("resize", w=w, h=h, scale=scale)
            self.last_size = w, h, scale

    def request(self, *_):
        self.emit("request")
        return True

    def key(self, _, e):
        if self.preedit:
            return False
        name = Gdk.keyval_name(e.keyval) or ""
        if name == "Tab":
            self.emit("key", text=name)
            return True
        if e.state & Gdk.ModifierType.CONTROL_MASK and name.lower() in ("a", "c", "v"):
            self.emit("key", text="Ctrl+" + name.upper())
            return True
        return False

    def composing(self, _, text):
        self.preedit = text
        self.emit("compose", text=text)

    def insert(self, buf, pos, text, length):
        if self.busy:
            return
        if len(buf.get_text(*buf.get_bounds(), True).encode()) + length > 65536:
            buf.stop_emission_by_name("insert-text")
            return
        # GtkTextBuffer emits delete-range before insert-text for a replacement.
        if len(self.events) >= 2:
            region, last = self.events[-2], self.events[-1]
            if (region["kind"] == "select" and last["kind"] == "commit"
                    and region["rev"] == last["rev"] == self.revision
                    and region["b"] > region["a"] == pos.get_offset() and not last["text"]):
                last["text"] = text
                return
        self.emit("select", a=pos.get_offset(), b=pos.get_offset())
        self.emit("commit", text=text)

    def delete(self, _, start, end):
        self.emit("select", a=start.get_offset(), b=end.get_offset())
        self.emit("commit", text="")

    def selection(self, widget, *_):
        buf = widget.get_buffer()
        self.emit("select", a=buf.get_iter_at_mark(buf.get_selection_bound()).get_offset(),
                  b=buf.get_iter_at_mark(buf.get_insert()).get_offset())
        return False

    def create(self, role):
        if role == 0:
            widget = Gtk.MenuButton()
        elif role == 1:
            widget = Gtk.Button()
            widget.connect("clicked", lambda w: self.emit("invoke", cmd=w.command))
        elif role == 2:
            widget = Gtk.TextView()
            # Creating the default buffer installs GTK's drop targets.
            buf = widget.get_buffer()
            widget.set_wrap_mode(Gtk.WrapMode.WORD_CHAR)
            widget.set_accepts_tab(False)
            widget.drag_dest_set(Gtk.DestDefaults(0), [], Gdk.DragAction(0))
            widget.connect("drag-drop", lambda *_: True)
            widget.drag_source_unset()
            widget.connect("preedit-changed", self.composing)
            widget.connect("button-release-event", self.selection)
            widget.connect("key-release-event", self.selection)
            for signal in ("cut-clipboard", "copy-clipboard", "paste-clipboard"):
                widget.connect(signal, lambda w, name=signal: w.stop_emission_by_name(name))
            widget.connect("button-press-event", lambda _, e: e.button == 2)
            buf.connect("insert-text", self.insert)
            buf.connect("delete-range", self.delete)
        else:
            widget = Gtk.Label(xalign=0, yalign=0)
            widget.set_ellipsize(3)
            if role == 3:
                widget.add_events(Gdk.EventMask.SCROLL_MASK)
                widget.connect("scroll-event", self.scroll)
        widget.role_id = role
        self.area.put(widget, 0, 0)
        return widget

    def scroll(self, _, event):
        if event.direction in (Gdk.ScrollDirection.UP, Gdk.ScrollDirection.DOWN):
            delta = -1 if event.direction == Gdk.ScrollDirection.UP else 1
            self.emit("scroll", first=max(0, self.first + delta))
            return True
        return False

    def update(self, item):
        key, role, data = item["key"], item["role"], item["data"]
        widget = self.controls.get(key)
        if widget is not None and widget.role_id != role:
            widget.destroy()
            widget = None
        if widget is None:
            widget = self.controls[key] = self.create(role)
        widget.get_accessible().set_name(item["name"])
        widget.set_sensitive(item["enabled"])
        x, y, w, h = item["rect"]
        self.area.move(widget, x, y)
        widget.set_size_request(w, h)
        if role in (0, 1):
            widget.set_label(item["name"])
            if role == 1:
                widget.command = data
            elif getattr(widget, "items", None) != data:
                widget.items = data
                menu = Gtk.Menu()
                for cmd in data:
                    entry = Gtk.MenuItem(label=("Select All", "Copy", "Paste", "Clear", "Close")[cmd])
                    entry.connect("activate", lambda _, c=cmd: self.emit("invoke", cmd=c))
                    menu.append(entry)
                menu.show_all()
                widget.set_popup(menu)
        elif role == 2:
            if not self.preedit and not any(e["kind"] == "commit" for e in self.events):
                buf = widget.get_buffer()
                if buf.get_text(*buf.get_bounds(), True) != data[0]:
                    buf.set_text(data[0])
                buf.select_range(buf.get_iter_at_offset(data[2]), buf.get_iter_at_offset(data[1]))
        else:
            if role == 3:
                self.first = item["first"]
            widget.set_text(data)
        widget.show()

    def present(self, req):
        if req["rev"] <= self.revision:
            raise ValueError()
        self.busy = True
        try:
            items = req["controls"]
            obsolete = set(self.controls) - {i["key"] for i in items}
            for key in obsolete:
                self.controls.pop(key).destroy()
            for item in items:
                self.update(item)
            self.revision = req["rev"]
            focus = self.controls.get(req["focus"])
            if focus is not None and not focus.has_focus():
                focus.grab_focus()
        finally:
            self.busy = False
            self.resize()

    def perform(self, req):
        if config["hidden"] or req["rev"] != self.revision or not self.top.is_active():
            raise ValueError()
        action = req["effect"]
        if action == 3 and config["dialogs"]:
            dialog = Gtk.MessageDialog(transient_for=self.top, modal=True,
                                       message_type=Gtk.MessageType.QUESTION,
                                       buttons=Gtk.ButtonsType.YES_NO,
                                       text="Discard unsaved changes?")
            dialog.set_default_response(Gtk.ResponseType.NO)
            answer = dialog.run() == Gtk.ResponseType.YES
            dialog.destroy()
            self.emit("answer", flag=answer)
        elif config["clipboard"] and action in (1, 2):
            cb = Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD)
            if action == 1:
                cb.set_text(req["text"], -1)
            else:
                value = cb.wait_for_text() or ""
                if len(value.encode()) > 65536:
                    raise OverflowError()
                if not self.top.is_active():
                    raise ValueError()
                self.emit("pasted", text=value)
        else:
            raise ValueError()


windows = {}
order = deque()
config = {}


def run(req):
    op = req["op"]
    if op == "init":
        config.update(req)
        if not req["hidden"] and req.get("tray"):
            icon = Gtk.StatusIcon.new_from_icon_name("accessories-text-editor")
            icon.set_tooltip_text("X")
            icon.connect("activate", lambda *_: next(
                (w.top.present() for w in windows.values() if not w.closed), None))
            icon.set_visible(True)
            config["icon"] = icon
        if not req["hidden"] and req.get("notification"):
            from gi.repository import Gio
            proxy = Gio.DBusProxy.new_for_bus_sync(
                Gio.BusType.SESSION, Gio.DBusProxyFlags.DO_NOT_AUTO_START, None,
                "org.freedesktop.Notifications", "/org/freedesktop/Notifications",
                "org.freedesktop.Notifications", None)
            import html
            args = ("X", 0, "", "X", html.escape(req["notification"]), [], {}, 5000)
            proxy.call_sync("Notify", GLib.Variant("(susssasa{sv}i)", args),
                            Gio.DBusCallFlags.NO_AUTO_START, 2000, None)
    elif op == "next":
        for _ in range(len(order)):
            ident = order[0]
            order.rotate(-1)
            win = windows[ident]
            if win.overflow:
                win.overflow = False
                raise OverflowError()
            if win.events:
                event = win.events.popleft()
                if event["kind"] == "closed":
                    order.remove(ident)
                    del windows[ident]
                return event
        return None
    elif op == "open" and req["id"] not in windows:
        windows[req["id"]] = Window(req)
        order.append(req["id"])
    else:
        win = windows[req["id"]]
        if win.closed:
            raise ValueError()
        if op == "present":
            win.present(req)
        elif op == "perform":
            win.perform(req)
        elif op == "close":
            win.events.clear()
            win.overflow = False
            win.emit("closed")
            win.closed = True
            win.top.destroy()
        else:
            raise ValueError()
    return True


def dispatch(req, completed):
    try:
        respond({"ok": run(req)})
    except OverflowError:
        respond({"error": "overflow"})
    except Exception:
        respond({"error": "denied"})
    finally:
        completed.set()
    return False


def reader():
    try:
        for line in sys.stdin.buffer:
            done = threading.Event()
            GLib.idle_add(dispatch, json.loads(line), done)
            done.wait()
    finally:
        GLib.idle_add(Gtk.main_quit)


if __name__ == "__main__":
    try:
        available = initialize()
    except (ImportError, ValueError):
        available = False
    if not available:
        sys.stdin.buffer.readline()
        respond({"error": "no_desktop"})
        sys.exit(2)
    threading.Thread(target=reader, daemon=True).start()
    Gtk.main()
