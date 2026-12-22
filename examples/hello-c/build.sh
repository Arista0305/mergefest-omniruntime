#!/bin/sh
set -eu
mkdir -p target
clang --target=wasm32 -nostdlib -Wl,--no-entry -Wl,--export=run -Wl,--export-memory \
    hello.c -o target/hello_c.wasm
