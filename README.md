# edon

A JavaScript runtime built on [Servo](https://github.com/servo/servo): ES
modules, web-standard globals and a small `Edon.*` namespace.

The name is "Node" spelled backwards. Deno swapped the syllables; Edon goes all
the way.

```sh
edon run examples/hello.js
```

## Building

On Debian or Ubuntu:

```sh
sudo apt install build-essential clang libclang-dev pkgconf libfontconfig-dev zlib1g-dev
cargo build
cargo test
```

The first build compiles Servo and takes a while. SpiderMonkey itself is
downloaded prebuilt by the `mozjs_sys` crate.

## API

| `Edon.` | |
|---|---|
| `args`, `mainModule`, `version` | About the running program |
| `cwd()`, `env.get(name)` | Its environment |
| `exit(code?)`, `exitCode` | Ending it |
| `readTextFile(path)`, `writeTextFile(path, text)` | Files; `path` is a string or `file:` URL |
| `inspect(value)` | Format a value as `console.log` does |
| `errors` | `NotFound`, `PermissionDenied`, `AlreadyExists` |

## Design

| Crate | Role |
|---|---|
| `edon_core` | Ops, module loading, `prelude.js` and the `Engine` trait. Knows nothing about Servo. |
| `edon_engine_servo` | Implements `Engine` with a page in a headless Servo. |
| `edon` | The command line. Picks the engine in one function. |

Servo is meant to be replaceable, for example by direct SpiderMonkey bindings.
A new engine has to:

1. evaluate the prelude with a native `host.call(json) -> json` function;
2. pass async op results to the prelude's `complete()`;
3. load modules through `Host::load`;
4. provide the web globals that Servo currently supplies, such as timers,
   `URL`, `performance`, `fetch`, and `error`/`unhandledrejection` events.

The tests in `crates/edon/tests` only use the command line, so they apply to
any engine.

## Known limitations

- `window` and `document` exist because programs run in a page. Do not use
  them: they will disappear along with Servo.
- `fetch` follows browser CORS rules, so servers that send no CORS headers
  cannot be read.
- A program ends when its timers, `Edon` calls, fetches and module loads are
  done. Other pending work, such as WebSockets, workers or reading
  `response.body` as a stream, does not keep it alive unless the main module
  awaits it.
- A top-level `await` that never settles hangs instead of being reported.
- No TypeScript, npm packages, permissions or HTTP server yet.
