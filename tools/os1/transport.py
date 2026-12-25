"""Measure local TCP backpressure and the current x_mcp client offline."""
import json
import os
from pathlib import Path
import select
import shutil
import socket
import subprocess
import tempfile
import time


def backpressure():
    with socket.socket() as listener, socket.socket() as client:
        listener.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 8192)
        client.setsockopt(socket.SOL_SOCKET, socket.SO_SNDBUF, 8192)
        listener.bind(("127.0.0.1", 0))
        listener.listen()
        listener.settimeout(3)
        client.settimeout(3)
        client.connect(listener.getsockname())
        peer, addr = listener.accept()
        with peer:
            if addr != client.getsockname():
                raise RuntimeError("unexpected peer")
            client.setblocking(False)
            sent = stalls = 0
            data = bytes(16384)
            deadline = time.monotonic() + 2
            while sent < 16 * 1024 * 1024 and time.monotonic() < deadline:
                try:
                    sent += client.send(data)
                except BlockingIOError as error:
                    stalls += 1
                    if not select.select([], [client], [], .1)[1]:
                        return dict(accepted=sent, stalls=stalls, errno=error.errno, wait_ms=100)
            raise RuntimeError("no sustained backpressure")


root = Path.cwd()
with tempfile.TemporaryDirectory(prefix="transport-") as folder:
    project = Path(folder)
    shutil.copyfile(Path(__file__).with_suffix(".rs"), project / "main.rs")
    shutil.copyfile(root / "Cargo.lock", project / "Cargo.lock")
    dependency = json.dumps((root / "runtime/mcp").resolve(strict=True).as_posix())
    (project / "Cargo.toml").write_text(f"""
[workspace]
[package]
name = "measure"
version = "0.0.0"
edition = "2021"
[[bin]]
name = "measure"
path = "main.rs"
[dependencies]
serde_json = "1"
x_mcp = {{ path = {dependency} }}
""", encoding="utf8")
    target = root / "target/L02"
    subprocess.run(["cargo", "build", "-q", "-j2", "--offline", "--target-dir", target],
                   cwd=project, check=True, timeout=300)
    exe = target / "debug" / ("measure.exe" if os.name == "nt" else "measure")
    runs = [dict(tcp=backpressure(), mcp=json.loads(subprocess.check_output([exe], timeout=20)))
            for _ in range(2)]
    print(json.dumps(runs, indent=2, ensure_ascii=False))
