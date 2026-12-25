"""186: system SQLite C ABI, fixed in-memory fixtures only. No Python DB wrapper."""
import ctypes as c
import json
import os
from pathlib import Path
import subprocess
import sys
from contextlib import contextmanager

WIN = sys.platform == "win32"
P, I, S = c.c_void_p, c.c_int, c.c_char_p
OUT = c.POINTER(P)
# First item is the return type. Borrowed column pointers are NOT c_char_p:
# the length comes from sqlite3_column_bytes, not a NUL terminator.
ABI = {
    "libversion": (S,), "libversion_number": (I,), "sourceid": (S,),
    "open_v2": (I, S, OUT, I, S), "close": (I, P),
    "db_filename": (S, P, S), "get_autocommit": (I, P),
    "prepare_v2": (I, P, S, I, OUT, c.POINTER(S)),
    "bind_text": (I, P, I, S, I, P), "bind_blob": (I, P, I, P, I, P),
    "bind_null": (I, P, I), "clear_bindings": (I, P), "reset": (I, P),
    "step": (I, P), "finalize": (I, P),
    "column_count": (I, P), "column_type": (I, P, I),
    "column_int64": (c.c_int64, P, I), "column_text": (P, P, I),
    "column_blob": (P, P, I), "column_bytes": (I, P, I),
    "errcode": (I, P), "extended_errcode": (I, P),
    "next_stmt": (P, P, P), "stmt_busy": (I, P),
}
OK, BUSY, CONSTRAINT, ROW, DONE = 0, 5, 19, 100, 101
UNIQUE = CONSTRAINT | (8 << 8)
INTEGER, TEXT, BLOB, NULL = 1, 3, 4, 5
TRANSIENT = P(-1)  # SQLite's documented copy-before-return sentinel.
UNBOUND = object()
INSERT = b"INSERT INTO items(label, payload) VALUES (?1, ?2)"
SELECT = b"SELECT id, label, payload FROM items ORDER BY id"
COUNT = b"SELECT count(*) FROM items"


def check(ok, stage):
    if not ok:
        raise RuntimeError("SQLite probe failed: " + stage)


def load():
    check(c.sizeof(P) == 8 and c.sizeof(I) == 4, "host widths")
    if WIN:
        system32 = 0x800  # LOAD_LIBRARY_SEARCH_SYSTEM32
        kernel = c.WinDLL("kernel32.dll", winmode=system32)
        buf = c.create_unicode_buffer(32768)
        kernel.GetSystemDirectoryW.argtypes = [c.c_wchar_p, c.c_uint]
        kernel.GetSystemDirectoryW.restype = c.c_uint
        check(0 < kernel.GetSystemDirectoryW(buf, len(buf)) < len(buf), "system directory")
        root = Path(buf.value).resolve(strict=True)
        name = "winsqlite3.dll"
    else:
        check(sys.platform == "linux", "target")
        root = Path("/usr/lib/x86_64-linux-gnu")
        name = "libsqlite3.so.0"
    path = (root / name).resolve(strict=True)
    check(path.parent == root and path.is_file(), "trusted location")
    with path.open("rb") as binary:
        if WIN:
            check(path.name.lower() == name, "system DLL")
            binary.seek(60)
            binary.seek(int.from_bytes(binary.read(4), "little"))
            check(binary.read(6) == b"PE\0\0\x64\x86", "PE AMD64")
        else:
            stat = path.stat()
            check(path.name.startswith(name + ".") and stat.st_uid == 0
                  and not stat.st_mode & 0o022, "system library")
            header = binary.read(20)
            check(header[:6] == b"\x7fELF\x02\x01" and header[18:] == b"\x3e\0", "ELF x86_64")
    if WIN:
        lib = c.WinDLL(str(path), winmode=system32)
        kernel.GetModuleFileNameW.argtypes = [P, c.c_wchar_p, c.c_uint]
        kernel.GetModuleFileNameW.restype = c.c_uint
        check(0 < kernel.GetModuleFileNameW(lib._handle, buf, len(buf)) < len(buf)
              and Path(buf.value).resolve(strict=True) == path, "loaded module")
    else:
        lib = c.CDLL(str(path), mode=os.RTLD_LOCAL | os.RTLD_NOW)
    missing = []
    for suffix, sig in ABI.items():
        symbol = "sqlite3_" + suffix
        try:
            fn = getattr(lib, symbol)
        except AttributeError:
            missing.append(symbol)
            continue
        fn.restype, fn.argtypes = sig[0], list(sig[1:])
        setattr(lib, suffix, fn)
    check(not missing, "missing " + ", ".join(missing))
    return lib, dict(library=name, file=path.name, architecture="x86_64",
                     format="PE" if WIN else "ELF", version=lib.libversion().decode(),
                     version_number=lib.libversion_number(), source_id=lib.sourceid().decode(),
                     required=sorted("sqlite3_" + k for k in ABI))


