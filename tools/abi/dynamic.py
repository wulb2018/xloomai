"""168: build our local C reference and a Rust host in a fresh private directory."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
WIN = sys.platform == "win32"
PLATFORM = "windows" if WIN else "linux"
HOST = "x86_64-pc-windows-msvc" if WIN else "x86_64-unknown-linux-gnu"
KEYS = {
    "inner": "size align tag delta code",
    "record": "size align id inner scale flags",
    "returned": "id tag delta code scale flags",
    "visit": "status sum calls state",
    "empty": "status out",
    "invalid": "status out",
    "null_callback": "status out",
}


def require(value, stage):
    if not value:
        raise ValueError("ABI mismatch: " + stage)


def run(folder, *args, **settings):
    # Keep compiler and linker scratch files in this build directory too.
    temp = str(folder)
    env = dict(os.environ, TMP=temp, TEMP=temp, TMPDIR=temp, **settings)
    try:
        return subprocess.check_output(args, cwd=folder, env=env, timeout=60)
    except subprocess.CalledProcessError as error:
        sys.stderr.buffer.write(error.output)
        raise


def build(folder, compiler):
    source = HERE / "reference.c"
    main = HERE / "main.c"
    if WIN:
        flags = ["cl.exe", "/nologo", "/std:c11", "/TC", "/W4", "/WX", "/O2", "/MT"]
        run(folder, *flags, "/c", source, main)
        run(folder, "link.exe", "/nologo", "/WX", "main.obj", "reference.obj", "/OUT:baseline.exe")
        run(folder, "link.exe", "/nologo", "/DLL", "/WX", "reference.obj",
            "/OUT:abi168.dll", "/EXPORT:abi_transform", "/EXPORT:abi_visit")
        files = ("baseline.exe", "host.exe", "abi168.dll")
    else:
        flags = ["cc", "-std=c11", "-Wall", "-Wextra", "-Werror", "-pedantic", "-O2"]
        run(folder, *flags, "-fPIC", "-c", source)
        run(folder, *flags, main, "reference.o", "-o", "baseline")
        run(folder, "cc", "-shared", "-Wl,-z,defs", "reference.o", "-o", "libabi168.so")
        files = ("baseline", "host", "libabi168.so")
    baseline, host, library = [folder / name for name in files]
    prefix = []
    if not WIN and os.geteuid() == 0:
        folder.chmod(0o711)
        baseline.chmod(0o755)
        library.chmod(0o755)
        prefix = ["setpriv", "--reuid=65534", "--regid=65534", "--clear-groups", "--no-new-privs"]
    native = json.loads(run(folder, *prefix, baseline))
    require(native == json.loads((HERE / (PLATFORM + ".json")).read_bytes()), "126 snapshot")
    # Pass the freshly measured layout to the host before any by-value call.
    layout = [native["width_bits"]["long"]]
    for key in ("inner", "record"):
        fields = native["layout_bytes"]["abi_" + key]
        layout.extend(fields[field] for field in KEYS[key].split())
    rust = run(folder, compiler, "-vV").decode()
    fields = dict(line.split(": ", 1) for line in rust.splitlines() if ": " in line)
    require(fields["host"] == HOST, "native target")
    run(folder, compiler, "--edition=2021", "-Dwarnings", "-O", HERE / "dynamic.rs",
        "-o", host, ABI168_BUILD=str(folder), ABI168_LAYOUT=json.dumps(layout))
    if prefix:
        host.chmod(0o755)
    return native, [*prefix, host], library, fields["release"]


def unpack(data):
    result = {}
    for line in data.decode("ascii").splitlines():
        key, value = line.split(" ", 1)
        require(key not in result, key)
        value = json.loads(value)
        fields = KEYS.get(key if key not in ("second", "resumed") else "visit")
        result[key] = dict(zip(fields.split(), value, strict=True)) if fields else value
    return result


def simulate(seed, data, prior=0):
    total = 0
    for byte in data:
        seed = (31 * seed + byte) % (1 << 32)
        total = (total + seed) % (1 << 32)
    return dict(status=0, sum=total, calls=prior + len(data), state=seed)


def verify(raw, baseline):
    head, first, second = raw.split(b"opened ")
    info = unpack(head)
    width = baseline["width_bits"]["long"]
    require(info["long_bits"] == width, "C long")
    layout = {"abi_inner": info["inner"], "abi_record": info["record"]}
    require(layout == baseline["layout_bytes"], "layout")
    require(info["missing_file"] == (126 if WIN else 1), "missing file")
    for index, block in enumerate((first, second), 1):
        number, body = block.split(b"\n", 1)
        row = unpack(body)
        require(int(number) == row.pop("released") == index, "release")
        require(row["missing_symbol"] == (127 if WIN else 1), "missing symbol")
        results = {key: row[key] for key in baseline["results"]}
        require(results == baseline["results"], "C behavior")
        require(row["long_delta"] == -(1 << (width - 1)) + 9, "long round trip")
        require(row["order_a"] == [65, 0, 255, 128, 66, 3], "A bytes")
        require(row["order_b"] == [3, 255, 1, 0, 0, 0], "B bytes")
        require(row["second"] == simulate(0xffffffff, [3, 255, 1]), "B state")
        require(row["resumed"] == simulate(row["visit"]["state"], [3], 5), "A resumed")
        require(row["null_callback"] == {"status": -1, "out": 99} and
                row["null_output"] == -1 and row["boundary_calls"] == 0, "invalid cases")
        if index == 1:
            previous = row
        else:
            require(row == previous, "same library reopened")
    symbol = row.pop("missing_symbol")
    missing = (dict(domain="win32", file=info["missing_file"], symbol=symbol)
               if WIN else dict(domain="dlerror", file="present", symbol="present"))
    row["order_b"] = row["order_b"][:row["second"]["calls"]]
    return dict(long_bits=width, layout_bytes=layout, missing=missing, per_cycle=row,
                successful_opens=2, successful_releases=2, cycles_equal=True)


def main(compiler):
    base = HERE.parents[1] / "target" if WIN else Path("/var/tmp")
    if WIN:
        base.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="abi168-", dir=base) as directory:
        folder = Path(directory).resolve()
        native, host, library, version = build(folder, compiler)
        digest = hashlib.sha256(library.read_bytes()).digest()
        reports = [verify(run(folder, *host), native) for _ in range(2)]
        require(digest == hashlib.sha256(library.read_bytes()).digest(), "unchanged library")
        require(reports[0] == reports[1], "second host")
    report = dict(target=HOST, rustc=version, reference_126=PLATFORM + ".json",
                  c_snapshot_equal=True, host_runs=2, runs_equal=True, per_host=reports[0])
    print(json.dumps(report, sort_keys=True, indent=2))


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("dynamic.py PATH_TO_LOCAL_RUSTC")
    main(str(Path(sys.argv[1]).resolve(strict=True)))
