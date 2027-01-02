#!/usr/bin/env bash
# 用法：linux.sh <源码包> <提交号> <放结果的目录>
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

if [[ $# != 3 || ! $2 =~ ^[0-9a-f]{40}$ ]]; then
    echo 'usage: linux.sh <source.tar> <commit> <output directory>' >&2
    exit 2
fi
engine=${X_CONTAINER:-}
if [[ -z $engine ]]; then
    engine=$(command -v docker || command -v podman) || {
        echo 'docker or podman is needed to build the Linux package' >&2
        exit 1
    }
fi
here=$(cd "$(dirname "$0")" && pwd)
sdk="$here/linux-sdk"
digest=$(sha256sum < "$sdk/Containerfile")
image="x-linux-sdk:${digest:0:12}"
if ! "$engine" image inspect "$image" >/dev/null 2>&1; then
    "$engine" build -t "$image" -f "$sdk/Containerfile" "$sdk"
fi

cache="$HOME/.cache/xloom-release/cargo"
mkdir -p "$cache" "$3"
source_tar=$(realpath -e "$1")
work=$(mktemp -d)
cleanup() {
    rm -rf -- "${work:?}"
    if [ -n "${X_LINUX_SCOPE:-}" ]; then give_back; fi
}
trap cleanup EXIT
args=(run --rm --security-opt label=disable
    -e "CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-2}" -e "X_COMMIT=$2"
    -v "$cache:/root/.cargo" -v "$source_tar:/in/source.tar:ro"
    -v "$here:/tools:ro" -v "$work:/out")
"$engine" "${args[@]}" "$image" bash /tools/linux-build.sh fetch
"$engine" "${args[@]}" --network none "$image" bash /tools/linux-build.sh build
cp "$work/linux-bin.tar" "$3/linux-bin.tar"
