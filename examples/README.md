# Examples

Three small apps, written in Rust with [`omnirt-guest`](../crates/guest).

| App | Shows |
| --- | --- |
| [`hello-world`](hello-world) | The smallest app: logs one line. |
| [`simple-counter`](simple-counter) | The storage capability: counts its own runs. |
| [`mess-menu`](mess-menu) | A data point: greets the person using it by name, read with `person.full_name`. |

Each one is its own Cargo project, built for `wasm32-unknown-unknown`.

```sh
rustup target add wasm32-unknown-unknown    # once
cargo install --path crates/cli             # once, from the repo root

cd examples/hello-world
omnirt build
omnirt run
```

That prints `Hello from OmniRuntime!`. `simple-counter` asks for storage, so it only works when you allow it:

```sh
cd examples/simple-counter
omnirt build
omnirt run --grant storage --repeat 3
```

It prints "This app has run 1 time.", then 2, then 3. Each run starts with fresh memory, so the count can only come from storage. Storage is kept in memory for as long as `omnirt` runs, so a new `omnirt run` starts again from 1. Without `--grant storage`, the app is stopped the moment it touches storage.

`mess-menu` asks for the data point `person.full_name`: the name of the person using the app. There's no Omniport to say who that is, so give omnirt the test person in `person.toml`, and grant the data point:

```sh
cd examples/mess-menu
omnirt build
omnirt run --person person.toml --grant person.full_name
```

It prints "Hello, Rahul Sharma!" and the menu. Without `--grant person.full_name`, the app is stopped as soon as it asks for the name.

## Component example

[hello-component](hello-component) uses the shared WIT logging interface. Follow the [component build instructions](../docs/component-model.md) to install wasm-tools and run it.
