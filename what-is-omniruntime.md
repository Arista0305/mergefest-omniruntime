# What is OmniRuntime?

OmniRuntime lets developers write small applications, package them into a single file, and run them in a controlled environment where the runtime decides what each application is allowed to do.

It exists to answer one question:

**How can a platform run applications written by other developers without giving those applications unrestricted access to its computer, services and data?**

This page explains that problem using a university platform as an example, shows how OmniRuntime addresses it, and describes what it cannot do yet.

For commands, see the [README](README.md). For implementation details, see [architecture.md](docs/architecture.md).

## A story: Adding applications to Omniport

Imagine a university platform called Omniport. Students and staff use it to access different services and applications in one place.

Now imagine a student club wants to build a small mess-menu application. It should display the daily menu and perhaps let students save their food preferences.

The club's developers write the application themselves. They want it to be available inside Omniport, alongside the other applications students already use.

This sounds straightforward, but there is a problem.

The application was written by an external team. The platform cannot automatically trust all the code it contains.

If the application is run directly inside the platform with unrestricted access, it could:

- Access information that has nothing to do with the mess menu.
- Consume excessive memory or processing time.
- Get stuck in an endless loop.
- Attempt to access files or services it was never supposed to use.
- Use functionality that the platform never intended to provide to it.

The problem is not specific to a mess-menu application. Any application developed independently and introduced into a shared platform creates a similar trust problem.

**The platform needs a way to run applications without automatically trusting everything they can do.**

## The answer: Run applications in a sandbox

Instead of running the application directly inside the platform, the application is packaged and handed to OmniRuntime.

OmniRuntime executes its WebAssembly (WASM) code in an isolated environment.

A WASM application cannot automatically access the host computer's files, network or other resources. It can only interact with the functions that the runtime makes available to it.

OmniRuntime controls these functions and checks whether the application has permission to use them.

For example, the mess-menu application might be allowed to use its own storage, but it should not automatically receive access to unrelated platform information.

The platform remains responsible for its own services and data. OmniRuntime controls how the application executes and what capabilities it receives.

## What OmniRuntime does

| Feature | What it means |
|---|---|
| Running WASM apps | Applications are WebAssembly modules, executed using Wasmtime. |
| `app.toml` | Describes the application, its limits and the capabilities it requests. |
| `.omni` bundles | Packages an application and its manifest into one file. |
| Tamper check | Files inside a bundle are checked using BLAKE3 hashes before execution. |
| Memory limit | Restricts how much memory an application can use. |
| Fuel limit | Gives an application a fixed computation budget, stopping excessive execution. |
| Time limit | Stops an application that runs longer than its permitted duration. |
| Capabilities | Permissions that must be requested by an application and explicitly granted by its host. |
| Data points | Information about the person using the app, such as their name. Each one is a separate capability, named as Omniport names it. |
| Isolated execution | Each run receives its own execution instance. |
| The `omnirt` command | Provides commands to create, build, verify and run applications. |

## Example: An application that wants storage

Suppose the mess-menu application wants to remember a student's food preferences.

It needs storage, so its `app.toml` requests that capability:

```toml
[capabilities]
storage = true
```

But requesting a capability does not automatically grant it.

The person or platform running the application must explicitly allow it.

Without permission:

```console
$ omnirt run
error: the app called `omnirt.storage_get`, which needs the `storage` capability, but it was not granted
If you trust this app, allow it with --grant storage
```

With permission:

```console
$ omnirt run --grant storage --repeat 2
This app has run 1 time.
This app has run 2 times.
```

The application code has not changed. Only the permissions granted to it have changed.

This is the central idea behind OmniRuntime: **an application should only receive the capabilities that its host is willing to provide.**

## Example: An application that wants the student's name

The mess-menu application would like to greet the student by name. A name is information about the person using the app, so it is a *data point*, and the app asks for it by Omniport's name for it, `person.full_name`:

```toml
[capabilities]
data_points = ["person.full_name"]
```

There is no Omniport connected yet to say who the student is, so for testing, omnirt is given a made-up person in a file, `person.toml`. The data point still has to be granted:

```console
$ omnirt run --person person.toml
error: the app called `omnirt.data_point_get`, which needs the `person.full_name` capability, but it was not granted
If you trust this app, allow it with --grant person.full_name

$ omnirt run --person person.toml --grant person.full_name
Hello, Rahul Sharma!
Today's menu: poha for breakfast, rajma chawal for lunch, paneer and roti for dinner.
```

The app never sees everything about the person, only the data points it was granted, one at a time. You can try this with [`examples/mess-menu`](examples/mess-menu).

## Example: An application that misbehaves

Imagine an application contains an endless loop:

```rust
loop {}
```

Without execution limits, it could continue consuming resources indefinitely.

OmniRuntime gives the application a fixed computation budget called fuel.

When the application uses all its fuel, execution stops:

