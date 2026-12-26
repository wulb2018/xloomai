"""Stage or run the private TLS peer. No DNS, SSH or external binding."""
import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import shutil
import socket
import ssl
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor

HERE = Path(__file__).resolve().parent
CLIENT = "client.exe" if os.name == "nt" else "client"
IMAGE = "network.Probe.xs"
TOOLS = "network.Probe.tools.json"


def prepare(dest):
    from host import ROOT, build
    dest.mkdir(mode=0o700)
    with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="peer-") as temp:
        work = Path(temp)
        exe = build(work, "network", HERE / "loop")
        for source, name in [(exe, CLIENT), (work / IMAGE, IMAGE),
                             (work / TOOLS, TOOLS),
                             (Path(__file__), "pair.py"), (ROOT / "tools/os0/probe.py", "probe.py")]:
            shutil.copyfile(source, dest / name)
        (dest / CLIENT).chmod(0o700)
    hashes = {f.name: hashlib.sha256(f.read_bytes()).hexdigest() for f in sorted(dest.iterdir())}
    (dest / "manifest.json").write_text(json.dumps(hashes, indent=2), encoding="ascii")
    print(json.dumps({k: (dest / k).stat().st_size for k in hashes}))


def context():
    # The key is local to this server process, never included in the bundle.
    from datetime import datetime, timedelta, timezone
    from cryptography import x509
    from cryptography.hazmat.primitives import hashes, serialization
    from cryptography.hazmat.primitives.asymmetric import rsa
    key = rsa.generate_private_key(public_exponent=65537, key_size=2048)
    now = datetime.now(timezone.utc)
    name = x509.Name([x509.NameAttribute(x509.NameOID.COMMON_NAME, "mcp.test")])
    cert = (x509.CertificateBuilder().subject_name(name).issuer_name(name)
            .public_key(key.public_key()).serial_number(x509.random_serial_number())
            .not_valid_before(now - timedelta(minutes=5)).not_valid_after(now + timedelta(hours=1))
            .add_extension(x509.SubjectAlternativeName([x509.DNSName("mcp.test")]), False)
            .add_extension(x509.BasicConstraints(ca=True, path_length=0), True)
            .sign(key, hashes.SHA256()))
    pem = cert.public_bytes(serialization.Encoding.PEM)
    ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    with tempfile.TemporaryDirectory() as temp:
        path = Path(temp)
        (path / "public.pem").write_bytes(pem)
        (path / "private.pem").write_bytes(key.private_bytes(
            serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8,
            serialization.NoEncryption()))
        ctx.load_cert_chain(path / "public.pem", path / "private.pem")
    return ctx, base64.b64encode(pem).decode("ascii")


def serve(listener, ctx):
    for wrong in (True, False):
        conn, _ = listener.accept()
        with conn:
            conn.settimeout(10)
            try:
                with ctx.wrap_socket(conn, server_side=True) as tls:
                    data = tls.recv(1)
            except (ssl.SSLError, ConnectionResetError):
                if not wrong:
                    raise
                continue
            if data != (b"" if wrong else b"!"):
                raise ValueError("unexpected application data")
    print("wrong name delivered no byte, correct name delivered marker", flush=True)


def client(port, encoded):
    cert = base64.b64decode(encoded, validate=True)
    if cert.count(b"BEGIN CERTIFICATE") != 1:
        raise ValueError("expected one public certificate")
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp)
        (path / "cert.pem").write_bytes(cert)
        shutil.copyfile(HERE / IMAGE, path / IMAGE)
        shutil.copyfile(HERE / TOOLS, path / TOOLS)
        data = subprocess.check_output([HERE / CLIENT, "127.0.0.1", str(port)], cwd=path,
                                       timeout=25, stdin=subprocess.DEVNULL)
        reply = json.loads(data)
        if reply["certificate"]["err"]["operation"] != "net.tcp.open" or reply["exchange"] != {"ok": True}:
            raise RuntimeError("unexpected client result")
        print("TLS client passed, UDP local only")


def main():
    parser = argparse.ArgumentParser()
    action = parser.add_mutually_exclusive_group(required=True)
    action.add_argument("--prepare", type=Path)
    action.add_argument("--serve", type=int)
    action.add_argument("--client", type=int)
    action.add_argument("--local", action="store_true")
    args = parser.parse_args()
    if args.prepare:
        prepare(args.prepare)
        return
    manifest = json.loads((HERE / "manifest.json").read_text(encoding="ascii"))
    for name in (CLIENT, IMAGE, TOOLS, "pair.py", "probe.py"):
        if hashlib.sha256((HERE / name).read_bytes()).hexdigest() != manifest[name]:
            raise ValueError("bundle mismatch: " + name)
    if args.client is not None:
        if not 1 <= args.client <= 65535:
            parser.error("invalid local port")
        client(args.client, sys.stdin.readline(8192).strip())
        return
    ctx, encoded = context()
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", args.serve or 0))
        listener.settimeout(12 if args.local else 90)
        listener.listen(2)
        port = listener.getsockname()[1]
        if args.local:
            with ThreadPoolExecutor(max_workers=1) as pool:
                task = pool.submit(serve, listener, ctx)
                client(port, encoded)
                task.result()
        else:
            print(port, encoded, flush=True)
            serve(listener, ctx)


if __name__ == "__main__":
    main()
