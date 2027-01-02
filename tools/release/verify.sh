#!/usr/bin/env bash
# 验证安装包：解到一个新的目录，环境里只有它和系统自带的程序，照手册第 1 篇从头做一遍。
#
#   bash tools/release/verify.sh all <batch>
#   bash tools/release/verify.sh package <archive.tar.gz>  （仅 Linux）
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
# 取出手册里写明文件名的代码块（```x hello/hello.x），写成文件。
files() {
    awk '
        /^```/ && !open { open = 1; n = split($0, w, " "); to = n == 2 ? w[2] : ""; if (to != "") printf "" > to; next }
        /^```/ { open = 0; if (to != "") close(to); to = ""; next }
        open && to != "" { print >> to }
    ' "$1"
}

# “第一个程序”“测试和运行”两节里的命令（$2 是 powershell）和应该看到的输出（text）。
blocks() {
    awk -v kind="$2" '
        /^## / { on = /第一个程序|测试和运行/ }
        !on { next }
        /^```/ && !open { open = 1; take = $0 == "```" kind; next }
        /^```/ { open = 0; next }
        open && take { print }
    ' "$1"
}

# 每一行都要出现在输出里。“> ” 开头的是要打的字，不是输出。
expect() {
    local line bad=0
    while IFS= read -r line; do
        case "$line" in "> "*) continue ;; esac
        grep -qF -- "$line" output.txt || { echo "missing from the output: $line" >&2; bad=1; }
    done
    if [ "$bad" = 1 ]; then cat output.txt >&2; return 1; fi
}

# `x run hello` 等着人打字：手册里 “> ” 后面的字从标准输入给它。
typed() { blocks "$1" text | sed -n 's/^> //p'; }

# `x new` 建出的文件要和手册里印的一样。
same_files() {
    mkdir ../手册
    (cd ../手册 && mkdir hello && files "$1")
    # 编译会另外写出 x.lock 和 .x 目录，手册里不印；`///` 的说明不要求一样。
    diff -r --strip-trailing-cr -x x.lock -x .x -I '^ *///' ../手册/hello hello || { echo "the files from x new differ from manual chapter 1" >&2; return 1; }
}

# 第三方依赖的许可声明要在，原文文件不能是空的。
notices() {
    grep -q '^| serde_json | ' "$1/licenses/README.md" && grep -q 'Permission is hereby granted' "$1/licenses/texts.txt" ||
        { echo "the package has no license notices for third-party code" >&2; return 1; }
}

# 程序里不该有这台电脑上的目录名。
no_paths() {
    local p
    for p in "$@"; do
        if grep -aoE '[A-Za-z]:\\+Users\\+[A-Za-z0-9_.-]+|/root/\.cargo|/home/[a-z]+/|AI_Projects' "$p" | sort | uniq -c | grep .; then
            echo "$p contains folder names from this computer" >&2
            return 1
        fi
    done
}

