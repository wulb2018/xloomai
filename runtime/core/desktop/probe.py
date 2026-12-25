"""Hidden desktop event and shutdown probe. No application windows or external URLs."""
import ctypes as c
import json
import os
from pathlib import Path
import queue
import re
import subprocess
import sys
import threading

P, I, U = c.c_void_p, c.c_int, c.c_ulong


def bind(lib, name, result, *args):
    f = getattr(lib, name)
    f.restype, f.argtypes = result, args
    return f


class NoDesktop(Exception):
    pass


def require(ok, operation):
    if not ok:
        raise RuntimeError(operation)


def win32(dispatch):
    ui = c.WinDLL("user32", winmode=0x800)
    create = bind(ui, "CreateWindowExW", P, U, c.c_wchar_p, c.c_wchar_p, U, I, I, I, I, P, P, P, P)
    window = create(0, "STATIC", "", 0x80000000, 0, 0, 16, 16, None, None, None, None)
    if not window:
        raise NoDesktop()
    try:
        require(not bind(ui, "IsWindowVisible", I, P)(window), "unexpected visibility")
        thread = bind(ui, "GetWindowThreadProcessId", U, P, P)(window, None)
        require(thread == threading.get_native_id(), "wrong window owner")
        post = bind(ui, "PostMessageW", I, P, U, c.c_size_t, c.c_ssize_t)
        peek = bind(ui, "PeekMessageW", I, P, P, U, U, U)
        # Aligned storage for MSG including lPrivate on x64.
        msg = (c.c_uint64 * 8)()
        for index in range(2):
            code = 0x8000 + index
            require(post(window, code, 0, 0), "PostMessage")
            require(peek(msg, window, code, code, 1), "PeekMessage")
            dispatch()
    finally:
        require(bind(ui, "DestroyWindow", I, P)(window), "DestroyWindow")


def x11(dispatch):
    display = os.environb.get(b"DISPLAY", b"")
    if not re.fullmatch(rb":[0-9]+(?:\.[0-9]+)?", display):
        raise NoDesktop()
    lib = c.CDLL("/usr/lib/x86_64-linux-gnu/libX11.so.6")
    d = bind(lib, "XOpenDisplay", P, c.c_char_p)(display)
    if not d:
        raise NoDesktop()
    try:
        root = bind(lib, "XDefaultRootWindow", U, P)(d)
        create = bind(lib, "XCreateSimpleWindow", U, P, U, I, I, U, U, U, U, U)
        window = create(d, root, 0, 0, 16, 16, 0, 0, 0)
        require(window, "XCreateSimpleWindow")
        sync = bind(lib, "XSync", I, P, I)
        try:
            bind(lib, "XSelectInput", I, P, U, c.c_long)(d, window, 1 << 22)
            take = bind(lib, "XCheckTypedWindowEvent", I, P, U, I, P)
            store = bind(lib, "XStoreName", I, P, U, c.c_char_p)
            event = (c.c_long * 24)()
            for value in (b"first", b"late"):
                store(d, window, value)
                sync(d, 0)
                require(take(d, window, 28, event), "PropertyNotify")
                dispatch()
        finally:
            bind(lib, "XDestroyWindow", I, P, U)(d, window)
            sync(d, 0)
    finally:
        bind(lib, "XCloseDisplay", I, P)(d)


class Session:
    def __init__(self, generation):
        self.generation = generation
        self.closed = threading.Event()
        self.leave = threading.Event()
        self.events = queue.Queue()
        self.owner = threading.Thread(target=self.run)

    def dispatch(self):
        require(threading.current_thread() is self.owner, "wrong dispatch thread")
        if self.closed.is_set():
            self.events.put("rejected")
            return
        self.events.put("entered")
        if self.generation == 1:
            require(self.leave.wait(4), "callback blocked")
        else:
            self.closed.set()  # Request shutdown here. Only the manager joins.
        self.events.put("returned")

    def run(self):
        try:
            (win32 if os.name == "nt" else x11)(self.dispatch)
            self.events.put("destroyed")
        except NoDesktop:
            self.events.put("no_desktop")
        except Exception as e:
            self.events.put(str(e))

    def start(self):
        self.owner.start()
        event = self.events.get(timeout=5)
        if event == "no_desktop":
            self.owner.join()
            raise NoDesktop()
        require(event == "entered", event)

    def drain(self):
        self.owner.join(timeout=5)
        require(not self.owner.is_alive(), "owner still active")
        sequence = [self.events.get_nowait() for _ in range(3)]
        require(sequence == ["returned", "rejected", "destroyed"], str(sequence))
        return sequence + ["joined"]


def observe():
    if os.name == "nt":
        ui = c.WinDLL("user32", winmode=0x800)
        desktop = bind(ui, "OpenInputDesktop", P, U, I, U)(0, 0, 1)
        if not desktop:
            raise NoDesktop()
        bind(ui, "CloseDesktop", I, P)(desktop)
    else:
        if not os.environ.get("DISPLAY"):
            raise NoDesktop()
        try:
            lib = c.CDLL("/usr/lib/x86_64-linux-gnu/libX11.so.6")
        except OSError as exc:
            raise NoDesktop() from exc
        require(bind(lib, "XInitThreads", I)(), "XInitThreads")
    old, new = Session(1), Session(2)
    old.start()
    try:
        old.closed.set()
        old.closed.set()
        require(old.owner.is_alive() and old.events.empty(), "premature release")
        new.start()
        current = new.drain()
    finally:
        old.leave.set()
        previous = old.drain()
    return dict(backend="win32" if os.name == "nt" else "x11", old=previous,
                current=current, visible=False, owner_checked=True)


if __name__ == "__main__":
    if sys.argv[1:] == ["--worker"]:
        try:
            print(json.dumps(observe()))
        except NoDesktop:
            print(json.dumps(dict(error="no_desktop", origin="library")))
            sys.exit(2)
    else:
        env = os.environ.copy()
        for key in ("LD_PRELOAD", "LD_LIBRARY_PATH", "LD_AUDIT"):
            env.pop(key, None)
        try:
            p = subprocess.run([sys.executable, "-B", str(Path(__file__).resolve()), "--worker"],
                               timeout=12, env=env, stdin=subprocess.DEVNULL)
            sys.exit(p.returncode)
        except subprocess.TimeoutExpired:
            print(json.dumps(dict(error="timeout")))
            sys.exit(1)
