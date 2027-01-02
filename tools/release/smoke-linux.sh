#!/usr/bin/env bash
# 在四个原始镜像里离线验证工具链，另用 AlmaLinux 的系统证书做一次 HTTPS 请求。
set -euo pipefail
repo=$(cd "$(dirname "$0")/../.." && pwd)
work=$(mktemp -d)
trap 'rm -rf -- "${work:?}"' EXIT
tar -xzf "$1" -C "$work"
packages=("$work"/x-*-linux-x64)
[[ ${#packages[@]} == 1 && -d ${packages[0]} ]] || { echo "expected one Linux package" >&2; exit 1; }
args=(run --rm -i --security-opt label=disable -v "${packages[0]}:/opt/x:ro" -w /tmp)
for image in almalinux:8 debian:12-slim ubuntu:22.04 fedora:latest; do
    echo "Checking $image offline"
    docker "${args[@]}" --network none -v "$repo/runtime/host/demo/counting.x:/tmp/counting.x:ro" \
        "$image" bash -s <<'OFFLINE'
set -euo pipefail
export PATH="/opt/x:$PATH"
for p in x xhost xtest; do
    libs=$(ldd "/opt/x/$p")
    printf '%s\n' "$libs"
    if [[ $libs == *"not found"* ]]; then exit 1; fi
done
x --version
xhost --version
x new hello
x check hello
x test hello
dir=$(mktemp -d)
x build counting.x --out "$dir"
xhost "$dir/counting.Bumper.xs" "$dir/counting.Counter.xs" \
    --call 1.bump=7 --replace 2 "$dir/counting.DoubleCounter.xs" \
    --call 1.bump=3 --remove 1 --call 2.get 2>&1 | tee result
grep -Fx '2.get = 6' result
OFFLINE
done

echo "Checking HTTPS on almalinux:8"
docker "${args[@]}" almalinux:8 bash -s <<'ONLINE'
set -euo pipefail
export PATH="/opt/x:$PATH"
cat > x.pack <<'PACK'
pack probe @0.1.0
allow net "example.com:443"
PACK
cat > probe.x <<'PROBE'
use std.net

/// 取一个网页，返回状态码。
strand Probe @1 {
    need http: net.Http@1

    /// 网页的状态码。
    tool status() -> Result[I64, net.NetErr] {
        const r = http.get("https://example.com/")?
        return ok(widen[I64](r.status))
    }
}
PROBE
x build . --out out --offline
xhost --allow-net example.com:443 out/probe.Probe.xs --call-json '1.status={}' 2>&1 | tee result
grep -Fx '1.status = {"ok":200}' result
ONLINE
