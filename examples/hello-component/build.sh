#!/bin/sh
set -eu
cargo build --locked --target wasm32-unknown-unknown --release
wasm-tools component new target/wasm32-unknown-unknown/release/hello_component.wasm -o target/hello.component.wasm
