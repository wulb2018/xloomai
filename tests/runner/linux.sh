#!/usr/bin/env bash
# 在 Linux（包括 WSL）上编译并运行测试。用法见 tests/README.md 第 7 节。
#
#   bash tests/runner/linux.sh                 跑全部：规范示例、XIR 示例、两位测试员的用例、织入计数器、Rust 测试
#   bash tests/runner/linux.sh cases <路径>     只对某个目录或文件运行 x cases
#   bash tests/runner/linux.sh check <路径>     只对某个目录或文件运行 x check
#   bash tests/runner/linux.sh parse <文件>     打印语法树
#   bash tests/runner/linux.sh xir <路径>       只对某个目录或文件运行 x xir
#
# 仓库在 Windows 磁盘上（路径以 /mnt/ 开头，WSL 的情况）时，先把源码复制到
# ~/.cache/xloom-<工作目录的名字> 再编译，不往 Windows 的仓库里写任何东西。
# 每个工作目录各用一份，几个会话可以同时跑。设置 X_LINUX_COPY 可以换一个复制目录；仓库本来就在 Linux 磁盘上时，直接就地编译。
#
# 宿主的 TLS 用系统的 OpenSSL，编译前要装 pkg-config 和 libssl-dev（Debian / Ubuntu 的包名）。
#
# 读写过的文件，Linux 会一直留在内存里：在 WSL 里跑一次全部会留下十几 GB，占着不还给 Windows。
# 所以在 WSL 里用 root 跑时，整个脚本放进单独的一组（cgroup），这一组超过 X_LINUX_MEM（默认 6G）时先放掉文件缓存，
# 跑完把剩下的也放掉。只管这一次运行自己用的，不影响同时在跑的别的会话。
set -uo pipefail

if [ -z "${X_LINUX_SCOPE:-}" ] && [ "$(id -u)" = 0 ] && [ -d /run/systemd/system ] && grep -qi microsoft /proc/version; then
    export X_LINUX_SCOPE=1
    exec systemd-run --scope --quiet --collect -p MemoryHigh="${X_LINUX_MEM:-6G}" bash "${BASH_SOURCE[0]}" "$@"
fi
if [ -n "${X_LINUX_SCOPE:-}" ]; then
    give_back() {
        local group
        group="/sys/fs/cgroup$(cut -d: -f3- /proc/self/cgroup)"
        # 放不掉的（程序自己正在用的）会让这一步报错，不影响测试的结果。
        cat "$group/memory.current" >"$group/memory.reclaim" 2>/dev/null || true
    }
    trap give_back EXIT
fi

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"

if ! command -v cargo >/dev/null 2>&1 && [ -f "$HOME/.cargo/env" ]; then
    # shellcheck disable=SC1091
    source "$HOME/.cargo/env"
fi
if ! command -v cargo >/dev/null 2>&1; then
    echo "找不到 cargo。请先在 Linux 里安装 Rust，见 tests/README.md 第 7 节。" >&2
    exit 2
fi
if ! pkg-config --exists openssl 2>/dev/null; then
    echo "缺少 OpenSSL 的开发文件。请先安装：sudo apt install pkg-config libssl-dev" >&2
    exit 2
fi

# 编译产物一律放在工作目录下的 target/：测试员的 Rust 测试按 <仓库>/target/debug 找 x，
# 所以这里不继承外面设置的 CARGO_TARGET_DIR。
unset CARGO_TARGET_DIR

