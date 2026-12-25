"""Local crash-boundary companion for ide/recovery/journal.x. No real IDE data."""
from contextlib import ExitStack, closing
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile

PHASES = ("intent", "content", "dispatched", "effect", "receipt",
          "committed", "delivery", "sent", "acknowledged")
STOP = 73


def connect(stack, path, schema):
    db = stack.enter_context(closing(sqlite3.connect(path, isolation_level=None)))
    db.execute("PRAGMA synchronous=FULL")
    db.execute("PRAGMA journal_mode=DELETE")
    db.execute(schema)
    return db


class Recovery:
    def __init__(self, stack, folder, interrupt=None):
        self.interrupt = interrupt
        self.log = connect(stack, folder / "controller.db",
                           "CREATE TABLE IF NOT EXISTS journal "
                           "(op TEXT PRIMARY KEY, body TEXT, phase TEXT, result TEXT)")
        # Effect intentionally has no uniqueness constraint. Replay would be observable.
        self.provider = connect(stack, folder / "provider.db",
                                "CREATE TABLE IF NOT EXISTS effects (op TEXT, body TEXT, receipt TEXT)")
        self.receiver = connect(stack, folder / "receiver.db",
                                "CREATE TABLE IF NOT EXISTS inbox "
                                "(op TEXT PRIMARY KEY, body TEXT, receipt TEXT)")

    def barrier(self, point):
        if self.interrupt == point:
            os._exit(STOP)  # Only the disposable worker. No cleanup or SQLite close.

    def save(self, db, phase, sql, values):
        db.execute("BEGIN IMMEDIATE")
        changed = db.execute(sql, values).rowcount
        if changed != 1:
            db.rollback()
            return False
        self.barrier("during-" + phase)
        db.commit()
        self.barrier("after-" + phase)
        return True

    def records(self, op):
        log = self.log.execute("SELECT body,phase,result FROM journal WHERE op=?", (op,)).fetchone()
        writes = self.provider.execute("SELECT body,receipt FROM effects WHERE op=?", (op,)).fetchall()
        received = self.receiver.execute("SELECT body,receipt FROM inbox WHERE op=?", (op,)).fetchone()
        return log, writes, received

    def resume(self, op, body):
        if not op.strip():
            return "confirm"
        while True:
            log, writes, inbox = self.records(op)
            if not log:
                if writes or inbox:
                    return "confirm"
                self.save(self.log, "intent",
                          "INSERT OR IGNORE INTO journal VALUES (?,?,'intent',NULL)", (op, body))
                continue
            saved, phase, result = log
            if saved != body:
                return "confirm"
            if phase in ("intent", "content"):
                if writes or inbox or result is not None:
                    return "confirm"
                next_phase = "content" if phase == "intent" else "dispatched"
                won = self.save(self.log, next_phase,
                                "UPDATE journal SET phase=? WHERE op=? AND body=? AND phase=?",
                                (next_phase, op, body, phase))
                # Only the process that just persisted dispatched may perform.
                if won and next_phase == "dispatched":
                    self.save(self.provider, "effect",
                              "INSERT INTO effects VALUES (?,?,NULL)", (op, body))
                    self.save(self.provider, "receipt",
                              "UPDATE effects SET receipt=? WHERE op=? AND body=? AND receipt IS NULL",
                              ("receipt-" + op, op, body))
                continue
            if len(writes) != 1 or writes[0][0] != body or writes[0][1] is None:
                return "confirm"
            receipt = writes[0][1]
            if phase == "dispatched":
                if result is not None or inbox:
                    return "confirm"
                next_phase = "committed"
            elif result != receipt or (inbox and inbox != (body, receipt)):
                return "confirm"
            elif phase == "committed":
                if not inbox:
                    self.save(self.receiver, "delivery",
                              "INSERT OR IGNORE INTO inbox VALUES (?,?,?)", (op, body, receipt))
                    continue
                next_phase = "sent"
            elif not inbox:
                return "confirm"
            elif phase == "sent":
                next_phase = "acknowledged"
            elif phase == "acknowledged":
                return "finished"
            else:
                return "confirm"
            self.save(self.log, next_phase,
                      "UPDATE journal SET phase=?,result=? WHERE op=? AND body=? AND phase=?",
                      (next_phase, receipt, op, body, phase))


def worker(folder):
    with ExitStack() as stack:
        store = Recovery(stack, folder, os.environ.get("X_DEMO_STOP"))
        print(store.resume("local-1", "note"))


def run(folder, stop=None):
    env = os.environ.copy()
    env["X_DEMO_STOP"] = stop or ""
    proc = subprocess.run([sys.executable, "-B", str(Path(__file__).resolve()), "--worker"],
                          cwd=folder, env=env, timeout=15, capture_output=True, text=True)
    if proc.returncode != (STOP if stop else 0):
        raise RuntimeError(f"worker at {stop} exited {proc.returncode}: {proc.stderr}")
    return proc.stdout.strip()


def demo():
    with tempfile.TemporaryDirectory(prefix="x-journal-") as tmp:
        for phase in PHASES:
            for when in ("during-", "after-"):
                point = when + phase
                folder = Path(tmp) / point
                folder.mkdir()
                (folder / ".x-journal-demo").touch()
                run(folder, point)
                first, second = run(folder), run(folder)
                with ExitStack() as stack:
                    store = Recovery(stack, folder)
                    log, writes, received = store.records("local-1")
                    conflict = store.resume("local-1", "different")
                    unchanged = (log, writes, received) == store.records("local-1")
                    print(json.dumps(dict(point=point, first=first, second=second,
                                          phase=log[1], writes=len(writes), received=bool(received),
                                          conflict=conflict, unchanged=unchanged)))


if __name__ == "__main__":
    if sys.argv[1:] == ["--worker"]:
        folder = Path.cwd()
        if not (folder / ".x-journal-demo").is_file():
            raise SystemExit("expected a private demo directory")
        worker(folder)
    else:
        demo()
