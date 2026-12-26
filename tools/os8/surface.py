"""Measure Orbit's upload path against a deterministic, non-rendering surface."""
import json
from pathlib import Path
import subprocess
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "os4"))
from host import ROOT, EXT, build, measure


def observe(d):
    source = ROOT / "spec/examples/orbit.x"
    exe = build(d, "surface", source, host_dir=HERE)
    text = source.read_text(encoding="utf8")
    assert text.count("shader: graphics.Shader.color") == 1
    for folder, body in (("bad", text.replace("shader: graphics.Shader.color",
                                             "shader: graphics.Shader.installed(17)")),
                         ("next", text.replace("strand Orbit @1", "strand Orbit @2"))):
        out = d / folder
        out.mkdir()
        (out / "orbit.x").write_text(body, encoding="utf8")
        subprocess.run([ROOT / "target/debug" / ("x" + EXT), "build", "orbit.x",
                        "--offline", "--out", "."], cwd=out, check=True, timeout=30)
    return json.loads(subprocess.check_output([exe], cwd=d, timeout=50,
                                              stdin=subprocess.DEVNULL))


if __name__ == "__main__":
    measure("surface", observe)
