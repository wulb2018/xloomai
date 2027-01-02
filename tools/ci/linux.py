"""Linux 工作区检查。仓库根目录运行 python3 tools/ci/linux.py。

所有测试都执行。只在 linux-known.txt 里记录有输出证据的环境限制，
每行用制表符分隔测试程序、测试名和原因。已通过的项目需要移除。
"""
import os
from pathlib import Path
import re
import sys
from tempfile import TemporaryDirectory

from crates import run, note


def known_tests():
    known = {}
    path = Path(__file__).with_name("linux-known.txt")
    for line in path.read_text(encoding="utf-8").splitlines():
        if line and not line.startswith("#"):
            program, test, reason = line.split("\t")
            if not all([program, test, reason.strip()]) or (program, test) in known:
                raise ValueError(f"invalid entry in {path.name}: {line}")
            known[program, test] = reason
    return known


def results(text):
    """按测试程序分段。同名测试可能属于不同的程序，不能混在一起。"""
    passed, failed = [], {}
    unhealthy, lost = 0, {}
    sections = re.split(r"(?m)^\s*(?:Running (?:.*? )?\((?:[^\n]*/)?target/debug/deps/"
                        r"(.+?)-[0-9a-f]+\)|Doc-tests (\S+))\s*$", text)
    for i in range(1, len(sections), 3):
        name, doc, body = sections[i:i+3]
        program = name or f"doc:{doc}"
        outcomes = re.findall(r"^test (.+?) \.\.\. (ok|FAILED)\s*$", body, re.M)
        summaries = re.findall(r"^test result: \S+ (\d+) passed; (\d+) failed;", body, re.M)
        # --ignored 子进程的通过行和汇总会彼此粘连，可能只剩父进程最后的汇总。
        # 汇总行也可能接上 test … ok。只认完整的通过行，排除父进程忽略的辅助项，保留全部失败。
        ignored = set(re.findall(r"^test (.+?) \.\.\. ignored(?:, .*)?\s*$", body, re.M))
        outcomes = [(t, status) for t, status in outcomes
                    if status != "ok" or (t not in ignored and " ... " not in t
                                          and not t.startswith("result: "))]
        ok = [(program, test) for test, outcome in outcomes if outcome == "ok"]
        for test, outcome in outcomes:
            if outcome == "FAILED":
                detail = body.partition(f"---- {test} stdout ----")[2]
                failed[program, test] = detail.split("\n---- ")[0].split("\nfailures:")[0].strip()
        if not summaries:
            failed[program, "(crashed)"] = body[-1800:].strip()
            unhealthy += 1
            passed.extend(ok)
            continue
        # 按段计数，同名测试不能去重。漏掉 ok 只提示，失败必须逐项认出。
        good, bad = map(int, summaries[-1])
        passed.extend(ok[:good])
        if good > len(ok):
            lost[program] = lost.get(program, 0) + good - len(ok)
        mismatch = bad != len(outcomes) - len(ok) or good < len(ok)
        if mismatch:
            failed[program, "(unparsed results)"] = (
                f"expected {good} passed, {bad} failed; recognized {len(ok)} passed, "
                f"{len(outcomes) - len(ok)} failed\n{str(outcomes)[:600]}\n{body[-1200:].strip()}")
        if bad or mismatch:
            unhealthy += 1
    return passed, failed, unhealthy, lost


def report(kind, title, message):
    print(title, message, sep="\n")
    note(kind, title, message[:3000])
    if path := os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(path, "a", encoding="utf-8") as out:
            out.write(f"### {title}\n\n~~~text\n{message}\n~~~\n\n")


