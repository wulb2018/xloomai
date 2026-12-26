"""L32. Time the window path of the locked GPU example in a private build copy."""
import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
GPU = ROOT / "runtime/core/native/gpu"
TARGET = ROOT / "target"
WARMUP, COUNT = 20, 300


def replace_once(path, old, new):
    text = path.read_text(encoding="utf8")
    if text.count(old) != 1:
        raise ValueError(f"review timing point in {path}: {old}")
    path.write_text(text.replace(old, new), encoding="utf8")


def build(work):
    shutil.copytree(GPU / "src", work / "src")
    for name in ("Cargo.toml", "Cargo.lock"):
        shutil.copyfile(GPU / name, work / name)
        replace_once(work / name, 'name = "x_gpu"', 'name = "x_gpu_clock"')
    for old, component in (("../..", "core"), ("../../../agent", "agent")):
        relative = os.path.relpath(ROOT / "runtime" / component, work)
        replace_once(work / "Cargo.toml", f'path = "{old}"', f'path = "{Path(relative).as_posix()}"')
    bins = work / "src/bin"
    (bins / "orbit.rs").rename(bins / "window_clock.rs")
    replace_once(bins / "runner/mod.rs", "use x_gpu::", "use x_gpu_clock::")
    surface = work / "src/surface.rs"
    acquire = "let image = surface.get_current_texture().map_err(error)?;"
    replace_once(surface, acquire, """static BASE: std::sync::OnceLock<std::time::Instant> =
                    std::sync::OnceLock::new();
                let base = BASE.get_or_init(std::time::Instant::now);
                let start = base.elapsed().as_nanos();
                """ + acquire + """
                let acquired = base.elapsed().as_nanos();""")
    replace_once(surface, "image.present();", """let submitted = base.elapsed().as_nanos();
                image.present();
                let end = base.elapsed().as_nanos();
                eprintln!("window_ns {} {} {} {} {}", f.number, start, acquired, submitted, end);""")
    subprocess.run(["cargo", "build", "--locked", "--offline", "--bin", "window_clock",
                    "--manifest-path", work / "Cargo.toml", "--target-dir", TARGET / "gpu32"],
                   cwd=ROOT, check=True)
    return TARGET / "gpu32/debug" / ("window_clock.exe" if os.name == "nt" else "window_clock")


def summary(values):
    ordered = sorted(values)
    return {f"p{p}": ordered[(p * len(values) - 1) // 100] for p in (50, 95, 99, 100)}


def run(exe, software):
    steps = WARMUP + COUNT
    cmd = [exe, TARGET / "r32out/orbit.Orbit.xs", str(steps)]
    if software:
        cmd.append("--allow-software")
    proc = subprocess.run(cmd, cwd=ROOT, capture_output=True, encoding="utf8", timeout=155)
    if proc.returncode:
        raise RuntimeError(proc.stderr[-1500:])
    rows, diagnostics = [], []
    for line in proc.stderr.splitlines():
        if line.startswith("window_ns "):
            number, *times = map(int, line.split()[1:])
            if (number != len(rows) + 1 or len(times) != 4 or times != sorted(times)
                    or (rows and times[0] < rows[-1][-1])):
                raise ValueError("nonsequential frames or timestamps")
            rows.append((number, *times))
        else:
            diagnostics.append(line)
    if (len(rows) != steps or json.loads(proc.stdout).get("ok") != f"已呈现 {steps} 帧"
            or not re.search(rf"^submissions={steps} ", proc.stderr, re.M)):
        raise ValueError("incomplete window run", len(rows), diagnostics, proc.stdout)
    metrics = {}
    for key, begin, end in (("acquire", 1, 2), ("submit", 2, 3), ("swap", 3, 4), ("present", 1, 4)):
        metrics[key + "_ns"] = summary([row[end] - row[begin] for row in rows[WARMUP:]])
    intervals = [rows[i][-1] - rows[i-1][-1] for i in range(WARMUP, steps)]
    return dict(diagnostics=diagnostics, warmup=WARMUP, samples=COUNT, **metrics,
                interval_ns=summary(intervals), columns=["number", "start", "acquired", "submitted", "end"],
                frames_ns=rows)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--allow-software", action="store_true")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="L32-clock-", dir=TARGET) as folder:
        print(json.dumps(run(build(Path(folder)), args.allow_software)))
