#!/usr/bin/python3 -I
"""One ephemeral WebKitGTK context per trusted application window."""
import json
import os
import secrets
import stat
import sys
import threading
from collections import deque

windows = {}
order = deque()
config = {}
CSP = ("default-src 'none'; script-src 'self'; style-src 'self'; "
       "base-uri 'none'; form-action 'none'; frame-src 'none'; object-src 'none'; "
       "connect-src 'none'; worker-src 'none'; frame-ancestors 'none'")


def respond(**values):
    sys.stdout.buffer.write(json.dumps(values, ensure_ascii=False).encode() + b"\n")
    sys.stdout.buffer.flush()


class Page:
    def __init__(self, request):
        self.doc = request["document"]
        self.events = deque()
        self.closed = self.started = self.overflow = False
        self.selected = self.picker = self.file = self.bus = None
        self.token = self.subscription = None
        self.origin = "xloom://app" + str(self.doc["id"]) + "/"
        self.entry = self.origin + config["entry"]
        context = WebKit2.WebContext.new_ephemeral()
        context.set_sandbox_enabled(True)
        context.register_uri_scheme("xloom", self.resource)
        context.get_security_manager().register_uri_scheme_as_secure("xloom")
        context.connect("download-started", lambda _, download: download.cancel())
        self.view = WebKit2.WebView.new_with_context(context)
        self.view.drag_dest_unset()
        settings = self.view.get_settings()
        for key in ("enable-developer-extras", "enable-html5-local-storage",
                    "enable-html5-database", "allow-file-access-from-file-urls",
                    "allow-universal-access-from-file-urls", "enable-media-stream",
                    "enable-webrtc", "enable-dns-prefetch", "javascript-can-open-windows-automatically",
                    "javascript-can-access-clipboard", "enable-page-cache"):
            if settings.find_property(key):
                settings.set_property(key, False)
        self.view.connect("permission-request", lambda _, r: (r.deny(), True)[1])
        self.view.connect("run-file-chooser", lambda _, r: (r.cancel(), True)[1])
        self.view.connect("context-menu", lambda *_: True)
        self.view.connect("script-dialog", lambda *_: True)
        self.view.connect("decide-policy", self.policy)
        self.view.connect("web-process-terminated", lambda *_: self.close())
        self.view.connect("load-failed", self.failed)
        self.view.connect("close", lambda *_: self.close())
        self.manager = self.view.get_user_content_manager()
        self.manager.connect("script-message-received::xloom", self.message)
        self.manager.register_script_message_handler("xloom")
        self.top = Gtk.Window(title=request["title"])
        self.top.set_default_size(650, 480)
        self.top.connect("delete-event", lambda *_: self.close())
        self.top.add(self.view)
        if config["hidden"]:
            self.top.realize()
            self.view.realize()
        else:
            self.top.show_all()
        self.navigate()

    def failed(self, view, stage, uri, error):
        if error.matches(WebKit2.network_error_quark(), WebKit2.NetworkError.CANCELLED):
            return True
        GLib.idle_add(lambda: self.close() and False)
        return True

    def resource(self, req):
        uri = req.get_uri()
        name = uri[len(self.origin):]
        if (self.closed or uri != self.origin + name or name not in config["assets"]
                or req.get_web_view() != self.view or req.get_http_method() not in (None, "GET")):
            req.finish_error(GLib.Error.new_literal(Gio.io_error_quark(), "denied", Gio.IOErrorEnum.PERMISSION_DENIED))
            return
        data = config["assets"][name].encode()
        stream = Gio.MemoryInputStream.new_from_bytes(GLib.Bytes.new(data))
        response = WebKit2.URISchemeResponse.new(stream, len(data))
        headers = Soup.MessageHeaders.new(Soup.MessageHeadersType.RESPONSE)
        headers.append("Content-Security-Policy", CSP)
        headers.append("Cache-Control", "no-store")
        headers.append("X-Content-Type-Options", "nosniff")
        mime = {"html": "text/html", "css": "text/css", "js": "application/javascript"}
        content_type = mime[name.rsplit(".", 1)[-1]]
        headers.append("Content-Type", content_type + "; charset=utf-8")
        response.set_http_headers(headers)
        response.set_content_type(content_type)
        response.set_status(200, "OK")
        req.finish_with_response(response)

    def emit(self, kind, **values):
        if len(self.events) >= 64:
            self.overflow = True
        else:
            self.events.append(dict(document=self.doc, kind=kind, **values))

    def navigate(self):
        if self.closed:
            return False
        self.started = False
        self.manager.remove_all_scripts()
        self.secret = secrets.token_hex(32)
        post = ('(raw, gesture) => window.webkit.messageHandlers.xloom.postMessage('
                'JSON.stringify(["' + self.secret + '",raw,gesture]))')
        listener = ('Object.defineProperty(window,"x' + self.secret + '",{value:dispatch});')
        script = (config["bridge"].replace("__POST__", post).replace("__LISTEN__", listener)
                  .replace("__ID__", str(self.doc["id"])).replace("__GEN__", str(self.doc["generation"]))
                  .replace("__ENTRY__", json.dumps(self.entry)))
        self.manager.add_script(WebKit2.UserScript.new(script, WebKit2.UserContentInjectedFrames.TOP_FRAME,
                                WebKit2.UserScriptInjectionTime.START, None, None))
        self.view.load_uri(self.entry)
        return False

    def policy(self, _, decision, kind):
        if kind == WebKit2.PolicyDecisionType.RESPONSE:
            if decision.get_response().get_uri() in {self.origin + k for k in config["assets"]}:
                decision.use()
                return True
        elif kind == WebKit2.PolicyDecisionType.NAVIGATION_ACTION:
            action = decision.get_navigation_action()
            if action.get_request().get_uri() == self.entry and not self.closed:
                if not self.started:
                    self.started = True
                    decision.use()
                    return True
                if action.get_navigation_type() == WebKit2.NavigationType.RELOAD:
                    decision.ignore()
                    if self.doc["generation"] >= 9007199254740991:
                        return self.close()
                    self.clear()
                    self.secret = None
                    self.emit("refreshed")
                    self.doc = dict(self.doc, generation=self.doc["generation"] + 1)
                    GLib.idle_add(self.navigate)
                    return True
        decision.ignore()
        return True

    def message(self, _, result):
        if self.closed or not self.secret or self.view.get_uri() != self.entry:
            return
        try:
            raw = result.get_js_value().to_string()
            if len(raw.encode()) > 800000:
                return
            nonce, packet, active = json.loads(raw)
            if nonce == self.secret and isinstance(packet, str):
                self.emit("incoming", raw=packet, gesture=active is True and self.top.is_active())
        except (TypeError, ValueError):
            pass

    def clear(self):
        if self.subscription:
            self.bus.signal_unsubscribe(self.subscription)
            self.subscription = None
        if self.picker:
            self.bus.call("org.freedesktop.portal.Desktop", self.picker,
                          "org.freedesktop.portal.Request", "Close", None, None,
                          Gio.DBusCallFlags.NONE, 2000, None, None)
            self.picker = None
        if self.file is not None:
            os.close(self.file)
            self.file = None
        self.selected = self.token = None

    def pick(self, number):
        if not config["pick"] or not self.top.is_active() or self.picker:
            raise PermissionError()
        self.clear()
        self.bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
        handle = "x" + secrets.token_hex(16)
        sender = self.bus.get_unique_name()[1:].replace(".", "_")
        path = "/org/freedesktop/portal/desktop/request/" + sender + "/" + handle
        self.picker = path

        def result(bus, sender, obj, iface, name, params):
            if path != self.picker:
                return
            self.picker = None
            self.clear()
            code, values = params.unpack()
            uris = values.get("uris", [])
            if code == 0 and len(uris) == 1:
                location = Gio.File.new_for_uri(uris[0]).get_path()
                try:
                    if location:
                        fd = os.open(location, os.O_RDONLY | os.O_CLOEXEC | os.O_NOFOLLOW | os.O_NONBLOCK)
                        if stat.S_ISREG(os.fstat(fd).st_mode):
                            self.file, self.token = fd, secrets.token_hex(32)
                        else:
                            os.close(fd)
                except OSError:
                    pass
            self.selected = number
            self.emit("selected", number=number, token=self.token)

        self.subscription = self.bus.signal_subscribe("org.freedesktop.portal.Desktop",
            "org.freedesktop.portal.Request", "Response", path, None,
            Gio.DBusSignalFlags.NONE, result)
        options = {"handle_token": GLib.Variant("s", handle), "multiple": GLib.Variant("b", False)}
        def opened(bus, pending):
            try:
                if bus.call_finish(pending).unpack()[0] == path:
                    return
                reason = "no_portal"
            except GLib.Error as error:
                reason = ("timeout" if error.matches(Gio.io_error_quark(), Gio.IOErrorEnum.TIMED_OUT)
                          else "no_portal")
            if self.picker == path:
                self.clear()
                self.emit("error", reason=reason)

        self.bus.call("org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.FileChooser", "OpenFile",
            GLib.Variant("(ssa{sv})", ("", "Choose files", options)), None,
            Gio.DBusCallFlags.NONE, 1500, None, opened)

    def close(self):
        if not self.closed:
            self.closed = True
            self.clear()
            self.events.clear()
            self.emit("detached")
            self.manager.unregister_script_message_handler("xloom")
            self.top.destroy()
        return True


