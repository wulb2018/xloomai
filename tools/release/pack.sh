#!/usr/bin/env bash
set -euo pipefail
intellij() {
    local ide="${X_IDE:-}" java
    if [ -z "$ide" ]; then
        for ide in "/c/Program Files/JetBrains/"*" 2024.1"* "/d/Program Files/JetBrains/"*" 2024.1"*; do
            [ -d "$ide/jbr" ] && break
            ide=
        done
    fi
    if [ -z "$ide" ]; then
        echo "JetBrains IDE 2024.1 not found; the package will not include the IntelliJ plugin. If it is installed elsewhere, set X_IDE." >&2
        return
    fi
    java="$ide/jbr/bin/java.exe"
    "$java" -Dfile.encoding=UTF-8 editors/intellij/Build.java "$(cygpath -m "$ide")" "$(cygpath -m "$PWD/target/dist/intellij")" >/dev/null
    cp target/dist/intellij/xlang-intellij.zip "$stage/"
}

build_windows() {
    local name="x-$version-windows-x64" target=x86_64-pc-windows-msvc home root rust s=$'\x1f'
    home=$(cygpath -w "$USERPROFILE")
    root=$(cygpath -w "$PWD")
    rust=$(rustc --print sysroot | tr -d '\r')
    # C 运行库编进程序里，新装的 Windows 上没有它；程序里不留这台电脑上的目录名。
    export CARGO_NET_OFFLINE=true
    export \
        CARGO_PROFILE_RELEASE_STRIP=symbols \
        CARGO_ENCODED_RUSTFLAGS="-Ctarget-feature=+crt-static${s}-Clink-arg=/PDBALTPATH:%_PDB%${s}--remap-path-prefix=$root=x${s}--remap-path-prefix=$home\\.cargo\\registry\\src=crates${s}--remap-path-prefix=$rust=rust"
    CARGO_TARGET_DIR=target/dist cargo build --release --locked --offline --target "$target" -p x -p xhost -p xtest
    mkdir -p "$stage/$name"
    for p in x xhost xtest; do cp "target/dist/$target/release/$p.exe" "$stage/$name/"; done
    build_desktop
}

build_desktop() {
    python -X utf8 tools/ide_text.py make
    local target=x86_64-pc-windows-msvc desktop=ide/target/desktop
    local name=x-$version-windows-x64 dest=ide/dist/X-Desktop
    # Keep host proc macros dynamic. pack.cmd expects flat release paths,
    # so stage the four static products there and compare after its rebuild.
    export CARGO_BUILD_TARGET="$target"
    local args=(build --locked --offline --release --target-dir "$desktop")
    cargo "${args[@]}" -p x_mic --bin x-dictate
    cargo "${args[@]}" --manifest-path ide/desktop/Cargo.toml -p xstudio -p x_document -p x_capture
    mkdir -p "$desktop/release"
    local exe
    for exe in x-dictate x-capture x-document xstudio; do
        cp "$desktop/$target/release/$exe.exe" "$desktop/release/"
    done
    cmd.exe //d //c ide\\desktop\\pack.cmd "$(cygpath -w "$stage/$name")" "ide\\dist\\X-Desktop"
    for exe in x-dictate x-capture x-document xstudio; do
        cmp "$desktop/$target/release/$exe.exe" "$dest/$exe.exe"
    done
    mv "$dest" "$stage/x-ide-$version-windows-x64"
}

wslpath_of() {
    local p
    p=$(cygpath -m "$(realpath "$1")")
    echo "/mnt/$(echo "${p%%:*}" | tr 'A-Z' 'a-z')${p#*:}"
}