WORK="$ROOT"
case "$ROOT" in
    /mnt/*)
        WORK="${X_LINUX_COPY:-$HOME/.cache/xloom-$(basename "$ROOT")}"
        # 每个副本分别累计调试符号和增量缓存。只缩减本次回归的产物，不改变优化、
        # 断言、溢出检查或用户直接调用 cargo 时的配置。保留显式覆盖。
        export CARGO_INCREMENTAL="${CARGO_INCREMENTAL:-0}"
        export CARGO_PROFILE_DEV_DEBUG="${CARGO_PROFILE_DEV_DEBUG:-0}"
        export CARGO_PROFILE_TEST_DEBUG="${CARGO_PROFILE_TEST_DEBUG:-0}"
        if [ -d "$WORK/target/debug" ]; then
            blocks=$(du -sk -- "$WORK/target/debug" 2>/dev/null | cut -f1)
            if [[ $blocks =~ ^[0-9]+$ ]] && (( blocks >= 48 * 1024 * 1024 )); then
                echo "注意：$WORK/target/debug 已占 $((blocks / 1024 / 1024)) GiB。请同时检查 Windows 上 Ubuntu 虚拟磁盘所在卷的剩余空间。" >&2
            fi
        fi
        mkdir -p "$WORK"
        # cargo 只看文件的时间，不看内容：时间比上次编译早，就当作没有改过。所以不能把 Windows 上的时间带过来，
        # 否则上一轮还在编译时改的源码，下一轮不会重新编译，测的是旧代码。
        # 按内容比较：变了的文件时间写成现在，没变的不动（下次编译更快），Windows 上删掉的这里也删掉，不会误跑。
        # 只排除已知工作区的产物，保留示例和用例里同名的 target 目录。
        # rsync 从传输根匹配，tar 的条目带 ./ 前缀。两条路径共用一份清单。
        omit=(target .git ide/target ide/desktop/target ide/dist tools/bench/target tools/fuzz/target)
        rsync_excludes=()
        tar_excludes=()
        for path in "${omit[@]}"; do
            rsync_excludes+=("--exclude=/$path")
            tar_excludes+=("--exclude=./$path")
        done
        by_content="$WORK/target/.copied-by-content"
        if ! command -v rsync >/dev/null 2>&1 || [ ! -f "$by_content" ]; then
            # 没有 rsync，或者现有的副本是带着时间复制的，已经编译出来的可能是旧代码：清掉源码（保留 target/），全部重来。
            find "$WORK" -mindepth 1 -maxdepth 1 ! -name target -exec rm -rf {} +
        fi
        if command -v rsync >/dev/null 2>&1; then
            rsync -rlpc --delete "${rsync_excludes[@]}" "$ROOT/" "$WORK/" || exit 2
            mkdir -p "$WORK/target" && touch "$by_content"
        else
            rm -f "$by_content"
            tar -C "$ROOT" "${tar_excludes[@]}" -cf - . | tar -C "$WORK" -xmf - || exit 2
        fi
        # 运行时的测试要用 Rust 写的参考镜像。它们只能在 Windows 上生成（runtime/rebuild-r1.ps1），
        # 两个系统共用同一份，所以把已经生成的带过来。
        for profile in debug release; do
            images="target/r1-regression/target/$profile"
            rm -f "$WORK/$images"/*.xs
            if compgen -G "$ROOT/$images/*.xs" >/dev/null; then
                mkdir -p "$WORK/$images"
                cp "$ROOT/$images"/*.xs "$WORK/$images/"
            fi
        done
        echo "源码已复制到 $WORK"
        ;;
esac
cd "$WORK"

echo "== $(rustc --version)"

if ! cargo build -q --locked --workspace; then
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
    out="$(cargo test -q --locked --workspace --no-fail-fast 2>&1)"
    rc=$?
    printf '%s\n' "$out" | grep -E 'FAILED|panicked|^error' || true
    passed="$(printf '%s\n' "$out" | grep -oE '[0-9]+ passed' | awk '{s += $1} END {print s + 0}')"
    fails="$(printf '%s\n' "$out" | grep -oE '[0-9]+ failed' | awk '{s += $1} END {print s + 0}')"
    echo "共 $((passed + fails)) 个 Rust 测试：通过 $passed，失败 $fails"
    # 写着 #![cfg(... windows ...)] 的测试文件在这里编译成空的，不会失败，也什么都没测。
    skipped="$(grep -lE '^#!\[cfg\(.*target_os = "windows"' tests/tester_*/tests/*.rs 2>/dev/null | wc -l)"
    if [ "$skipped" -gt 0 ]; then
        echo "注意：有 $skipped 个测试文件只在 Windows 上编译，这次没有测到"
    fi
    return $rc
}

# 编译 X 写的计数器并真的织入、换线、拆出，核对最后一次调用的结果。
weave_counter() {
    local dir out rc
    dir="$(mktemp -d)"
    out="$("$X" build runtime/host/demo/counting.x --out "$dir" 2>&1 &&
        "$WORK/target/debug/xhost" "$dir/counting.Bumper.xs" "$dir/counting.Counter.xs" \
            --call 1.bump=7 --replace 2 "$dir/counting.DoubleCounter.xs" \
            --call 1.bump=3 --remove 1 --call 2.get 2>&1)"
    rc=$?
    rm -rf "$dir"
    if [ $rc -ne 0 ] || ! printf '%s\n' "$out" | grep -qx '2.get = 6'; then
        printf '%s\n' "$out"
        return 1
    fi
    echo "织入、换线、拆出正常"
}

# 命令行程序真的接在管道里跑：输出、退出码、读的一方提前走了。
pipe_program() {
    local out rc
    out="$(printf 'The cat sat.\nA dog ran.\n' | "$X" run examples/pick -- -n dog 2>&1)"
    rc=$?
    if [ $rc -ne 0 ] || [ "$out" != "2:A dog ran." ]; then
        printf '%s\n退出码 %s，应该是 0\n' "$out" "$rc"
        return 1
    fi
    printf 'a\n' | "$X" run examples/pick -- zzz >/dev/null 2>&1
    rc=$?
    if [ $rc -ne 1 ]; then
        echo "没有挑到时退出码是 $rc，应该是 1"
        return 1
    fi
    out="$(seq 100000 | "$X" run examples/pick -- 1 2>&1 | head -n 1)"
    if [ "$out" != "1" ]; then
        printf '%s\n' "$out"
        return 1
    fi
    echo "输出、退出码、提前关掉的管道都正常"
}

step "规范示例 x check spec/examples" last_line "$X" check spec/examples
step "XIR 示例 x xir spec/xir-examples" last_line "$X" xir spec/xir-examples
for t in tester_a tester_b; do
    if [ -d "tests/$t/cases" ]; then
        step "$t 的用例 x cases tests/$t/cases" last_line "$X" cases "tests/$t/cases"
    fi
done
step "织入计数器 xhost" weave_counter
step "命令行程序 x run examples/pick" pipe_program
step "Rust 测试 cargo test" rust_tests

echo
if [ "$failed" -eq 0 ]; then
    echo "Linux 上全部通过。"
else
    echo "Linux 上有 $failed 项未通过。"
    exit 1
fi