def run(req):
    op = req["op"]
    if op == "web" and not config:
        config.update(req)
    elif op == "next":
        for _ in range(len(order)):
            key = order[0]
            order.rotate(-1)
            page = windows[key]
            if page.overflow:
                raise OverflowError()
            if page.events:
                item = page.events.popleft()
                if item["kind"] == "detached":
                    order.remove(key)
                    del windows[key]
                if item["kind"] == "error":
                    raise RuntimeError(item["reason"])
                return item
        return None
    else:
        doc = req["document"]
        ident = doc["id"]
        if op == "open" and ident not in windows:
            windows[ident] = Page(req)
            order.append(ident)
            return True
        page = windows[ident]
        if page.closed or doc != page.doc or not page.secret:
            return False
        if op == "close":
            page.close()
        elif op == "pick":
            page.pick(req["number"])
        elif op == "cancel":
            page.clear()
        elif op == "deliver" and page.view.get_uri() == page.entry:
            if req["file"] and (page.token != req["file"]["token"] or page.selected != req["number"]):
                raise PermissionError()
            body = {k: req[k] for k in ("document", "number", "file", "text")}
            script = "window.x" + page.secret + "(" + json.dumps(body) + ")"
            page.view.evaluate_javascript(script, -1, None, None, None, None)
            page.clear()
        else:
            raise PermissionError()
    return True


