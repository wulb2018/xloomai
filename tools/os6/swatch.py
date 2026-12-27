"""Opt-in, guest-local ScreenCast check. No desktop fallback or image files."""
import os
from pathlib import Path
import secrets
import select
import subprocess
import sys
import tempfile

import gi
gi.require_version("Gtk", "3.0")
from gi.repository import Gio, GLib, Gtk

ROOT = "/org/freedesktop/portal/desktop"
NAME = "org.freedesktop.portal.Desktop"
API = "org.freedesktop.portal."
V = GLib.Variant
WINDOW = (432, 272)
GUEST = (1024, 768)


def check_source(win, props):
    # ScreenCast.size is compositor metadata. Mutter can report the monitor
    # geometry for a window stream. Never use it to index the image.
    if props.get("source_type") != 2 or "position" in props or not win.get_mapped():
        raise RuntimeError("expected a mapped window stream")
    surface = win.get_window()
    monitor = win.get_display().get_monitor_at_window(surface)
    size = tuple(props.get("size", ()))
    actual = (surface.get_width(), surface.get_height())
    print(f"Portal {size}, GTK {actual}", flush=True)
    expected = GUEST if win.guest_mode else WINDOW
    if win.guest_mode:
        rect = monitor.get_geometry()
        if (rect.width, rect.height) != GUEST:
            raise RuntimeError("guest display changed")
    frames = {expected}
    if not win.guest_mode:
        frames.add((864, 544))
    if actual != expected or (size and size not in frames):
        raise RuntimeError("unexpected window geometry, refusing frame")
    return frames