class Database:
    def __init__(self, api):
        self.api = api
        self.db = P()
        self.prepared = self.finalized = 0
        self.history = []

    def __enter__(self):
        # READWRITE | CREATE | MEMORY | PRIVATECACHE. No URI, extension or user path.
        rc = self.api.open_v2(b":memory:", c.byref(self.db), 2 | 4 | 0x80 | 0x40000, None)
        if rc != OK:
            if self.db.value:
                self.api.close(self.db)
            raise RuntimeError(f"open_v2: {rc}")
        return self

    def __exit__(self, *_):
        # Statement context managers run first. No calls on a successfully closed handle.
        if self.db.value:
            self.close(OK)

    def error(self, rc):
        # Copy before reset, finalize, rollback or any later SQL.
        return dict(rc=rc, primary=self.api.errcode(self.db),
                    extended=self.api.extended_errcode(self.db))

    def pending(self):
        stmt = None
        count = 0
        while (stmt := self.api.next_stmt(self.db, stmt)):
            count += 1
            check(count <= self.prepared, "statement list")
        return count

    def close(self, expected):
        rc = self.api.close(self.db)
        if rc == OK:
            self.db = P()
            result = dict(rc=rc)
        else:
            result = self.error(rc)
            check(result["primary"] == rc, "close error code")
        check(rc == expected, "close")
        return result

    @contextmanager
    def statement(self, sql, final=OK):
        stmt = P()
        rc = self.api.prepare_v2(self.db, sql, len(sql), c.byref(stmt), None)
        check(rc == OK and stmt.value, "prepare")
        self.prepared += 1
        try:
            yield stmt
        finally:
            # Even a nonzero finalize consumes the statement. Never try it twice.
            rc = self.api.finalize(stmt)
            self.finalized += 1
            check(rc == final, f"finalize returned {rc}")
            self.last_finalize = rc

    def execute(self, sql):
        with self.statement(sql) as stmt:
            check(self.api.step(stmt) == DONE, "execute")

    def scalar(self, sql):
        with self.statement(sql) as stmt:
            check(self.api.step(stmt) == ROW and self.api.column_type(stmt, 0) == INTEGER, "scalar")
            value = self.api.column_int64(stmt, 0)
            check(self.api.step(stmt) == DONE, "one row")
            return value

    def state(self, stage, size, active):
        auto = self.api.get_autocommit(self.db)
        count = self.scalar(COUNT)
        check(auto == int(not active) and count == size, stage)
        self.history.append(dict(stage=stage, autocommit=bool(auto), visible=count))

    def bind(self, stmt, label, payload):
        # Both buffers are writable so overwriting the original after binding
        # can distinguish TRANSIENT copies from a deferred read.
        text = label.encode("utf8")
        buf = c.create_string_buffer(text)
        check(self.api.bind_text(stmt, 1, buf, len(text), TRANSIENT) == OK, "bind_text")
        c.memset(buf, 0x78, len(text))
        if payload is UNBOUND:
            return
        if payload is None:
            check(self.api.bind_null(stmt, 2) == OK, "bind_null")
            return
        buf = c.create_string_buffer(payload)  # Non-NULL even when length is zero.
        check(self.api.bind_blob(stmt, 2, buf, len(payload), TRANSIENT) == OK, "bind_blob")
        c.memset(buf, 0x78, len(payload))

    def insert(self, label, payload):
        with self.statement(INSERT) as stmt:
            self.bind(stmt, label, payload)
            check(self.api.step(stmt) == DONE, "insert")

    def copied_row(self, stmt):
        api = self.api
        check(api.column_count(stmt) == 3 and api.column_type(stmt, 0) == INTEGER, "id")
        row = dict(id=api.column_int64(stmt, 0))
        for col, key in ((1, "label"), (2, "payload")):
            kind = api.column_type(stmt, col)
            if kind == NULL:
                # NULL and a zero-length blob both have zero bytes. Keep the tag.
                row[key] = dict(kind="null", length=api.column_bytes(stmt, col), value=None)
                continue
            check(kind == (TEXT if col == 1 else BLOB), "column type")
            ptr = (api.column_text if kind == TEXT else api.column_blob)(stmt, col)
            n = api.column_bytes(stmt, col)
            check(n >= 0 and (ptr or (kind == BLOB and n == 0)), "column data")
            raw = c.string_at(ptr, n) if n else b""
            row[key] = dict(kind="text" if kind == TEXT else "blob", length=n,
                            value=raw.decode("utf8") if kind == TEXT else raw.hex())
        return row


