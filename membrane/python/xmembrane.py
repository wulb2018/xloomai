"""X 命名共享区。使用 with Segment.create(...) 或 with Segment.open(...)。"""
import ctypes as c
import os
from pathlib import Path
import struct
import threading
import time

_name = "x_membrane.dll" if os.name == "nt" else "libx_membrane.so"
_default = Path(__file__).resolve().parents[2] / "target" / "debug" / _name
_lib = c.CDLL(os.environ.get("X_MEMBRANE_LIB", str(_default)))
_ptr, _size = c.c_void_p, c.c_size_t


def _bind(name, result, *args):
    fn = getattr(_lib, name)
    fn.restype, fn.argtypes = result, args
    return fn


_create = _bind("xm_create", _ptr, c.c_char_p, _size)
_open = _bind("xm_open", _ptr, c.c_char_p, c.c_int)
_close = _bind("xm_close", None, _ptr)
_length = _bind("xm_size", _size, _ptr)
_read = _bind("xm_read", c.c_int, _ptr, _size, _ptr, _size)
_write = _bind("xm_write", c.c_int, _ptr, _size, _ptr, _size)
_wait = _bind("xm_wait", c.c_int, _ptr, _size, _ptr, _size, c.c_int64)
_notify = _bind("xm_notify", c.c_int, _ptr)
_cancel = _bind("xm_cancel", None, _ptr)
_error = _bind("xm_error", c.c_char_p)


def _key(name):
    if "\0" in name:
        raise ValueError("the shared region name has a null character")
    return name.encode("utf-8")


class Segment:
    def __init__(self, name, *, size=None, writable=False):
        self._lock = threading.Condition(threading.Lock())
        self._waiting = 0
        if size is None:
            self._h = _open(_key(name), bool(writable))
        else:
            if not 0 < size <= _size(-1).value:
                raise ValueError("invalid shared region size")
            self._h = _create(_key(name), size)
        if not self._h:
            raise OSError(_error().decode())
        self._size = _length(self._h)

    @classmethod
    def create(cls, name, size):
        if size is None:
            raise ValueError("give the size of the shared region")
        return cls(name, size=size)

    @classmethod
    def open(cls, name, writable=False):
        return cls(name, writable=writable)

    @property
    def size(self):
        return self._size

    def _check(self, offset, length):
        if not self._h:
            raise ValueError("the shared region is closed")
        if offset < 0 or length < 0 or offset + length > self.size:
            raise ValueError("shared region access out of bounds")

    def read(self, offset, length):
        with self._lock:
            self._check(offset, length)
            buf = c.create_string_buffer(length)
            if _read(self._h, offset, buf, length):
                raise OSError(_error().decode())
            return buf.raw

    def write(self, offset, data):
        data = bytes(data)
        with self._lock:
            self._check(offset, len(data))
            if _write(self._h, offset, data, len(data)):
                raise OSError(_error().decode())

    def get(self, offset, fmt):
        return struct.unpack(fmt, self.read(offset, struct.calcsize(fmt)))

    def put(self, offset, fmt, *values):
        self.write(offset, struct.pack(fmt, *values))

    def wait(self, offset, old, timeout=None):
        """等 offset 处的字节变得和 old 不同。True 是变了，False 是超过 timeout 秒。

        开始时已经不同就立刻返回。连续几次写入可能只醒一次，所以应当等一个每次加一的序号。
        """
        old = bytes(old)
        end = None if timeout is None else time.monotonic() + timeout
        while True:
            # 分段等，主线程才能处理 Ctrl+C。
            left = 0.5 if end is None else min(0.5, max(0, end - time.monotonic()))
            with self._lock:
                self._check(offset, len(old))
                h = self._h
                self._waiting += 1
            try:
                status = _wait(h, offset, old, len(old), -int(-left * 1000 // 1))
                error = _error() if status < 0 else None
            finally:
                with self._lock:
                    self._waiting -= 1
                    self._lock.notify_all()
            if status > 0:
                return True
            if status < 0:
                raise OSError(error.decode())
            if end is not None and time.monotonic() >= end:
                return False

    def notify(self):
        """直接写映射的程序写完后调用。write 和 put 会自动通知。"""
        with self._lock:
            self._check(0, 0)
            if _notify(self._h):
                raise OSError(_error().decode())

    def close(self):
        """正在进行的 wait 会抛出 OSError，等它们都返回后再释放共享区。"""
        with self._lock:
            h, self._h = self._h, None
            if not h:
                return
            _cancel(h)
            self._lock.wait_for(lambda: self._waiting == 0)
        _close(h)

    def __copy__(self):
        raise TypeError("a shared region handle cannot be copied; use Segment.open")

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()