windows() {
    local zip bin base work doc
    zip=$(ls "$out"/x-[0-9]*-windows-x64.zip)
    # 名字里有空格和汉字，更容易看出问题。
    base=$(mktemp -d)
    work="$base/新 目录"
    mkdir -p "$work/项目"
    (cd "$work" && /c/Windows/System32/tar.exe -xf "$(cygpath -w "$zip")")
    bin=$(echo "$work"/x-*)
    if grep -laiE 'vcruntime140|api-ms-win-crt|msvcp140' "$bin"/*.exe; then
        echo "these programs need the C runtime, which a new Windows install does not have" >&2
        return 1
    fi
    no_paths "$bin"/*.exe "$bin"/licenses/*
    notices "$bin"
    cd "$work/项目"
    doc="$bin/docs/manual/01-start.md"
    typed "$doc" > ../typed.txt
    # PowerShell 5.1 要有 BOM 才认得 UTF-8。
    { printf '\xef\xbb\xbf$ErrorActionPreference = "Stop"\n'
      echo 'x --version'; echo 'xhost --version'
      blocks "$doc" powershell; echo 'x fmt --check hello'; echo 'x check hello'; } > "../go.ps1"
    env -i SYSTEMROOT="$SYSTEMROOT" SYSTEMDRIVE="$SYSTEMDRIVE" PATHEXT=".COM;.EXE;.BAT;.CMD" TEMP="$(cygpath -w "$work")" TMP="$(cygpath -w "$work")" \
        PATH="$bin:/c/Windows/System32:/c/Windows" \
        /c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe -NoProfile -ExecutionPolicy Bypass \
        -File "$(cygpath -w "$work/go.ps1")" > output.txt 2>&1 < ../typed.txt || { cat output.txt >&2; return 1; }
    blocks "$doc" text | expect
    same_files "$doc"
    python -X utf8 "$here/probe.py" "$bin" cli
    echo "Windows: passed ($(head -1 output.txt), $(du -sm "$bin" | cut -f1) MB unpacked)"
    cd "$here"
    rm -rf -- "${base:?}"
}

linux() {
    local tgz bin base work doc
    tgz="$1"
    base=$(mktemp -d)
    work="$base/新 目录"
    mkdir -p "$work/项目"
    tar -xzf "$tgz" -C "$work"
    bin=$(echo "$work"/x-*)
    no_paths "$bin"/x "$bin"/xhost "$bin"/xtest "$bin"/licenses/*
    notices "$bin"
    cd "$work/项目"
    doc="$bin/docs/manual/01-start.md"
    typed "$doc" > ../typed.txt
    { echo 'set -e'; echo 'x --version'; echo 'xhost --version'
      blocks "$doc" powershell; echo 'x fmt --check hello'; echo 'x check hello'; } > ../go.sh
    env -i PATH="$bin:/usr/bin:/bin" HOME="$work" sh ../go.sh > output.txt 2>&1 < ../typed.txt || { cat output.txt >&2; return 1; }
    blocks "$doc" text | expect
    same_files "$doc"
    python3 "$here/probe.py" "$bin" cli
    echo "Linux: passed ($(head -1 output.txt), $(du -sm "$bin" | cut -f1) MB unpacked)"
    cd "$here"
    rm -rf -- "${base:?}"
}

desktop() (
    base=$(mktemp -d)
    trap 'cd "$here"; rm -rf -- "$base"' EXIT
    work="$base/桌面 验证"
    mkdir -p "$work/独立目录"
    cd "$work"
    /c/Windows/System32/tar.exe -xf "$(cygpath -w "$out"/x-ide-*.zip)"
    bin=$(echo "$work"/x-ide-*)
    notices "$bin"
    no_paths "$bin"/*.exe "$bin"/licenses/*
    grep -q WebView2 "$bin/README.md"
    cd 独立目录
    python -X utf8 "$here/probe.py" "$bin" ide
)

if [[ ${1:-} == package ]]; then
    [[ $# == 2 && $(uname -s) == Linux ]] || exit 2
    linux "$2"
    exit 0
fi
[[ $# -ge 2 && $2 =~ ^[A-Za-z0-9][A-Za-z0-9_-]{0,63}$ ]] || exit 2
linux_bin=
if [[ $(uname -s) != Linux && ( $1 == all || $1 == linux ) ]]; then
    if [[ -n ${X_LINUX_BIN:-} ]]; then
        linux_bin=$(realpath -e "$X_LINUX_BIN")
    elif ! command -v wsl.exe >/dev/null; then
        echo 'set X_LINUX_BIN to the linux-bin.tar used for this batch' >&2
        exit 1
    fi
fi
cd "$here/../.."
out="$here/out/$2"
if [[ $(uname -s) == Linux ]]; then
    if [[ $# == 3 && $1 == linux ]]; then
        [[ $(sha256sum "$out/SHA256SUMS" | cut -d' ' -f1) == "$3" ]]
    else
        python3 "$here/batch.py" verify "$out"
        python3 "$here/check_docs.py" "$out"
    fi
else
    python -X utf8 "$here/batch.py" verify "$out"
    python -X utf8 "$here/check_docs.py" "$out"
fi
(cd "$out" && sha256sum -c SHA256SUMS)

case "$1" in
    all|windows) windows; desktop ;;
    linux) ;;
    *) exit 2 ;;
esac
if [[ $1 != windows ]]; then
    if [[ $(uname -s) == Linux ]]; then
        linux "$out"/x-*-linux-x64.tar.gz
    elif [[ -n $linux_bin ]]; then
        commit=$(python -X utf8 -c 'import json, sys; sys.stdout.write(json.load(open(sys.argv[1], encoding="utf-8"))["commit"])' "$out/release.json")
        python -X utf8 "$here/linux_package.py" same "$linux_bin" "$commit" "$out"/x-*-linux-x64.tar.gz
        echo 'Linux: same programs as linux-bin.tar, which was tested when it was built'
    else
        p=$(cygpath -m "$here")
        MSYS_NO_PATHCONV=1 wsl.exe -d "${X_WSL:-Ubuntu}" -e bash "/mnt/$(echo "${p%%:*}" | tr 'A-Z' 'a-z')${p#*:}/verify.sh" linux "$2" "$(sha256sum "$out/SHA256SUMS" | cut -d' ' -f1)"
    fi
fi