def center_pixel(sample, frames):
    caps = sample.get_caps()
    info = caps.get_structure(0)
    w, h = (info.get_value(k) for k in ("width", "height"))
    buf = sample.get_buffer()
    print(f"Frame {w}x{h}", flush=True)
    if ((w, h) not in frames or info.get_value("format") != "RGBA"
            or buf.get_size() != w*h*4):
        raise RuntimeError("unexpected window layout")

    def read(x):
        return bytes(buf.extract_dup(4*((h//2)*w+x), 4))

    if read(w//8) != b"\xff\x00\xff\xff" or read(7*w//8) != b"\xff\xff\x00\xff":
        raise RuntimeError("window markers mismatch")
    return read(w//2)


def token():
    return "x26" + secrets.token_hex(12)


class Cancelled(Exception):
    pass


class Portal:
    def __init__(self):
        self.bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
        self.sender = self.bus.get_unique_name()[1:].replace(".", "_")
        self.session = None
        self.revoked = False

    def close(self, path, kind):
        self.bus.call_sync(NAME, path, API + kind, "Close", None, None,
                           Gio.DBusCallFlags.NONE, 3000, None)

    def ask(self, method, args, signature, options):
        key = token()
        path = ROOT + "/request/" + self.sender + "/" + key
        options["handle_token"] = V("s", key)
        result = []
        loop = GLib.MainLoop()

        def response(bus, sender, obj, iface, signal, params):
            result.append(params.unpack())
            loop.quit()

        sub = self.bus.signal_subscribe(NAME, API + "Request", "Response", path,
                                        None, Gio.DBusSignalFlags.NONE, response)
        try:
            reply = self.bus.call_sync(NAME, ROOT, API + "ScreenCast", method,
                                       V(signature, args + (options,)), None,
                                       Gio.DBusCallFlags.NONE, 5000, None)
            if reply.unpack()[0] != path:
                raise RuntimeError("unexpected portal request")
            timer = GLib.timeout_add_seconds(45, loop.quit)
            loop.run()
            if not result:
                self.close(path, "Request")
                raise TimeoutError(method)
            GLib.source_remove(timer)
            code, values = result[0]
            if code == 1 and method in ("SelectSources", "Start"):
                raise Cancelled
            if code:
                raise RuntimeError(f"{method} failed ({code})")
            return values
        finally:
            self.bus.signal_unsubscribe(sub)

    def select(self):
        self.session = self.ask("CreateSession", (), "(a{sv})",
                                {"session_handle_token": V("s", token())})["session_handle"]
        self.sub = self.bus.signal_subscribe(
            NAME, API + "Session", "Closed", self.session, None, Gio.DBusSignalFlags.NONE,
            lambda *_: setattr(self, "revoked", True))
        self.ask("SelectSources", (self.session,), "(oa{sv})",
                 {"types": V("u", 2), "multiple": V("b", False), "cursor_mode": V("u", 1)})
        streams = self.ask("Start", (self.session, ""), "(osa{sv})", {})["streams"]
        if len(streams) != 1 or streams[0][1].get("source_type") != 2:
            raise RuntimeError("single window identity unavailable")
        return streams[0]

    def finish(self):
        if self.session:
            self.bus.signal_unsubscribe(self.sub)
            if not self.revoked:
                self.close(self.session, "Session")
            print("Session closed", flush=True)

    def pixel(self, node, props, win):
        from gi.repository import Gst
        frames = check_source(win, props)
        reply, fds = self.bus.call_with_unix_fd_list_sync(
            NAME, ROOT, API + "ScreenCast", "OpenPipeWireRemote",
            V("(oa{sv})", (self.session, {})), None,
            Gio.DBusCallFlags.NONE, 5000, None, None)
        fd = fds.get(reply.unpack()[0])
        pipe = None
        try:
            pipe = Gst.parse_launch(
                f"pipewiresrc fd={fd} path={int(node)} num-buffers=1 ! "
                "videoconvert ! video/x-raw,format=RGBA ! appsink name=sample sync=false max-buffers=1")
            pipe.set_state(Gst.State.PLAYING)
            sink = pipe.get_by_name("sample")
            sample = sink.emit("try-pull-sample", 6 * Gst.SECOND)
            if not sample:
                raise RuntimeError("no PipeWire frame")
            return center_pixel(sample, frames)
        finally:
            if pipe is not None:
                pipe.set_state(Gst.State.NULL)
            os.close(fd)


def draw_window(guest_mode=False):
    win = Gtk.Window(title="X L26")
    win.guest_mode = guest_mode
    win.set_decorated(False)
    win.set_resizable(guest_mode)
    win.set_default_size(*(GUEST if guest_mode else WINDOW))
    if guest_mode:
        win.fullscreen()
    box = Gtk.Box()
    box.set_homogeneous(True)
    win.add(box)
    for color in ("#ff00ff", "#00ffff", "#00ffff", "#ffff00"):
        cell = Gtk.EventBox()
        css = Gtk.CssProvider()
        css.load_from_data(("* { background-color: " + color + "; }").encode())
        cell.get_style_context().add_provider(css, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION)
        box.pack_start(cell, True, True, 0)
    win.show_all()
    return win


def pump():
    while Gtk.events_pending():
        Gtk.main_iteration_do(False)


def run(mode, folder):
    if mode in ("allow", "guest"):
        gi.require_version("Gst", "1.0")
        from gi.repository import Gst
        Gst.init(None)
        for element in ("pipewiresrc", "videoconvert", "appsink"):
            if not Gst.ElementFactory.find(element):
                raise RuntimeError("missing " + element)
    portal = Portal()
    win = draw_window(mode == "guest")
    if mode == "guest":
        mode = "allow"
        loop = GLib.MainLoop()
        GLib.timeout_add(500, loop.quit)
        loop.run()
    pump()
    with subprocess.Popen(["./swatch",mode], cwd=folder, stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE) as host:
        try:
            if not select.select([host.stdout], [], [], 8)[0] or host.stdout.readline() != b"REQUEST\n":
                raise RuntimeError("no X request")
            try:
                node, props = portal.select()
            except Cancelled:
                if mode != "cancel":
                    raise RuntimeError("user cancelled, no frame requested") from None
                packet = b"D"
            else:
                if mode != "allow" or portal.revoked or not win.get_mapped():
                    raise RuntimeError("no capture requested")
                packet = b"P" + portal.pixel(node, props, win)
            pump()
            if mode == "allow" and (portal.revoked or not win.get_mapped()):
                raise RuntimeError("session ended")
            host.stdin.write(packet)
            host.stdin.flush()
            for _ in range(100):
                pump()
                if mode == "allow" and (portal.revoked or not win.get_mapped()):
                    raise RuntimeError("session revoked")
                if select.select([host.stdout], [], [], .05)[0]:
                    break
            else:
                raise TimeoutError("X delivery")
            answer = host.stdout.readline()
            if host.wait(timeout=3) or not answer.startswith(b"X "):
                raise RuntimeError("X rejected the result")
            print(answer.decode().strip(), flush=True)
        finally:
            if host.poll() is None:
                host.kill()
                host.wait()
            portal.finish()
            win.destroy()
            pump()


if __name__ == "__main__":
    if sys.argv[1:] not in (["cancel"], ["allow"], ["guest"]):
        sys.exit("Choose cancel, allow or guest explicitly")
    import shutil
    with tempfile.TemporaryDirectory() as tmp:
        for name in ("swatch", "swatch.Client.xs", "swatch.Client.tools.json"):
            shutil.copyfile(Path(__file__).resolve().with_name(name), Path(tmp)/name)
        (Path(tmp)/"swatch").chmod(0o700)
        run(sys.argv[1], tmp)
