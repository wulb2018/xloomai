#!/usr/bin/env bash
# 用法：bash tools/ci/linux-exe.sh target/debug
# 安装包验证时改用解包目录，第二个参数给 A10。挂载操作只在临时容器中执行。
set -euo pipefail
bin=$(realpath "$1")
cd "$(dirname "$0")/../.."
work=$(mktemp -d)
trap 'rm -rf -- "${work:?}"' EXIT
item=${2:-A4}
trap 'echo "FAILED $item" >&2' ERR
x="$bin/x"
pick="$work/pick"
"$x" build examples/pick --exe "$pick"
printf 'one cat\ntwo dogs\n' > "$work/input"
printf 'one cat\n' > "$work/expected"

if [[ $item == A10 ]]; then
    docker run --rm -i --network none -v "$pick:/pick:ro" almalinux:8 /pick cat \
        < "$work/input" > "$work/result"
    cmp "$work/expected" "$work/result"
    echo "ok A10"
    exit 0
fi

mkdir "$work/empty"
cp "$pick" "$work/empty/"
# 同时检查命中和没有命中的退出码，不能把两次运行都出错当成通过。
for word in cat absent; do
    rc=0
    "$x" run examples/pick -- "$word" < "$work/input" > "$work/ref" || rc=$?
    if [[ $word == cat ]]; then
        test "$rc" = 0
        cmp "$work/expected" "$work/ref"
    else
        test "$rc" = 1
    fi
    actual=0
    (cd "$work/empty" && env -i ./pick "$word") < "$work/input" > "$work/result" || actual=$?
    test "$actual" = "$rc"
    cmp "$work/ref" "$work/result"
done
echo "ok A4"

item=A5
(umask 077; "$x" build examples/pick --exe "$work/private")
test "$(stat -c %a "$work/private")" = 700
echo "ok A5"

item=A6
# 用管道保持旧进程在读输入，确认它已经打开了要替换的文件。
mkfifo "$work/pipe"
"$pick" cat < "$work/pipe" > "$work/old" &
pid=$!
exec 3>"$work/pipe"
for ((i=0; i<100; i++)); do
    [[ /proc/$pid/exe -ef $pick ]] && break
    sleep .05
done
[[ /proc/$pid/exe -ef $pick ]]
"$x" build examples/pick --exe "$pick" 3>&-
[[ -e /proc/$pid/exe && ! /proc/$pid/exe -ef $pick ]]
cat "$work/input" >&3
exec 3>&-
wait "$pid"
cmp "$work/expected" "$work/old"
"$pick" cat < "$work/input" > "$work/new"
cmp "$work/expected" "$work/new"
echo "ok A6"

item=A7
# Ubuntu 的精简镜像可能没有调试版宿主使用的 OpenSSL。只挂载实际依赖的库。
args=(run --rm --network none -e LD_LIBRARY_PATH=/deps)
ldd "$pick" > "$work/libs"
while read -r name arrow path rest; do
    case "$name" in
        libssl.so.*|libcrypto.so.*) args+=(-v "$path:/deps/$name:ro") ;;
    esac
done < "$work/libs"
docker "${args[@]}" -i --read-only --tmpfs /tmp:noexec -v "$pick:/pick:ro" \
    ubuntu:24.04 /pick cat < "$work/input" > "$work/result"
cmp "$work/expected" "$work/result"
echo "ok A7"

item=A8
"$pick" --help > "$work/help"
grep -Fq 'Prints the lines of standard input' "$work/help"
docker "${args[@]}" --privileged -v "$pick:/pick:ro" ubuntu:24.04 \
    bash -ec 'umount -l /proc; test ! -e /proc/self; ./pick --help' > "$work/result"
cmp "$work/help" "$work/result"
echo "ok A8"

item=A9
docker "${args[@]}" -i --tmpfs /small:size=1m -v "$bin/x:/bin-x/x:ro" \
    -v "$bin/xhost:/bin-x/xhost:ro" -v "$PWD/examples/pick:/src/pick:ro" ubuntu:24.04 bash -s <<'FULL'
set -euo pipefail
# 解析依赖时要写 x.lock。只让输出磁盘满，源码副本保持可写。
cp -R /src/pick /tmp/pick
echo original > /small/pick
if dd if=/dev/zero of=/small/fill bs=4096 count=256 2> /tmp/dd.log; then exit 1; fi
grep -F 'No space left on device' /tmp/dd.log
if /bin-x/x build /tmp/pick --exe /small/pick > /tmp/log 2>&1; then exit 1; fi
cat /tmp/log
grep -Fq 'cannot write' /tmp/log
test "$(cat /small/pick)" = original
! compgen -G '/small/.x-exe-*' || exit 1
FULL
echo "ok A9"
