#!/usr/bin/env bash
# 在 Linux（包括 WSL）上编译并运行测试。用法见 tests/README.md 第 7 节。
#
#   bash tests/runner/linux.sh                 跑全部：规范示例、XIR 示例、两位测试员的用例、Rust 测试
#   bash tests/runner/linux.sh cases <路径>     只对某个目录或文件运行 x cases
#   bash tests/runner/linux.sh check <路径>     只对某个目录或文件运行 x check
#   bash tests/runner/linux.sh parse <文件>     打印语法树
#   bash tests/runner/linux.sh xir <路径>       只对某个目录或文件运行 x xir
#
# 仓库在 Windows 磁盘上（路径以 /mnt/ 开头，WSL 的情况）时，先把源码复制到
# ~/.cache/xloom-linux 再编译，不往 Windows 的仓库里写任何东西。
# 设置 X_LINUX_COPY 可以换一个复制目录；仓库本来就在 Linux 磁盘上时，直接就地编译。
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"

if ! command -v cargo >/dev/null 2>&1 && [ -f "$HOME/.cargo/env" ]; then
    # shellcheck disable=SC1091
    source "$HOME/.cargo/env"
fi
if ! command -v cargo >/dev/null 2>&1; then
    echo "找不到 cargo。请先在 Linux 里安装 Rust，见 tests/README.md 第 7 节。" >&2
    exit 2
fi

# 编译产物一律放在工作目录下的 target/：测试员的 Rust 测试按 <仓库>/target/debug 找 x，
# 所以这里不继承外面设置的 CARGO_TARGET_DIR。
unset CARGO_TARGET_DIR

WORK="$ROOT"
case "$ROOT" in
    /mnt/*)
        WORK="${X_LINUX_COPY:-$HOME/.cache/xloom-linux}"
        mkdir -p "$WORK"
        # 清掉上一次复制的源码（保留 target/，下次编译更快），再复制一份新的。
        # 不能只覆盖：Windows 上删掉的用例会留在这里，被误跑。
        find "$WORK" -mindepth 1 -maxdepth 1 ! -name target -exec rm -rf {} +
        tar -C "$ROOT" --exclude=./target --exclude=./.git -cf - . | tar -C "$WORK" -xf -
        echo "源码已复制到 $WORK"
        ;;
esac
cd "$WORK"

echo "== $(rustc --version)"

# runtime/ 目前只支持 Windows，所以不编译整个工作区，只编译编译器（前端、语义、XIR）、命令行和测试员的 crate。
CRATES=(-p x_syntax -p x_fmt -p x_sema -p x_xir -p x_lower -p x -p tester_a -p tester_b)
if ! cargo build -q "${CRATES[@]}"; then
    echo "编译失败" >&2
    exit 2
fi
X="$WORK/target/debug/x"

if [ $# -gt 0 ]; then
    "$X" "$@"
    exit $?
fi

failed=0
step() {
    local title="$1"
    shift
    echo
    echo "== $title"
    if ! "$@"; then
        failed=$((failed + 1))
        echo "!! 未通过：$title"
    fi
}
last_line() {
    local out rc
    out="$("$@" 2>&1)"
    rc=$?
    printf '%s\n' "$out" | grep -E '^FAIL' || true
    printf '%s\n' "$out" | tail -n 1
    return $rc
}

rust_tests() {
    local out rc passed fails
    out="$(cargo test -q --no-fail-fast "${CRATES[@]}" 2>&1)"
    rc=$?
    printf '%s\n' "$out" | grep -E 'FAILED|panicked|^error' || true
    passed="$(printf '%s\n' "$out" | grep -oE '[0-9]+ passed' | awk '{s += $1} END {print s + 0}')"
    fails="$(printf '%s\n' "$out" | grep -oE '[0-9]+ failed' | awk '{s += $1} END {print s + 0}')"
    echo "共 $((passed + fails)) 个 Rust 测试：通过 $passed，失败 $fails"
    return $rc
}

step "规范示例 x check spec/examples" last_line "$X" check spec/examples
step "XIR 示例 x xir spec/xir-examples" last_line "$X" xir spec/xir-examples
for t in tester_a tester_b; do
    if [ -d "tests/$t/cases" ]; then
        step "$t 的用例 x cases tests/$t/cases" last_line "$X" cases "tests/$t/cases"
    fi
done
step "Rust 测试 cargo test" rust_tests

echo
if [ "$failed" -eq 0 ]; then
    echo "Linux 上全部通过。"
else
    echo "Linux 上有 $failed 项未通过。"
    exit 1
fi
