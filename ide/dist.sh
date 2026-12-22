#!/usr/bin/env bash
# 打包：编译正式版，把要一起发的程序放进 ide/dist/X/。
# 用法：bash ide/dist.sh
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release --locked --offline --bin x --bin xhost --bin xtest
(cd ide && cargo build --release --locked --offline)
out=ide/dist/X
mkdir -p "$out"
rm -f "$out"/*.old 2>/dev/null || true
# 正在运行的程序盖不掉，但是可以改名：开着的窗口照常用，下次打开就是新的。
put() {
    local to="$out/$(basename "$1")"
    cmp -s "$1" "$to" && return
    cp "$1" "$to" 2>/dev/null || { mv "$to" "$to.$RANDOM.old" && cp "$1" "$to"; }
}
for name in x xhost xtest; do put "target/release/$name.exe"; done
for name in xide xideset; do put "ide/target/release/$name.exe"; done
echo "放在 $out："
ls -l "$out"