```console
$ omnirt run
error: fuel limit exceeded: the app used all 1000000000 units of fuel
```

The same principle applies to memory. If an application tries to exceed its configured memory limit, the runtime stops it rather than allowing it to consume unrestricted resources.

These limits help prevent one application from exhausting resources needed by the rest of the platform.

## How does this fit with Omniport?

OmniRuntime is intended to provide a controlled execution environment for applications that may eventually be made available through Omniport.

The responsibilities are deliberately separated:

| Omniport | OmniRuntime |
|---|---|
| Provides the platform where users access applications. | Executes application code in a sandbox. |
| Remains responsible for platform users and services. | Enforces application permissions and execution limits. |
| Decides which applications are made available to users. | Loads and runs the application bundles it receives. |
| Can eventually supply approved user information and services. | Makes those capabilities available through controlled host functions. |

For example, when the mess-menu application needs a student's name, Omniport would supply the logged-in student as the person, and grant `person.full_name` only if the app has been approved for it. OmniRuntime then gives the app that one data point, and nothing else about the student. Today, the made-up person from `--person` stands in for Omniport.

The application does not need direct access to the platform's underlying data.

This is an intended integration model, not a feature that is fully implemented today. The current runtime is being developed independently, with interfaces and permission conventions designed to make future integration possible.

## Why not just use Wasmtime?

Wasmtime is the engine that actually executes WebAssembly code.

It already provides important building blocks:

- Loading and executing WASM modules.
- Limiting memory usage.
- Counting computation through fuel.
- Allowing the host to provide functions to an application.

OmniRuntime does not replace Wasmtime. It builds an application-level system around it.

| Wasmtime provides | OmniRuntime adds |
|---|---|
| Loading and running a WASM module | Running an application with its manifest and configuration. |
| Host functions | A controlled set of host functions guarded by capabilities. |
| Memory and fuel controls | Limits configured through `app.toml`. |
| WASM module execution | An application bundle format (`.omni`). |
| A runtime library | A command-line tool for creating, building, verifying and running apps. |

A simple way to think about it:

**Wasmtime is the engine. OmniRuntime decides what application goes into the engine, what rules it must follow, and what capabilities it receives.**

## What people could build on it

OmniRuntime is intended to support applications that need to execute independently without receiving unrestricted access to their host.

Examples include:

- **Platform applications:** Small applications developed by independent teams and made available through a larger platform.
- **Student submissions:** Running submitted programs with memory and execution limits.
- **Automation:** Small programs that perform individual tasks with limited permissions.
- **Extensions:** Additional functionality developed by third parties for an existing application.

For an Omniport-based application, the idea is that a developer could build a small application, package it, and have its backend logic executed through OmniRuntime rather than giving it unrestricted access to the platform.

Each platform still needs to provide its own services and integration. OmniRuntime handles the shared execution and isolation layer.

## What it can't do yet

It is important to be clear about the current limitations. OmniRuntime is not yet a complete application platform or a finished Omniport integration.

| Missing feature | What it means today |
|---|---|
| Platform-specific functions | Applications cannot yet use platform services such as notifications or emails. |
| Input and output | Applications cannot yet receive arbitrary input and return structured results through the runtime. |
| Data points | Only one data point exists so far, `person.full_name`. Others, such as a student's enrolment number or roles, are not available to apps yet. |
| Network | Applications cannot communicate with external services through the runtime. |
| Filesystem | Applications cannot directly read or write host files. |
| Persistent storage | Storage is currently kept in memory and is lost when the runtime exits. |
| Signed bundles | Hashes detect changes to bundle contents, but do not establish who created the bundle. |
| Real platform identity | The person an app runs as is a made-up test person given on the command line. There is no live Omniport identity integration yet, and omnirt does not check who anyone is. |
| Hosting and application management | A complete application gateway, dashboard and deployment system are outside the current v0.1 scope. |

The [roadmap](docs/development-roadmap.md) and open issues describe which of these features are planned.

Also, passing tests does not prove that a sandbox cannot be broken. Running genuinely hostile code in production requires additional security testing and review. See [security-model.md](docs/security-model.md) for the protections and limitations.

## The bigger picture

In one sentence:

**OmniRuntime is an open-source, WebAssembly-based runtime that allows platforms to execute independently developed applications with controlled permissions and resource limits.**

For Omniport, this means applications could eventually be developed and packaged independently, while their execution remains controlled by OmniRuntime.

Omniport remains the platform. OmniRuntime provides the isolated environment in which these applications run.

Each application receives only the capabilities its host allows. It does not automatically receive unrestricted access to the platform's data or services.

Today, OmniRuntime is infrastructure rather than a product that an end user opens directly.

Version 0.1 focuses on proving the core execution path: writing an application, describing it in a manifest, packaging it, verifying it and running it with resource limits and permissions enforced.

Future work will make it more useful to platforms such as Omniport by adding structured input and output, more data points about the person using an app, host-provided services and persistent storage.
