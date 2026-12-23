# Security model

OmniRuntime is meant to run apps you don't fully trust. This page says what OmniRuntime actually protects, and where it falls short. **Don't use it to run hostile code in production yet.**

## What an app can do

An app can compute and use memory up to its limit. Core modules can call `log`,
`storage_get`, `storage_set`, `storage_delete`, `data_point_get` and
`clock_now`. Components can import the three WIT interfaces
`omnirt:app/logging`, `omnirt:app/storage` and `omnirt:app/data-points`. Both
formats require explicit grants for storage and data points, and core modules
also need one for the clock. Components can't read the time yet. The runtime
rejects other imports, including WASI, so apps have no direct access to files,
the network, randomness, the environment or processes.

## What protects what

| Threat | Protection | Where |
| --- | --- | --- |
| Reading or writing the host's memory | WebAssembly's memory safety, enforced by Wasmtime | Wasmtime |
| Calling host code it wasn't given | Core imports and versioned WIT interfaces are checked at load. Both paths exclude WASI | `runtime` |
| Using storage without permission | Every storage function, including `storage_delete`, checks the grant before reading guest memory or changing data | `host` |
| Reading information about the person without permission | `data_point_get` checks the data point was granted before it looks at the person, and only ever returns that one value | `host` |
| Reading the time without permission | `clock_now` checks the `clock` capability before it reads the host's clock | `host` |
| Timing other programs with the clock | The time is in whole seconds, and stays the same for the whole run | `host` |
| Passing bad pointers to the host | Core calls check pointer ranges. Wasmtime lifts component values through the canonical ABI | `host` |
| Using all the memory | One memory per module. All modules in a component share one `memory_mb` budget | `runtime` |
| Endless loops | One fuel budget and epoch deadline per store, including component instantiation | `runtime` |
| Flooding the log | 1 MiB of log output per run | `host` |
| Filling the host's memory with storage | `storage_kb` per app: 1 MiB by default, 64 MiB at most | `host` |
| Reading another app's storage | An app's storage handle can't name another app | `host` |
| Leaving something behind for the next run | A new instance every run | `runtime` |
| A changed bundle | A BLAKE3 hash of every file, checked before use | `bundle` |
| A bundle that writes outside its folder | Paths are checked; unpacking never overwrites | `bundle` |
| Running a bundle from an untrusted or forged publisher | Optional Ed25519 signature over the bundle digest, enforced with `--trusted-key` | `bundle`, `cli` |

## What it relies on

Wasmtime being correct. A bug in Wasmtime can break everything above, so keep it up to date.

## Known limits

- **`omnirt build` runs the `[build]` command from `app.toml` on your machine.** Only run `omnirt build` on app folders you trust, or pass `--no-build` to skip it. `omnirt run` and `omnirt verify` never execute this command.
- **omnirt doesn't know who anyone is.** The person in a run is whatever the host says. `omnirt run --person` and `--as` are for testing, and anyone can write any name in a person file. Checking identity is Omniport's job.
- **An app granted the clock knows when it runs.** It can behave differently on a certain date, so a test run today doesn't show what it does tomorrow. With storage as well, it can record when each run happened, and so when a person uses it. It can also see if the host's clock is wrong.
- **The clock isn't the only way to measure time.** `clock_now` can't time anything within a run, but an app that also has storage can compare runs to the nearest second, and whoever sees its log can time the lines.
- **Signatures are only required when `--trusted-key` is given.** `omnirt run` accepts unsigned bundles unless `--trusted-key` is passed; managing and distributing trusted public keys is up to the host. main
- **An app is known by its name.** Two apps with the same name share storage.
- **Storage is in memory only.** It's gone when `omnirt` exits.
- **Fuel doesn't count time inside host functions.** The time limit still applies.
- **The time limit is checked every 10 ms**, so a run may go slightly over.
- **Only successful runs report memory use.** The summary's peak memory is the memory the app reserved (the size of its memory), not what it touched. A run that stops for a memory limit says how much the app asked for; one that stops for fuel, time or a crash says nothing about memory.
- **Limits are per run.** Nothing limits how many runs a host starts at once.

If you find a way around something in the table, please report it as described in [SECURITY.md](../SECURITY.md).
