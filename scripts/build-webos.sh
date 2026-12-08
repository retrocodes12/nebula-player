#!/bin/sh
# Builds the television binary (32-bit ARM, LG webOS) and packs it as an .ipk.
# Needs: the webOS native toolchain under $WEBOS_SDK, Docker, rustup's
# armv7-unknown-linux-gnueabi target, and ares-package (@webos-tools/cli).
set -e
cd "$(dirname "$0")/.."
SDK="${WEBOS_SDK:-$HOME/.local/opt/webos-sdk/arm-webos-linux-gnueabi_sdk-buildroot}"
[ -e "$SDK/bin/arm-webos-linux-gnueabi-gcc" ] || { echo "webOS toolchain not found at $SDK" >&2; exit 2; }

# The toolchain's own programs need glibc 2.36, so they run in a small container — unless WEBOS_DIRECT is set
# (a computer whose own glibc is new enough, as the GitHub runner in .github/workflows/build-webos.yml).
if [ -z "$WEBOS_DIRECT" ]; then
  docker rm -f webos-cc >/dev/null 2>&1 || true
  docker run -d --name webos-cc --memory=1200m -u "$(id -u):$(id -g)" -v "$HOME:$HOME" -v /tmp:/tmp debian:bookworm-slim sleep 3600 >/dev/null
  trap 'docker rm -f webos-cc >/dev/null 2>&1' EXIT
fi

# The program carries source paths in its error messages: they are written as /cargo and /src, not as this
# computer's folders (the same flags as .cargo/config.toml, which this setting replaces for the TV build).
export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_GNUEABI_RUSTFLAGS="-C target-cpu=cortex-a9 -C target-feature=-neon,-soft-float --remap-path-prefix=$HOME/.cargo/registry/src=/cargo --remap-path-prefix=$HOME/.rustup=/rustup --remap-path-prefix=$PWD=/src"
cargo build --release --target armv7-unknown-linux-gnueabi -j "${JOBS:-2}"
BIN=target/armv7-unknown-linux-gnueabi/release/nebula-native

# The bridge to the TV's frame-fed player (C++, see native/feed.cpp): a library of its own, loaded at
# run time from lib/ beside the program, so a TV it does not fit still runs the app.
SR="$SDK/arm-webos-linux-gnueabi/sysroot"
mkdir -p target/feed
scripts/webos-cxx -shared -fPIC -O2 -Wall -Wextra -o target/feed/libnebulafeed.so native/feed.cpp -I"$SR/usr/include/starfish-media-pipeline" -lplayerAPIs

rm -rf dist/stage
mkdir -p dist/stage/lib
cp "$BIN" dist/stage/nebula-native
cp target/feed/libnebulafeed.so dist/stage/lib/
cp webos/appinfo.json webos/icon.png webos/largeIcon.png dist/stage/
# Fonts for the scripts the interface font lacks: looked for in fonts/ beside the program.
mkdir -p dist/stage/fonts && cp assets/fonts/*.ttf dist/stage/fonts/
ares-package dist/stage -o dist --no-minify
ls -l dist/*.ipk
