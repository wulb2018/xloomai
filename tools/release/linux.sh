#!/usr/bin/env bash
# 由 pack.sh 在 WSL 里运行：编译 Linux 版并打包。参数：准备好的目录、包的名字、放到哪里。
set -euo pipefail
# 编译会在 WSL 里留下几个 GB 的文件缓存，不还给 Windows。放进单独的一组，限制大小，做完放掉。做法和 tests/runner/linux.sh 一样。
if [ -z "${X_LINUX_SCOPE:-}" ] && [ "$(id -u)" = 0 ] && [ -d /run/systemd/system ] && grep -qi microsoft /proc/version; then
    export X_LINUX_SCOPE=1
    exec systemd-run --scope --quiet --collect -p MemoryHigh="${X_LINUX_MEM:-6G}" bash "${BASH_SOURCE[0]}" "$@"
fi
if [ -n "${X_LINUX_SCOPE:-}" ]; then
    give_back() {
        local group
        group="/sys/fs/cgroup$(cut -d: -f3- /proc/self/cgroup)"
        cat "$group/memory.current" >"$group/memory.reclaim" 2>/dev/null || true
    }
    trap give_back EXIT
fi
stage="$1" name="$2" out="$3" here="$(cd "$(dirname "$0")" && pwd)"
command -v cargo >/dev/null || source "$HOME/.cargo/env"

cache="$HOME/.cache/xloom-release"
mkdir -p "$cache"
work=$(mktemp -d "$cache/stage.XXXXXXXX")
cleanup() {
    rm -rf -- "${work:?}"
    if [ -n "${X_LINUX_SCOPE:-}" ]; then give_back; fi
}
trap cleanup EXIT
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}"
mkdir -p "$work/source" "$work/pack"
# -m：时间写成现在，不然 cargo 看到提交时间比上次编译早，会以为没有改过。
tar -xm -C "$work/source" -f "$stage/source.tar"
cd "$work/source"
rustc -V > "$stage/linux.rustc"
s=$'\x1f'
CARGO_TARGET_DIR="$work/target" \
    CARGO_PROFILE_RELEASE_STRIP=symbols \
    CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$work/source=x${s}--remap-path-prefix=$work/target=build${s}--remap-path-prefix=$HOME/.cargo/registry/src=crates${s}--remap-path-prefix=$(rustc --print sysroot)=rust" \
    cargo build --release --locked --offline --target x86_64-unknown-linux-gnu -p x -p xhost -p xtest

cp -r "$stage/$name" "$work/pack/"
bash "$here/licenses.sh" "$work/source" "$work/pack/$name" x86_64-unknown-linux-gnu
cd "$work/pack"
# Windows 的磁盘上所有文件都像是可以运行的，这里改回来。
find "$name" -type d -exec chmod 755 {} +
find "$name" -type f -exec chmod 644 {} +
for p in x xhost xtest; do install -m 755 "$work/target/x86_64-unknown-linux-gnu/release/$p" "$name/"; done

# README 里写的系统要求要和程序实际需要的一致。
# 标着 WEAK 的是有就用、没有也行的。
need=$(for p in x xhost xtest; do readelf -V "$name/$p"; done | grep 'Name: GLIBC_' | grep -v WEAK | grep -oE 'GLIBC_2\.[0-9]+' | sort -Vu | tail -1)
grep -q "glibc ${need#GLIBC_} " "$name/README.md" || { echo "the programs need $need, but the README says otherwise; update tools/release/docs.js" >&2; exit 1; }

tar --sort=name --owner=0 --group=0 --numeric-owner -czf "$out/$name.tar.gz" "$name"
