"""Exercise IPv4 and IPv6 with a private TLS fixture, never install a root."""
from concurrent.futures import ThreadPoolExecutor
import json
import socket
import ssl
import subprocess
from host import HERE, ROOT, build, measure


def test_peer(context, server):
    client, _ = server.accept()
    with client:
        client.settimeout(7)
        try:
            with context.wrap_socket(client, server_side=True) as stream:
                if stream.recv(1):
                    raise ValueError("wrong-name peer received application data")
                rejection = "closed before application data"
        except ssl.SSLError as exc:
            rejection = exc.reason
        except ConnectionResetError:
            rejection = "reset before application data"
    client, _ = server.accept()
    with client:
        client.settimeout(7)
        with context.wrap_socket(client, server_side=True) as stream:
            if stream.recv(1) != b"!":
                raise ValueError("matching name did not deliver the marker")
    return rejection


def observe(d):
    exe = build(d, "network", HERE / "loop")
    tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    sample = ROOT / "runtime/mcp/tests/tls"
    (d / "cert.pem").write_bytes((sample / "cert.pem").read_bytes())
    tls.load_cert_chain(sample / "cert.pem", sample / "key.pem")
    reports = []
    for family, ip in [(socket.AF_INET, "127.0.0.1"), (socket.AF_INET6, "::1")]:
        with socket.socket(family) as server, ThreadPoolExecutor(max_workers=1) as pool:
            server.bind((ip, 0))
            server.settimeout(12)
            server.listen(1)
            task = pool.submit(test_peer, tls, server)
            result = subprocess.check_output([exe, ip, str(server.getsockname()[1])],
                                             cwd=d, stdin=subprocess.DEVNULL, timeout=22)
            reports.append(dict(**json.loads(result), peer=task.result()))
    return reports


if __name__ == "__main__":
    measure("network", observe)
