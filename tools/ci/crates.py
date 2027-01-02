"""逐个编译工作区里的 crate，再跑编译器自己的测试和两位测试员的源码用例。

用法：python3 tools/ci/crates.py
给 .github/workflows/test.yml 用，在本机也能跑。运行时还不支持 macOS，所以编不过的运行时 crate
只列出来；编译器的 crate 编不过、测试或用例失败时退出码是 1。结果写进 GitHub 的运行页面。
"""
import json, os, pathlib, re, subprocess, sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
EXE = ".exe" if os.name == "nt" else ""
# x 的这些测试要启动 xhost 或 xtest。宿主编不过时跳过。
NEEDS_HOST = [
    "new_project_works_at_once", "one_call_prints_its_result", "lines_are_done_in_order",
    "missing_permissions_are_listed", "code_in_manuals_is_valid", "standard_library_tests_pass",
    "example_programs_pass",
]


def run(*args):
    done = subprocess.run(args, cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    text = done.stdout.decode("utf-8", "replace")
    print(f"$ {' '.join(args)}\n{text}", flush=True)
    return done.returncode, text


def reason(text):
    """第一条报错，和真正编不过的那个 crate。"""
    at = re.search(r"^error(?:\[\w+\])?: (.+)", text, re.M)
    who = re.search(r"could not (?:compile|document) `([^`]+)`", text)
    more = re.search(r"due to (\d+) previous errors", text)
    first = (at[1] if at else text.strip().splitlines()[-1])[:200]
    return (who[1] if who else ""), first + (f" ({more[1]} errors)" if more else "")


def note(kind, title, text):
    if os.environ.get("GITHUB_ACTIONS"):
        text = text.replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A")
        print(f"::{kind} title={title}::{text}", flush=True)


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    meta = json.loads(subprocess.run(
        ["cargo", "metadata", "--no-deps", "--locked", "--format-version", "1"],
        cwd=ROOT, stdout=subprocess.PIPE, check=True).stdout)
    packs = {}
    for p in meta["packages"]:
        place = pathlib.Path(p["manifest_path"]).parent.relative_to(ROOT).as_posix()
        # 测试员的 crate 只有测试，没有可以单独编译的东西。
        if not place.startswith("tests/"):
            packs[p["name"]] = place
    must = {n for n, place in packs.items() if place.startswith("compiler/")} | {"x_abi", "x_native", "x_seal"}

    bad, built, rows = [], set(), ["| crate | folder | builds | first error |", "|---|---|---|---|"]
    for name, place in sorted(packs.items(), key=lambda p: (p[0] not in must, p[1])):
        code, text = run("cargo", "build", "--locked", "-p", name)
        who, why = ("", "") if code == 0 else reason(text)
        if code == 0:
            built.add(name)
        elif name in must:
            bad.append(f"{name} does not build: {why}")
        cause = f"in `{who}`: {why}" if who and who != name else why
        rows.append(f"| {name} | {place} | {'yes' if code == 0 else '**no**'} | {cause.replace('|', chr(92) + '|')} |")
    table = "\n".join(rows)
    note("notice", f"crates: {len(built)} of {len(packs)} build", table)

    lines, skipped = [], []
    for name in sorted(must & built):
        args = ["cargo", "test", "--locked", "--no-fail-fast", "-p", name]
        if name == "x" and not {"xhost", "xtest"} <= built:
            skipped = NEEDS_HOST
            args += ["--", *(a for test in skipped for a in ("--skip", test))]
        code, text = run(*args)
        ok = sum(map(int, re.findall(r"^test result: .*?(\d+) passed", text, re.M)))
        failed = sorted(set(re.findall(r"^test (.+?) \.\.\. FAILED", text, re.M)))
        lines.append(f"{name}: {ok} passed, {len(failed)} failed")
        if code:
            why = re.findall(r"panicked at [^\n]*\n[^\n]*", text)
            detail = "\n".join([*failed, *why]) if failed else reason(text)[1]
            bad.append(f"{name} tests:\n{detail[:3000]}")
    for who in ("tester_a", "tester_b") if "x" in built else ():
        code, text = run(str(ROOT / "target" / "debug" / f"x{EXE}"), "cases", f"tests/{who}/cases")
        lines.append(f"{who} cases: {text.strip().splitlines()[-1]}")
        if code:
            fails = [l for l in text.splitlines() if l.startswith("FAIL")]
            bad.append(f"{who} cases:\n" + "\n".join(fails)[:3000])
    if skipped:
        lines.append("skipped, xhost or xtest does not build: " + ", ".join(skipped))
    note("notice", "compiler tests", "\n".join(lines))
    for b in bad:
        note("error", "failed", b)
    report = f"{table}\n\n" + "\n".join(f"- {l}" for l in lines) + "".join(f"\n\n```\n{b}\n```" for b in bad) + "\n"
    if out := os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(out, "a", encoding="utf-8") as f:
            f.write(report)
    print(report)
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
