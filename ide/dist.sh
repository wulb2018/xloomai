#!/usr/bin/env bash
# 打包：编译正式版，把要一起发的程序放进 ide/dist/X/。
# 用法：bash ide/dist.sh
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release --locked --offline --bin x --bin xhost --bin xtest
(cd ide && cargo build --release --locked --offline)
out=ide/dist/X
mkdir -p "$out"
for name in x xhost xtest; do cp "target/release/$name.exe" "$out/"; done
for name in xide xideset; do cp "ide/target/release/$name.exe" "$out/"; done
echo "放在 $out："
ls -l "$out"
