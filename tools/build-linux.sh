#!/bin/sh
# Builds the static Linux agent on any machine with Rust and Zig. The TLS
# library has parts in C and assembly, and Zig compiles them for Linux, so this
# works from Windows too.
#
#   rustup target add x86_64-unknown-linux-musl
#   ZIG=/path/to/zig sh tools/build-linux.sh
set -eu
ZIG=${ZIG:-zig}

export CC_x86_64_unknown_linux_musl="$ZIG cc -target x86_64-linux-musl"
export AR_x86_64_unknown_linux_musl="$ZIG ar"
export CFLAGS_x86_64_unknown_linux_musl="-O2 -fPIC -fno-sanitize=undefined"
# Otherwise the build adds compiler flags that Zig does not take.
export CRATE_CC_NO_DEFAULTS=1
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld

cd "$(dirname "$0")/.."
cargo build --release --target x86_64-unknown-linux-musl -p wyrmwatch-agent "$@"
