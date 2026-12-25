#!/usr/bin/env bash
# 在 Windows 的 Git Bash 里打出两个安装包，放在 tools/release/out/。用法和要求见 README.md。
#
#   bash tools/release/pack.sh             两个都打
#   bash tools/release/pack.sh windows     只打 Windows 的
#   bash tools/release/pack.sh linux       只打 Linux 的（在 WSL 里编译）
set -euo pipefail
cd "$(dirname "$0")/../.."

what="${1:-all}"
case "$what" in all | windows | linux) ;; *) sed -n '2,6s/^# \{0,1\}//p' "$0" >&2; exit 2 ;; esac
command -v cargo >/dev/null || PATH="$PATH:$(cygpath "$USERPROFILE")/.cargo/bin"
version=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml | tr -d '\r')
[ -n "$version" ] || { echo "Cargo.toml 里没有找到版本号" >&2; exit 1; }
commit=$(git rev-parse --short HEAD)
if [ -n "$(git status --porcelain)" ]; then
    echo "注意：有没提交的改动。文档和 Linux 版用提交过的内容（$commit），Windows 版用现在的源码。" >&2
fi
out=tools/release/out
mkdir -p "$out" target/dist
if [ -n "${2:-}" ]; then
    [[ $2 =~ ^[A-Za-z0-9][A-Za-z0-9_-]{0,63}$ ]] || exit 2
    out="$out/$2"
    mkdir "$out"  # Never overwrite an earlier batch.
fi
stage=$(mktemp -d target/dist/stage.XXXXXXXX)
trap 'rm -rf -- "${stage:?}"' EXIT

# 两个包都有的：文档、给大模型看的手册、编辑器插件。文字文件一律用提交里的 LF。
common() {
    local to="$1"
    mkdir -p "$to/editors"
    git -c core.autocrlf=false archive HEAD docs/manual skills/x-lang spec | tar -x -C "$to"
    node editors/vscode/pack.js "$to/editors/x-lang.vsix" >/dev/null
    if [ -f "$stage/xlang-intellij.zip" ]; then
        cp "$stage/xlang-intellij.zip" "$to/editors/"
    fi
    node tools/release/docs.js "$to" "$version" "$commit" "$2"
}

# IntelliJ 插件要用一个 2024.1 的 IDE 里的库来编译。X_IDE 写它的安装目录；不写就到常见的位置找。
intellij() {
    local ide="${X_IDE:-}" java
    if [ -z "$ide" ]; then
        for ide in "/c/Program Files/JetBrains/"*" 2024.1"* "/d/Program Files/JetBrains/"*" 2024.1"*; do
            [ -d "$ide/jbr" ] && break
            ide=
        done
    fi
    if [ -z "$ide" ]; then
        echo "没有找到 2024.1 的 JetBrains IDE，包里不放 IntelliJ 插件。装在别处时用 X_IDE 指定。" >&2
        return
    fi
    java="$ide/jbr/bin/java.exe"
    "$java" -Dfile.encoding=UTF-8 editors/intellij/Build.java "$(cygpath -m "$ide")" "$(cygpath -m "$PWD/target/dist/intellij")" >/dev/null
    cp target/dist/intellij/xlang-intellij.zip "$stage/"
}

windows() {
    local name="x-$version-windows-x64" target=x86_64-pc-windows-msvc home root rust s=$'\x1f'
    home=$(cygpath -w "$USERPROFILE")
    root=$(cygpath -w "$PWD")
    rust=$(rustc --print sysroot | tr -d '\r')
    # C 运行库编进程序里，新装的 Windows 上没有它；程序里不留这台电脑上的目录名。
    CARGO_TARGET_DIR=target/dist \
        CARGO_PROFILE_RELEASE_STRIP=symbols \
        CARGO_ENCODED_RUSTFLAGS="-Ctarget-feature=+crt-static${s}-Clink-arg=/PDBALTPATH:%_PDB%${s}--remap-path-prefix=$root=x${s}--remap-path-prefix=$home\\.cargo\\registry\\src=crates${s}--remap-path-prefix=$rust=rust" \
        cargo build --release --locked --offline --target "$target" -p x -p xhost -p xtest
    mkdir -p "$stage/$name"
    for p in x xhost xtest; do cp "target/dist/$target/release/$p.exe" "$stage/$name/"; done
    common "$stage/$name" windows
    bash tools/release/licenses.sh . "$stage/$name" "$target"
    rm -f "$out/$name.zip"
    # Windows 自带的 tar 能写 zip。
    (cd "$stage" && /c/Windows/System32/tar.exe -a -c -f "../../../$out/$name.zip" "$name")
}

linux() {
    local name="x-$version-linux-x64"
    mkdir -p "$stage/$name"
    common "$stage/$name" linux
    git -c core.autocrlf=false archive HEAD > "$stage/source.tar"
    MSYS_NO_PATHCONV=1 wsl.exe -d "${X_WSL:-Ubuntu}" -e bash -l "$(wslpath_of tools/release/linux.sh)" \
        "$(wslpath_of "$stage")" "$name" "$(wslpath_of "$out")"
}

# Windows 上的路径在 WSL 里叫什么。
wslpath_of() {
    local p
    p=$(cygpath -m "$(realpath "$1")")
    echo "/mnt/$(echo "${p%%:*}" | tr 'A-Z' 'a-z')${p#*:}"
}

intellij
[ "$what" = linux ] || windows
[ "$what" = windows ] || linux
(cd "$out" && shopt -s nullglob && packages=(*.zip *.tar.gz) &&
    [ "${#packages[@]}" -gt 0 ] && sha256sum -- "${packages[@]}" > SHA256SUMS) || exit 1
ls -l "$out"
cat "$out/SHA256SUMS"
