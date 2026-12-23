#!/usr/bin/env bash
# 打包：编译正式版，把要一起发的程序放进 ide/dist/X/。
# 用法：bash ide/dist.sh
set -euo pipefail
cd "$(dirname "$0")/.."

# C 运行库编进程序里，新装的 Windows 上没有它；程序里不留这台电脑上的目录名。和 tools/release/pack.sh 的做法一样。
target=x86_64-pc-windows-msvc
s=$'\x1f'
home=$(cygpath -w "$USERPROFILE")
root=$(cygpath -w "$PWD")
rust=$(rustc --print sysroot | tr -d '\r')
export CARGO_PROFILE_RELEASE_STRIP=symbols
export CARGO_ENCODED_RUSTFLAGS="-Ctarget-feature=+crt-static${s}-Clink-arg=/PDBALTPATH:%_PDB%${s}--remap-path-prefix=$root=x${s}--remap-path-prefix=$home\\.cargo\\registry\\src=crates${s}--remap-path-prefix=$rust=rust"
CARGO_TARGET_DIR=target/dist cargo build --release --locked --offline --target "$target" -p x -p xhost -p xtest
(cd ide && CARGO_TARGET_DIR=target/dist cargo build --release --locked --offline --target "$target")

out=ide/dist/X
mkdir -p "$out"
rm -f "$out"/*.old 2>/dev/null || true
# 正在运行的程序盖不掉，但是可以改名：开着的窗口照常用，下次打开就是新的。
put() {
    local to="$out/$(basename "$1")"
    cmp -s "$1" "$to" && return
    cp "$1" "$to" 2>/dev/null || { mv "$to" "$to.$RANDOM.old" && cp "$1" "$to"; }
}
for name in x xhost xtest; do put "target/dist/$target/release/$name.exe"; done
for name in xide xideset; do put "ide/target/dist/$target/release/$name.exe"; done
echo "放在 $out："
ls -l "$out"
