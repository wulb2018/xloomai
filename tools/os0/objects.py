"""L44 and L13. Share 141's local filesystem and privilege checks."""
from contextlib import ExitStack
import ctypes as c
import json
import ntpath
import os
from pathlib import Path
import subprocess
import sys
import tempfile

from files import environment, WIN

HERE = Path(__file__).resolve()


def reader(path):
    if not WIN:
        return path.open("rb", buffering=0)
    # Match the share-read/write/delete contract of std::fs::File.
    import msvcrt
    kernel = c.WinDLL("kernel32", use_last_error=True)
    create = kernel.CreateFileW
    create.argtypes = (c.c_wchar_p, c.c_ulong, c.c_ulong, c.c_void_p, c.c_ulong, c.c_ulong, c.c_void_p)
    create.restype = c.c_void_p
    handle = create(str(path), 0x80000000, 7, None, 3, 0, None)
    if handle == c.c_void_p(-1).value:
        raise c.WinError()
    try:
        fd = msvcrt.open_osfhandle(handle, os.O_RDONLY | os.O_BINARY)
    except BaseException:
        kernel.CloseHandle(c.c_void_p(handle))
        raise
    return os.fdopen(fd, "rb", buffering=0)


def check(actual, expected):
    if actual != expected:
        raise ValueError("unexpected sample")
    return actual


def lifecycle(root):
    old, moved = root / "original", root / "moved"
    old.write_bytes(b"abcdef")
    report = {}
    with reader(old) as first, reader(old) as second:
        check(first.read(2), b"ab")
        old.rename(moved)
        old.write_bytes(b"new")
        check(old.read_bytes(), b"new")
        check(second.read(1), b"a")
        report["positions_after_replace"] = check([first.tell(), second.tell()], [2, 1])
        report["remaining"] = list(check(first.read(8), b"cdef"))
        check(first.read(1), b"")
        with moved.open("r+b", buffering=0) as writer:
            writer.seek(0, os.SEEK_END)
            writer.write(b"g")
            report["after_eof"] = list(check(first.read(1), b"g"))
            writer.truncate(1)
            check(first.read(1), b"")
            report["position_after_shrink"] = check(first.tell(), 7)
            try:
                first.seek(-8, os.SEEK_CUR)
            except OSError as e:
                report["failed_seek_errno"] = e.errno
            else:
                raise ValueError("negative seek succeeded")
            report["position_after_failure"] = check(first.tell(), 7)
            writer.seek(7)
            writer.write(b"h")
            report["after_regrowth"] = list(check(first.read(1), b"h"))
            check(second.tell(), 1)
            report["independent"] = list(check(second.read(7), bytes(6) + b"h"))
    return report


def opaque(root):
    raw = "n\ud800 x\udc00" if WIN else os.fsdecode(b"n\xff x\x80")
    path = root / raw
    path.write_bytes(b"real")
    check(raw in os.listdir(root), True)
    renamed = root / (raw + "-copy")
    path.rename(renamed)
    check(renamed.read_bytes(), b"real")
    renamed.unlink()
    try:
        (root / "nul-name\x00suffix").open("xb")
    except ValueError:
        check((root / "nul-name").exists(), False)
    else:
        raise ValueError("NUL accepted")
    # Child checks only synthetic keys; no inherited environment is reported.
    code = ("import os,sys; k='L13_VALUE'; "
            "print(int(k in os.environ),int(os.getenv(k)==''),int(os.getenv(k)==sys.argv[1]))")
    observations = []
    for env in ({}, {"L13_VALUE": ""}, {"L13_VALUE": raw}):
        out = subprocess.check_output([sys.executable, "-I", "-B", "-c", code, raw],
                                      env=env, cwd=root, timeout=5)
        observations.append(list(map(int, out.split())))
    check(observations, [[0, 0, 0], [1, 1, 0], [1, 0, 1]])
    unc = r"\\example.invalid\share\dir"
    drive, tail = ntpath.splitdrive(unc)
    check((drive, tail), (r"\\example.invalid\share", r"\dir"))
    return dict(unc_lexical_only=[drive, tail], env_present_empty_equal=observations,
                name_units=list(raw.encode("utf-16-le", "surrogatepass") if WIN else os.fsencode(raw)),
                nul_rejected=True, rename_read_remove=True)


def once():
    with ExitStack() as stack:
        base = HERE.parents[2] / "target" if WIN else "/var/tmp"
        root = Path(stack.enter_context(tempfile.TemporaryDirectory(dir=base)))
        report = dict(environment=environment(root), reader=lifecycle(root), path=opaque(root))
        other = Path(tempfile.gettempdir() if WIN else "/dev/shm")
        report["cross_volume"] = "unavailable"
        if other.is_dir() and other.stat().st_dev != root.stat().st_dev:
            environment(other)
            destination = Path(stack.enter_context(tempfile.TemporaryDirectory(dir=other))) / "dst"
            source = root / "src"
            source.write_bytes(b"local")
            try:
                source.rename(destination)
            except OSError as e:
                report["cross_volume"] = dict(errno=e.errno, winerror=getattr(e, "winerror", None))
                check(source.read_bytes(), b"local")
                check(destination.exists(), False)
            else:
                raise ValueError("unexpected cross-volume rename")
        return report


if __name__ == "__main__":
    if not WIN and os.geteuid() == 0:
        os.execvp("setpriv", ["setpriv", "--reuid=65534", "--regid=65534", "--clear-groups",
                              "--no-new-privs", sys.executable, "-B", str(HERE)])
    print(json.dumps(check(once(), once()), indent=2, sort_keys=True))