def exercise(api):
    with Database(api) as db:
        check(api.db_filename(db.db, b"main") in (None, b""), "in memory")
        db.execute(b"PRAGMA temp_store=MEMORY")
        check(db.scalar(b"PRAGMA temp_store") == 2, "temp store")
        db.execute(b"CREATE TABLE items(id INTEGER PRIMARY KEY, label TEXT NOT NULL UNIQUE, payload BLOB)")
        db.state("created", 0, False)
        fixtures = [("hello", b"A\0\xff\x80"), ("中文", b""), ("unbound", UNBOUND), ("", None)]
        db.execute(b"BEGIN")
        with db.statement(INSERT) as stmt:
            for label, payload in fixtures:
                db.bind(stmt, label, payload)
                check(api.step(stmt) == DONE, "parameterized insert")
                check(api.reset(stmt) == OK and api.clear_bindings(stmt) == OK, "reuse")
        db.state("before_commit", 4, True)
        db.execute(b"COMMIT")
        db.state("committed", 4, False)
        db.execute(b"BEGIN")
        db.insert("rolled", b"temporary")
        db.state("before_rollback", 5, True)
        db.execute(b"ROLLBACK")
        db.state("rolled_back", 4, False)

        db.execute(b"BEGIN")
        db.insert("pending", b"temporary")
        with db.statement(INSERT, final=CONSTRAINT) as stmt:
            db.bind(stmt, "hello", b"duplicate")
            error = db.error(api.step(stmt))
            check(error == dict(rc=CONSTRAINT, primary=CONSTRAINT, extended=UNIQUE), "unique")
            auto = api.get_autocommit(db.db)
            check(auto == 0, "still in transaction")
        error.update(stage="step", autocommit=bool(auto), finalize=db.last_finalize,
                     pending_after_finalize=db.pending())
        check(error["pending_after_finalize"] == 0, "failed statement disposed")
        db.state("unique_failed", 5, True)
        db.execute(b"ROLLBACK")
        error["after_rollback"] = api.errcode(db.db)
        db.state("failure_rolled_back", 4, False)

        db.execute(b"BEGIN")
        db.insert("again", b"\0")
        db.execute(b"COMMIT")
        db.state("reused", 5, False)
        rows, attempts = [], []
        with db.statement(COUNT) as idle:
            with db.statement(SELECT) as stmt:
                check(api.step(stmt) == ROW, "first row")
                rows.append(db.copied_row(stmt))
                busy = api.stmt_busy(stmt)
                check(busy and not api.stmt_busy(idle), "busy vs prepared")
                attempts.append(dict(statements=db.pending(), busy=int(bool(busy)), **db.close(BUSY)))
                while (rc := api.step(stmt)) == ROW:
                    rows.append(db.copied_row(stmt))
                check(rc == DONE, "rows done")
            attempts.append(dict(statements=db.pending(), busy=api.stmt_busy(idle), **db.close(BUSY)))
            check(api.step(idle) == ROW and api.column_int64(idle, 0) == 5, "close retained db")
            check(api.step(idle) == DONE, "count done")
        check(db.pending() == 0 and db.prepared == db.finalized, "all finalized")
        attempts.append(dict(statements=0, busy=0, **db.close(OK)))

    # Only owned copies are used past the next step, finalize and close.
    for i, (row, (label, data)) in enumerate(zip(rows, fixtures + [("again", b"\0")], strict=True), 1):
        expected = (dict(kind="null", length=0, value=None) if data is None or data is UNBOUND
                    else dict(kind="blob", length=len(data), value=data.hex()))
        check(row["id"] == i and row["payload"] == expected and
              row["label"] == dict(kind="text", length=len(label.encode("utf8")), value=label), "copy")
    check([r["statements"] for r in attempts] == [2, 1, 0], "close sequence")
    return dict(transactions=db.history, unique=error, rows=rows, close=attempts,
                prepared=db.prepared, finalized=db.finalized, memory_only=True,
                payload_binding=["blob", "empty_blob", "unbound", "null", "blob"])


def worker():
    lib, info = load()
    first = exercise(lib)
    check(first == exercise(lib), "repeat")
    print(json.dumps(dict(system=info, runs=2, equal=True, observed=first),
                     indent=2, sort_keys=True, ensure_ascii=True))


if __name__ == "__main__":
    if sys.argv[1:] == ["--memory-worker"]:
        worker()
    elif len(sys.argv) == 1:
        # A process bound, not a SQL cancellation or rollback guarantee.
        data = subprocess.check_output([sys.executable, "-I", "-B", "-W", "error",
                                       str(Path(__file__).resolve()), "--memory-worker"],
                                      timeout=15)
        sys.stdout.buffer.write(data)
    else:
        sys.exit("no paths, SQL or database arguments accepted")