def compare(code, text, known):
    passed, failed, unhealthy, lost = results(text)
    new = failed.keys() - known.keys()
    expected = failed.keys() & known.keys()
    fixed = (known.keys() & passed) - failed.keys()
    report("notice", "Linux tests",
           f"{len(passed) + sum(lost.values())} passed, {len(failed)} failed, {len(known)} listed, "
           f"{len(expected)} known failures, {len(new)} unexpected")
    if lost:
        report("notice", "Lines not recognized", "\n".join(f"{p}: {n}" for p, n in lost.items()))
    # 同一原因只展示一次正文，断言位置跟随各自的测试名，不参与归并。
    labels, evidence = {}, {}
    for key in sorted(new):
        label = " ".join(key)
        detail = failed[key]
        if detail:
            header, _, body = detail.partition("\n")
            location = re.fullmatch(r"thread .+ panicked at (.+:\d+):\d+:\r?", header)
            if location:
                label += f" ({location[1]})"
                detail = body
            evidence.setdefault(detail, []).append(label)
        labels[key] = label
    for keys, kind, title in [(new, "error", "Unexpected failures"),
                              (expected, "notice", "Known failures"),
                              (fixed, "warning", "Passed: remove from linux-known.txt")]:
        if keys:
            lines = [labels.get((p, t), f"{p} {t} {known.get((p, t), '')}".rstrip())
                     for p, t in sorted(keys)]
            report(kind, title, "\n".join(lines))
    for detail, names in evidence.items():
        report("error", "Test output", "\n".join(names) + "\n" + detail)
    # Running 标题也可能粘在上一行后面。用 cargo 末尾的目标数兜底。
    targets = re.search(r"^error: (\d+) targets? failed:\s*$", text, re.M)
    count = int(targets[1]) if targets else 0
    if count != unhealthy:
        detail = text[targets.end():].strip() if targets else ""
        report("error", "cargo test",
               f"cargo reports {count} failed targets, the output shows {unhealthy}\n{detail}")
        return False
    # 编译、文档测试或 cargo 本身的错误不能被已知失败抵消。
    errors = re.findall(r"^error(?:\[\w+\])?: (?!test failed, to rerun pass|"
                        r"\d+ targets? failed:)(.+)", text, re.M)
    if (not passed and not lost and not failed) or (code and (not count or errors)):
        report("error", "cargo test", "\n".join(errors)[:3000] or text[-3000:])
        return False
    return not new


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    known = known_tests()
    x = "target/debug/x"
    code, text = run("cargo", "build", "--locked", "--workspace")
    if code:
        report("error", "Workspace build", text[-3000:])
        return 1

    ok = True
    for command, path in [("check", "spec/examples"), ("xir", "spec/xir-examples"),
                          ("cases", "tests/tester_a/cases"), ("cases", "tests/tester_b/cases")]:
        code, text = run(x, command, path)
        if code:
            report("error", f"x {command} {path}", text[-3000:])
            ok = False
    with TemporaryDirectory() as tmp:
        code, text = run(x, "build", "runtime/host/demo/counting.x", "--out", tmp)
        if not code:
            code, text = run("target/debug/xhost", f"{tmp}/counting.Bumper.xs",
                             f"{tmp}/counting.Counter.xs", "--call", "1.bump=7",
                             "--replace", "2", f"{tmp}/counting.DoubleCounter.xs",
                             "--call", "1.bump=3", "--remove", "1", "--call", "2.get")
        if code or "2.get = 6" not in text.splitlines():
            report("error", "Counter", text[-3000:])
            ok = False
    code, text = run("cargo", "test", "--locked", "--workspace", "--no-fail-fast")
    ok = compare(code, text, known) and ok
    # 单文件验收单独报告，不用环境名单豁免，也不因别的测试失败而跳过。
    for title, args in [
        ("A3 x_seal and xhost", ["cargo", "test", "--locked", "-p", "x_seal", "-p", "xhost"]),
        ("A3 CLI", ["cargo", "test", "--locked", "-p", "x", "--test", "run"]),
        ("Linux executable", ["bash", "tools/ci/linux-exe.sh", "target/debug"]),
    ]:
        code, text = run(*args)
        if code:
            report("error", title, text[-3000:])
            ok = False
        else:
            lines = [s for s in text.splitlines() if s.startswith(("test result:", "ok A"))]
            report("notice", title, "\n".join(lines))
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
