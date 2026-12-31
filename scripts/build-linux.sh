#!/bin/sh
set -eu
export LC_ALL=C TZ=UTC CARGO_INCREMENTAL=0 SOURCE_DATE_EPOCH=315532800
export CARGO_PROFILE_RELEASE_STRIP=symbols CARGO_PROFILE_RELEASE_LTO=fat
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 CARGO_PROFILE_RELEASE_OPT_LEVEL=3
export RUSTFLAGS="-C target-feature=+crt-static --remap-path-prefix=/src=/source --remap-path-prefix=/usr/local/cargo=/cargo"
if [ ! -f /linux-headers.apk ]; then
  wget -O /linux-headers.apk https://dl-cdn.alpinelinux.org/alpine/v3.25/main/x86_64/linux-headers-7.2.1-r0.apk
fi
echo "45e0d4df3e4002122c953d0af6e208f1e8369fc6c88c67138400b87f871fd54b  /linux-headers.apk" | sha256sum -c -
apk add --no-network /linux-headers.apk
cargo build --release --locked --target x86_64-unknown-linux-musl --bins
