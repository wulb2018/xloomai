"""X 命名共享区。使用 with Segment.create(...) 或 with Segment.open(...)。"""
import ctypes as c
import os
from pathlib import Path
import struct
import threading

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
_error = _bind("xm_error", c.c_char_p)


def _key(name):
    if "\0" in name:
        raise ValueError("共享区名称含空字符")
    return name.encode("utf-8")


class Segment:
    def __init__(self, name, *, size=None, writable=False):
        self._lock = threading.Lock()
        if size is None:
            self._h = _open(_key(name), bool(writable))
        else:
            if not 0 < size <= _size(-1).value:
                raise ValueError("共享区容量无效")
            self._h = _create(_key(name), size)
        if not self._h:
            raise OSError(_error().decode())
        self._size = _length(self._h)

    @classmethod
    def create(cls, name, size):
        if size is None:
            raise ValueError("请指定共享区容量")
        return cls(name, size=size)

    @classmethod
    def open(cls, name, writable=False):
        return cls(name, writable=writable)

    @property
    def size(self):
        return self._size

    def _check(self, offset, length):
        if not self._h:
            raise ValueError("共享区已关闭")
        if offset < 0 or length < 0 or offset + length > self.size:
            raise ValueError("共享区越界")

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

    def close(self):
        with self._lock:
            if self._h:
                _close(self._h)
                self._h = None

    def __copy__(self):
        raise TypeError("共享区句柄不可复制，请使用 Segment.open")

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()