def dispatch(req, done):
    try:
        respond(ok=run(req))
    except OverflowError:
        respond(error="overflow")
    except (GLib.Error, RuntimeError) as error:
        if req["op"] == "pick" or str(error) in ("no_portal", "timeout"):
            respond(error="timeout" if str(error) == "timeout" else "no_portal")
        else:
            respond(error="denied")
    except Exception:
        respond(error="denied")
    finally:
        done.set()
    return False


def serve():
    try:
        for line in sys.stdin.buffer:
            done = threading.Event()
            GLib.idle_add(dispatch, json.loads(line), done)
            done.wait()
    finally:
        GLib.idle_add(Gtk.main_quit)


def fail(reason):
    sys.stdin.buffer.readline()
    respond(error=reason)
    sys.exit(2)


if __name__ == "__main__":
    if not (os.getenv("WAYLAND_DISPLAY") or os.getenv("DISPLAY", "").startswith(":")):
        fail("no_desktop")
    try:
        import gi
        gi.require_version("Gtk", "3.0")
        gi.require_version("WebKit2", "4.1")
        gi.require_version("Soup", "3.0")
        from gi.repository import Gtk, GLib, Gio, WebKit2, Soup
    except (ImportError, ValueError):
        fail("no_engine")
    if not Gtk.init_check()[0]:
        fail("no_desktop")
    threading.Thread(target=serve, daemon=True).start()
    Gtk.main()
    for page in list(windows.values()):
        page.close()