main() {
    local linux_bin=
    if [[ -n ${X_LINUX_BIN:-} ]]; then
        linux_bin=$(realpath -e "$X_LINUX_BIN")
    fi
    cd "$(dirname "$0")/../.."
    local ref=HEAD label=
    if [[ $# == 2 && $1 == --commit ]]; then ref=$2
    elif [[ $# == 2 && $1 == all && $2 =~ ^[A-Za-z0-9][A-Za-z0-9_-]{0,63}$ ]]; then label=$2
    elif [[ $# != 0 ]]; then echo 'pack.sh [--commit <revision>]' >&2; exit 2; fi
    commit=$(git rev-parse --verify --end-of-options "$ref^{commit}")
    git cat-file -e "$commit:LICENSE" 2>/dev/null || { echo 'LICENSE is missing; cannot build the package' >&2; exit 1; }
    command -v cargo >/dev/null || PATH="$PATH:$(cygpath "$USERPROFILE")/.cargo/bin"
    unset CARGO_BUILD_TARGET CARGO_TARGET_DIR RUSTFLAGS CARGO_ENCODED_RUSTFLAGS
    mkdir -p tools/release/out target/dist
    if [[ -n $label && -e tools/release/out/$label ]]; then echo "this batch already exists" >&2; exit 1; fi
    repo=$PWD
    stage=$(mktemp -d "$repo/target/dist/batch.XXXXXXXX")
    trap 'cd "$repo"; rm -rf -- "${stage:?}"' EXIT
    out=$stage/out
    mkdir "$out" "$stage/src"
    git -c core.autocrlf=false archive "$commit" > "$stage/source.tar"
    tar -xf "$stage/source.tar" -C "$stage/src"
    cd "$stage/src"
    [[ -s LICENSE && ! -L LICENSE ]] || { echo 'LICENSE must be a non-empty file' >&2; exit 1; }
    version=$(python -c 'import tomllib; print(tomllib.load(open("Cargo.toml","rb"))["workspace"]["package"]["version"])')
    [[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+[-.a-zA-Z0-9]*$ ]]
    local win=x-$version-windows-x64 lin=x-$version-linux-x64 ide=x-ide-$version-windows-x64 name
    rustc -V > "$stage/windows.rustc"
    if [[ -n $linux_bin ]]; then
        python -X utf8 tools/release/linux_package.py check "$linux_bin" "$commit"
    fi
    intellij
    build_windows
    for name in "$win" "$lin"; do
        mkdir -p "$stage/$name/editors" "$stage/$name/docs" "$stage/$name/skills"
        cp LICENSE "$stage/$name/"
        cp -r docs/manual docs/errors "$stage/$name/docs/"
        cp -r skills/x-lang "$stage/$name/skills/"
        cp -r spec "$stage/$name/"
        node editors/vscode/pack.js "$(cygpath -m "$stage/$name/editors/x-lang.vsix")"
        if [[ -f $stage/xlang-intellij.zip ]]; then cp "$stage/xlang-intellij.zip" "$stage/$name/editors/"; fi
    done
    cp LICENSE "$stage/$ide/"
    node tools/release/docs.js "$stage/$ide" "$version" "$commit" ide
    node tools/release/docs.js "$stage/$win" "$version" "$commit" windows
    node tools/release/docs.js "$stage/$lin" "$version" "$commit" linux
    bash tools/release/licenses.sh . "$stage/$win" x86_64-pc-windows-msvc
    bash tools/release/licenses.sh . "$stage/$ide" x86_64-pc-windows-msvc desktop
    for name in "$win" "$ide"; do
        (cd "$stage" && /c/Windows/System32/tar.exe -a -cf "out/$name.zip" "$name")
    done
    if [[ -z $linux_bin ]]; then
        MSYS_NO_PATHCONV=1 wsl.exe -d "${X_WSL:-Ubuntu}" -e bash -l "$(wslpath_of tools/release/linux.sh)" \
            "$(wslpath_of "$stage/source.tar")" "$commit" "$(wslpath_of "$stage")"
        linux_bin="$stage/linux-bin.tar"
    fi
    python -X utf8 tools/release/linux_package.py pack "$linux_bin" "$commit" "$stage/$lin" "$out/$lin.tar.gz"
    cd "$repo"
    python -X utf8 tools/release/batch.py create "$out" "$commit"
    local batch=${label:-${commit:0:12}-${stage##*.}}
    mv -nT "$out" "tools/release/out/$batch"
    [[ ! -e $out ]] || exit 1
    cat "tools/release/out/$batch/SHA256SUMS"
    echo "bash tools/release/verify.sh all $batch"
}

if [[ ${BASH_SOURCE[0]} == "$0" ]]; then main "$@"; fi
