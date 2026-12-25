"""X11 Memory@1 provider. Trusted local inputs only. No SQL comes from X."""
import ctypes as c
from pathlib import Path
import secrets
import struct
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[4] / "tools/abi/sqlite"))
import probe as p

QUERIES = (
    b"CREATE TABLE items(id INTEGER PRIMARY KEY, label TEXT NOT NULL UNIQUE, payload BLOB)",
    b"BEGIN", b"COMMIT", b"ROLLBACK", p.INSERT, p.SELECT, p.COUNT,
)
OK = b"\x00"


def word(value):
    return struct.pack("<I", value)


def number(value):
    return struct.pack("<q", value)


def frame(data):
    return word(len(data)) + data


def variant(tag, data=b""):
    return word(tag) + frame(data)


def some(data):
    return b"\x01" + data


def error(stage, details=None):
    return b"\x01" + frame(frame(stage.encode()) + (details or bytes(4)))


class Memory:
    def __init__(self, api):
        self.api = api
        self.db = None
        # A new grant starts a fresh namespace, even in a new worker.
        self.owner = secrets.randbits(62)
        self.serial = 0
        self.children = {}
        self.inserts = 0

    def failure(self, stage, rc):
        db = self.db.db
        return error(stage, some(word(rc)) + some(word(self.api.errcode(db)))
                     + some(word(self.api.extended_errcode(db)))
                     + some(bytes([self.api.get_autocommit(db)])))

    def opened(self):
        if self.db or self.owner >= (1 << 63) - 1:
            return error("open")
        self.owner += 1
        self.inserts = 0
        self.db = p.Database(self.api)
        db = self.db
        rc = self.api.open_v2(b":memory:", c.byref(db.db), 2 | 4 | 0x80 | 0x40000, None)
        if rc:
            failure = self.failure("open", rc) if db.db.value else error("open", some(word(rc)) + bytes(3))
            if db.db.value:
                self.api.close(db.db)
            self.db = None
            return failure
        p.check(not self.api.db_filename(db.db, b"main"), "memory")
        db.execute(b"PRAGMA temp_store=MEMORY")
        p.check(db.scalar(b"PRAGMA temp_store") == 2, "temp store")
        return OK + number(self.owner)

    def prepare(self, tag):
        if tag >= len(QUERIES) or len(self.children) >= 64 or self.serial >= (1 << 63) - 1:
            return error("prepare")
        sql = QUERIES[tag]
        stmt = p.P()
        rc = self.api.prepare_v2(self.db.db, sql, len(sql), c.byref(stmt), None)
        if rc:
            failure = self.failure("prepare", rc)
            if stmt.value:
                self.api.finalize(stmt)
            return failure
        self.serial += 1
        self.db.prepared += 1
        self.children[self.serial] = stmt, tag
        return OK + frame(number(self.owner) + number(self.serial))

    def finalize(self, serial):
        stmt, _ = self.children.pop(serial)
        rc = self.api.finalize(stmt)
        self.db.finalized += 1
        return self.failure("finalize", rc) if rc else OK

    def close(self):
        db = self.db
        rc = self.api.close(db.db)
        if rc:
            return self.failure("close", rc)
        self.db = None
        print("closed", self.owner, "prepared", db.prepared, "finalized", db.finalized,
              "live", len(self.children), file=sys.stderr)
        return OK

    def cleanup(self):
        if self.db:
            for serial in list(self.children):
                self.finalize(serial)
            if not self.api.get_autocommit(self.db.db):
                self.db.execute(b"ROLLBACK")
            p.check(self.close() == OK, "cleanup")

    def bind(self, stmt, data):
        index, tag, size = struct.unpack_from("<qII", data)
        if index not in (1, 2) or size != len(data) - 16:
            return error("bind")
        if tag == 3:
            rc = self.api.bind_null(stmt, index)
        elif (index, tag) in ((1, 1), (2, 2)):
            raw = data[20:]
            if len(raw) > 65536 or data[16:20] != word(len(raw)):
                return error("bind")
            buf = c.create_string_buffer(raw)
            fn = self.api.bind_text if tag == 1 else self.api.bind_blob
            rc = fn(stmt, index, buf, len(raw), p.TRANSIENT)
        else:
            return error("bind")
        return self.failure("bind", rc) if rc else OK

    def column(self, stmt, i):
        api = self.api
        kind = api.column_type(stmt, i)
        if kind == p.NULL:
            return variant(3)
        if kind == p.INTEGER:
            return variant(0, number(api.column_int64(stmt, i)))
        p.check(kind in (p.TEXT, p.BLOB), "column")
        ptr = (api.column_text if kind == p.TEXT else api.column_blob)(stmt, i)
        n = api.column_bytes(stmt, i)
        p.check(0 <= n <= 65536 and (ptr or (n == 0 and kind == p.BLOB)), "column bytes")
        return variant(1 if kind == p.TEXT else 2, frame(c.string_at(ptr, n) if n else b""))

    def step(self, stmt, tag):
        if tag == 4 and self.inserts >= 1024:
            return error("limit")
        rc = self.api.step(stmt)
        if rc == p.DONE:
            self.inserts += int(tag == 4)
            return OK + variant(1)
        if rc != p.ROW:
            return self.failure("step", rc)
        count = self.api.column_count(stmt)
        row = b"".join(self.column(stmt, i) for i in range(count))
        return OK + variant(0, word(count) + row)

    def call(self, op, data):
        if op == 0:
            return self.opened()
        if op in (1, 7, 8, 9):
            if not self.db or data[:8] != number(self.owner):
                return b"" if op == 9 else error("owner")
            if op == 1:
                return self.prepare(struct.unpack_from("<I", data, 8)[0])
            if op == 7:
                return OK + bytes([self.api.get_autocommit(self.db.db)])
            if op == 8:
                return self.close()
            self.cleanup()
            return b""
        size, owner, serial = struct.unpack_from("<Iqq", data)
        if size != 16 or owner != self.owner or serial not in self.children:
            return error("statement")
        stmt, tag = self.children[serial]
        if op == 2:
            return self.bind(stmt, data[20:])
        if op == 3:
            return self.step(stmt, tag)
        if op == 6:
            return self.finalize(serial)
        stage, fn = {4: ("reset", self.api.reset), 5: ("clear", self.api.clear_bindings)}[op]
        rc = fn(stmt)
        return self.failure(stage, rc) if rc else OK


def main():
    api, info = p.load()
    p.check(info["version_number"] >= 3008000 and len(info["required"]) == 25, "version")
    print(info["file"], info["version"], len(info["required"]), file=sys.stderr)
    service = Memory(api)
    try:
        src, dst = sys.stdin.buffer, sys.stdout.buffer
        while header := src.read(8):
            op, size = struct.unpack("<II", header)
            p.check(size <= 1 << 20, "input")
            data = src.read(size)
            p.check(len(data) == size, "truncated")
            dst.write(frame(service.call(op, data)))
            dst.flush()
    finally:
        service.cleanup()


if __name__ == "__main__":
    main()
