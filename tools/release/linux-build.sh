#!/usr/bin/env bash
# 仅在编译容器内执行。下载和编译各用一次干净的源码。
set -euo pipefail
export LC_ALL=C
target=x86_64-unknown-linux-gnu
mkdir -p /work/source
tar -xm -C /work/source -f /in/source.tar
cd /work/source
case "$1" in
    fetch) cargo fetch --locked --target "$target"; exit 0 ;;
    build) ;;
    *) echo "expected fetch or build" >&2; exit 2 ;;
esac

s=$'\x1f'
CARGO_TARGET_DIR=/work/target \
    CARGO_PROFILE_RELEASE_STRIP=symbols \
    CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=/work/source=x${s}--remap-path-prefix=/work/target=build${s}--remap-path-prefix=$HOME/.cargo/registry/src=crates${s}--remap-path-prefix=$(rustc --print sysroot)=rust" \
    cargo build --release --locked --offline --target "$target" -p x -p xhost -p xtest

mkdir /work/pack
cd /work/pack
for p in x xhost xtest; do
    install -m 755 "/work/target/$target/release/$p" .
    # WEAK 指有就用、没有也行的符号。
    need=$(readelf -WV "$p" | grep 'Name: GLIBC_' | grep -v WEAK |
        grep -oE 'GLIBC_[0-9]+(\.[0-9]+)+' | cut -d_ -f2 | sort -V | tail -1)
    if [[ $(printf '%s\n' "$need" 2.28 | sort -V | tail -1) != 2.28 ]]; then
        echo "$p requires glibc $need" >&2
        exit 1
    fi
    echo "$need" >> /work/versions
    readelf -Wd "$p" | grep '(NEEDED)' | sed -E 's/^.*\[(.*)\].*$/\1/' > /work/needed
    while IFS= read -r lib; do
        case "$lib" in
            ld-linux-x86-64.so.2|libc.so.6|libm.so.6|libdl.so.2|libpthread.so.0|librt.so.1|libgcc_s.so.1)
                printf '"%s"\n' "$lib" >> /work/libraries ;;
            *) echo "$p requires unexpected library $lib" >&2; exit 1 ;;
        esac
    done < /work/needed
done

X_OPENSSL=/opt/openssl bash /tools/licenses.sh /work/source /work/pack "$target"
printf '%s\n' "$X_COMMIT" > commit
rustc -V > rustc
glibc=$(sort -V /work/versions | tail -1)
libs=$(sort -u /work/libraries | paste -sd, -)
printf '{"glibc":"%s","libraries":[%s]}\n' "$glibc" "$libs" > needs.json
tar -cf /out/linux-bin.tar.part commit rustc needs.json x xhost xtest \
    licenses/README.md licenses/texts.txt licenses/rust-std.html
mv /out/linux-bin.tar.part /out/linux-bin.tar
