#!/usr/bin/env bash
# 写包里的 licenses/：程序里用到的第三方代码、各自的许可证和原文。由 pack.sh、linux-build.sh 运行。
#
#   bash tools/release/licenses.sh <仓库> <包的目录> <编译目标> [desktop]
#
# cargo 按锁文件列出依赖。原文来自本地源码和 notices/，不联网。
set -euo pipefail
export LC_ALL=C.UTF-8
repo="$1" to="$2/licenses" target="$3"
sources=("${CARGO_HOME:-$HOME/.cargo}"/registry/src/*/)
work=$(mktemp -d)
trap 'rm -rf -- "${work:?}"' EXIT
mkdir -p "$to"

# 名字|版本|许可证|网址，每个依赖一行。仓库自己的 crate 后面带着路径，不算。
(
    cd "$repo"
    args=(--offline --locked -e normal --target "$target" --prefix none -f '{p}|{l}|{r}')
    programs=(-p x -p xhost -p xtest)
    if [[ ${4:-} == desktop ]]; then
        programs+=(-p x_mic)
        cargo tree "${args[@]}" --manifest-path ide/desktop/Cargo.toml -p xstudio -p x_document -p x_capture
    fi
    cargo tree "${args[@]}" "${programs[@]}"
) > "$work/tree"
tr -d '\r' < "$work/tree" | sed -E 's/ \(\*\)$//; s/ \(proc-macro\)\|/|/' | sort -u |
    awk -F'|' '$1 ~ /^[^ ]+ v[^ ]+$/ { sub(/ v/, "|", $1); print $1 "|" $2 "|" $3 }' > "$work/list"
# 仓库自己的 crate 都有路径。别的样子（例如 git 依赖）这里不认得，不能悄悄漏掉。
odd=$(tr -d '\r' < "$work/tree" | awk -F'|' '$0 != "" && $1 !~ /^[^ ]+ v[^ ]+( \(proc-macro\))?$/ && $1 !~ / \(([A-Za-z]:|\/)[^)]*\)$/' | sort -u)
[ -z "$odd" ] || { printf 'unknown dependencies:\n%s\n' "$odd" >&2; exit 1; }
[ -s "$work/list" ] || { echo "cargo tree listed no dependencies" >&2; exit 1; }

notices="$(dirname "$0")/notices"
check_hash() {
    local digest
    digest=$(sha256sum -- "$1")
    [[ ${digest%% *} == "$2" ]] || { echo "digest mismatch; review $1" >&2; exit 1; }
}

# 将已核对的原文作为单独的目录交给同一个扫描和去重步骤。
supplement() {
    local folder="$work/$1" file="$notices/$2"
    check_hash "$file" "$3"
    mkdir "$folder"
    cp "$file" "$folder/LICENSE"
    printf '%s\n' "$folder"
}

sdk=0
while IFS='|' read -r name version license url; do
    dir=
    for s in "${sources[@]}"; do [ ! -d "$s$name-$version" ] || dir="$s$name-$version"; done
    [ -n "$dir" ] || { echo "no source for $name $version on this computer" >&2; exit 1; }
    [ -n "$license" ] || { echo "$name $version does not state a license" >&2; exit 1; }
    case "$name-$version" in
        cranelift-assembler-x64-0.132.3|cranelift-bitset-0.132.3|wasmtime-internal-core-45.0.3)
            supplement "$name-$version" wasmtime.txt 268872b9816f90fd8e85db5a28d33f8150ebb8dd016653fb39ef1f94f2686bc5 ;;
        webview2-com-0.39.1|webview2-com-sys-0.39.1|webview2-com-macros-0.8.1)
            if [[ $name == webview2-com-sys && ${4:-} == desktop ]]; then
                check_hash "$dir/x64/WebView2LoaderStatic.lib" 89c6b872783b8f6c3cedbff618adb42082d455c615453ae10cfc753f1e8f25d8
                sdk=1
            fi
            supplement "$name-$version" webview2-rs.txt 0dcf41516e608bbcb6cdc5229feb7b86fe4a643b85e7df251133c93408fdac73 ;;
        *) printf '%s\n' "$dir" ;;
    esac
done < "$work/list" > "$work/dirs"

# WebView2LoaderStatic.lib 由 MSVC 静态链接，不在 cargo tree 里。
if [[ ${4:-} == desktop ]]; then
    [[ $target == x86_64-pc-windows-msvc && $sdk == 1 ]] ||
        { echo 'review the webview2-com-sys version used by the IDE and the Microsoft SDK license' >&2; exit 1; }
    echo 'Microsoft WebView2 SDK|1.0.3800.47|BSD-3-Clause|https://www.nuget.org/packages/Microsoft.Web.WebView2/1.0.3800.47/License' >> "$work/list"
    supplement sdk microsoft-webview2-sdk.txt 9995174528dba139ca753d02d8667dbec49f65ab17e65c643a914f2b58cfb4a2 >> "$work/dirs"
fi

# 静态编入的 OpenSSL 另列一行，许可原文和其他库一起去重。
if [[ -n ${X_OPENSSL:-} ]]; then
    echo 'OpenSSL|3.5.10|Apache-2.0|https://openssl-library.org/' >> "$work/list"
    printf '%s\n' "$X_OPENSSL" >> "$work/dirs"
fi

# 各个依赖里的许可证文件：依赖|目录|文件。
tr '\n' '\0' < "$work/dirs" | xargs -0 sh -c 'find "$@" -type f \( -iname "licen[cs]e*" -o -iname "copying*" -o -iname "unlicense*" -o -iname "notice*" -o -iname "copyright*" \) ! -name "*.rs"' find |
    sort > "$work/files"

# 内容相同的原文只放一份，前面写着哪些依赖用它。没有原文的记进 missing。
awk -F'|' -v dirs="$work/dirs" -v files="$work/files" -v missing="$work/missing" -v count="$work/count" '
    BEGIN {
        printf "" > missing
        while ((getline file < files) > 0) all[++n] = file
        print "下面是各个依赖的许可证原文，内容相同的只放一份。每一份前面写着哪些依赖用它。"
    }
    {
        getline dir < dirs
        found = 0
        for (i = 1; i <= n; i++) {
            if (index(all[i], dir "/") != 1) continue
            found = 1
            text = ""
            while ((ok = (getline line < all[i])) > 0) { sub(/[ \t\r]+$/, "", line); text = text line "\n" }
            if (ok < 0 || text == "") { print "cannot read " all[i] > "/dev/stderr"; exit 1 }
            close(all[i])
            if (!(text in users)) order[++m] = text
            users[text] = users[text] $1 " " $2 "（" substr(all[i], length(dir) + 2) "）\n"
        }
        if (!found) print > missing
    }
    END {
        double = sprintf("%80s", ""); single = double
        gsub(/ /, "=", double); gsub(/ /, "-", single)
        for (i = 1; i <= m; i++) printf "\n%s\n%s%s\n\n%s", double, users[order[i]], single, order[i]
        print m + 0 > count
    }' "$work/list" > "$work/texts.txt"
if [[ -s "$work/missing" ]]; then
    echo 'packaging stopped; license text is missing for these dependencies' >&2
    cat "$work/missing" >&2
    exit 1
fi
cp "$work/texts.txt" "$to/texts.txt"

rust=$(rustc --print sysroot | tr -d '\r')
std="$rust/share/doc/rust/COPYRIGHT-library.html"
[ -f "$std" ] && cp "$std" "$to/rust-std.html"

rows() { awk -F'|' '{ printf "| %s | %s | `%s` | %s |\n", $1, $2, $3, "<" ($4 != "" ? $4 : "https://crates.io/crates/" $1 "/" $2) ">" }' "$1"; }
{
    echo '# 第三方代码的许可声明'
    echo
    echo "本包程序里用到了 $(wc -l < "$work/list" | tr -d ' ') 个第三方库，许可证的原文在 [texts.txt](texts.txt)。许可证写着 \`OR\` 或 \`/\` 的，可以任选一种。"
    echo
    if [ -f "$to/rust-std.html" ]; then
        echo "程序里还有 Rust 的标准库（$(rustc --version | cut -d' ' -f2)，\`MIT OR Apache-2.0\`），它的声明在 [rust-std.html](rust-std.html)。"
    else
        echo "程序里还有 Rust 的标准库（$(rustc --version | cut -d' ' -f2)，\`MIT OR Apache-2.0\`，<https://github.com/rust-lang/rust>），打包的电脑上没有找到它的声明。"
    fi
    printf '\n## 全部\n\n| 库 | 版本 | 许可证 | 网址 |\n|---|---|---|---|\n'
    rows "$work/list"
} > "$to/README.md"
echo "license notices: $(wc -l < "$work/list" | tr -d ' ') libraries, $(cat "$work/count") license texts, $(wc -l < "$work/missing" | tr -d ' ') without a license text"
