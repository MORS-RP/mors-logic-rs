<p align="center">
  <a href="https://mors-rp.org">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="./assets/mors-header-dark.svg">
      <img src="./assets/mors-header.svg" width="100%" alt="Merge the walrus beside the MORS wordmark — Measurable Open Roleplay Standard">
    </picture>
  </a>
</p>

<h1 align="center">MORS Logic for Rust</h1>

<p align="center">
  <a href="https://www.npmjs.com/package/@mors-rp/logic"><img alt="@mors-rp/logic on npm" src="https://img.shields.io/npm/v/@mors-rp/logic?logo=npm&amp;logoColor=white&amp;color=AF0125"></a>
  <a href="https://www.npmjs.com/package/@mors-rp/logic"><img alt="Monthly npm downloads" src="https://img.shields.io/npm/dm/@mors-rp/logic?color=0011AA"></a>
  <a href="https://github.com/MORS-RP/mors-logic-rs/actions/workflows/conformance.yml"><img alt="CI on main" src="https://img.shields.io/github/actions/workflow/status/MORS-RP/mors-logic-rs/conformance.yml?branch=main&amp;label=CI&amp;logo=githubactions&amp;logoColor=white"></a>
  <a href="https://github.com/MORS-RP/mors/tree/63ad5bfc96ba04e96fca51baa3890043b6817783"><img alt="MORS draft · December 2026" src="https://img.shields.io/badge/MORS-draft-06664A"></a>
</p>

<p align="center">
  <a href="#rust">Rust</a> ·
  <a href="#install-the-npm-bindings">JavaScript</a> ·
  <a href="#held-picks">Held picks</a> ·
  <a href="#diagnostics">Diagnostics</a> ·
  <a href="#data-driven-hosts-and-webassembly">Host API</a> ·
  <a href="#conformance">Conformance</a> ·
  <a href="https://docs.mors-rp.org">MORS docs</a>
</p>

**Run MORS templates and expressions in Rust or JavaScript.** Compile a template once, supply the data for a generation and inspect the text it produced, the values it read and the writes it proposed.

This repository implements the [MORS Logic 0.1 draft, revision 2](https://github.com/MORS-RP/mors/tree/63ad5bfc96ba04e96fca51baa3890043b6817783) with the MORS Preset §7 reference host. The native library and the WebAssembly package pass the same **775 reference cases**. For full presets, lorebooks and chat history, see [MORS Engine](https://github.com/MORS-RP/mors-js).

## Use the library

Ada has taken two rides. When she boards the night train, the template adds one to `chat.rides` and prints her ticket. The next expression can read the new count immediately. Your app decides when to save it.

![A red night train crosses a mountain viaduct. The inputs are user Ada and chat.rides 2. The printed ticket reads “Ticket 3 for Ada”.](./assets/night-train.svg)

### Rust

Add these lines under `[dependencies]` in `Cargo.toml`. The crate uses Rust edition 2024 and builds with Cargo alone.

```toml
mors-logic = { git = "https://github.com/MORS-RP/mors-logic-rs", tag = "logic-v0.3.0" }
serde_json = "1"
```

Save this as `src/main.rs` and run `cargo run`.

```rust
use mors_logic::{Check, Program, Scope};
use serde_json::json;

fn main() {
    let check = Check::default();
    let ticket = Program::template(
        "{{#set chat.rides = chat.rides + 1}}Ticket {{chat.rides}} for {{user}}",
        &check,
    )
    .unwrap();
    let frequent = Program::expression("chat.rides >= 3", &check).unwrap();

    let mut scope = Scope::new(42);
    scope.set_root("user", json!("Ada"));
    scope.set_root("chat", json!({"rides": 2}));

    let result = scope.run(&ticket);
    println!("{}", result.output); // Ticket 3 for Ada
    assert_eq!(result.writes[0].target, "chat.rides");
    assert!(result.writes[0].staged);
    assert!(scope.run(&frequent).value.unwrap().truthy());
}
```

## Install the npm bindings

```sh
npm install @mors-rp/logic@0.3.0
```

The [JavaScript package](https://github.com/MORS-RP/mors-logic-rs/blob/main/logic/README.md) runs the same interpreter through WebAssembly and includes [TypeScript declarations](https://github.com/MORS-RP/mors-logic-rs/blob/main/logic/index.d.ts). Save the example as `ticket.mjs` and run `node ticket.mjs` with Node.js 24.

```js
import { init, compile, Scope } from '@mors-rp/logic'

await init()
const ticket = compile(
  '{{#set chat.rides = chat.rides + 1}}Ticket {{chat.rides}} for {{user}}'
)
const scope = new Scope({ seed: '42', roots: { user: 'Ada', chat: { rides: 2 } } })

try {
  if (ticket.diagnostics.length) throw Error(JSON.stringify(ticket.diagnostics))
  const result = scope.run(ticket)
  console.log(result.output)                // Ticket 3 for Ada
  console.log(scope.state.roots.chat.rides) // 3
} finally {
  scope.free()
  ticket.free()
}
```

<details>
<summary>Browser loading, other runtimes and version numbers</summary>

Call `await init()` once before creating programs or scopes. A browser loads the adjacent `pkg/logic_bg.wasm` over HTTP. Node, Bun and Deno can load local files. Deno needs read permission. For a separate asset pipeline, pass a URL, a response, bytes or a compiled WebAssembly module to `init`. The binary is exported as `@mors-rp/logic/wasm`.

The specification, Rust crate and npm package have independent versions. The tag `logic-v0.3.0` contains the Rust crate `mors-logic` 0.1.0 and JavaScript bindings `@mors-rp/logic` 0.3.0. Both implement Logic 0.1 revision 2.

</details>

## Held picks

The ticket and the departure board should name the same destination. Use the same `pick` key in both places. With seed `42` and a fresh scope, the first call chooses **Pine**. The second reads the held value for `stop`.

![Two snow-covered signs point to Aurora and Pine. The first call draws Pine once. The same key returns Pine again with zero new draws.](./assets/held-pick.svg)

```rust
use mors_logic::{Check, Program, Scope};

let route = Program::template(
    r#"{{pick(["Aurora", "Pine"], "stop")}}"#,
    &Check::default(),
)
.unwrap();
let mut scope = Scope::new(42);

let ticket = scope.run(&route);
let board = scope.run(&route);

assert_eq!(ticket.output, "Pine");
assert_eq!(board.output, ticket.output);
assert_eq!(ticket.draws.len(), 1);
assert!(board.draws.is_empty());
assert_eq!(board.read_records()[0]["pick"], "stop");
```

A `Program` holds the compiled source. A `Scope` holds one generation's data, writes, picks and counters. Reuse the scope across items in a generation. To carry a destination into the next generation, pass the saved picks into the new scope. To disable the pick store, use `picks = None` in Rust or `picks: null` in JavaScript.

## Diagnostics

The departure board reads `Next stop {{train.stop}}`. The default Preset host has no root named `train`, so the parser points to the first letter of that name. If the app supplies the station under `chat`, use `Next stop {{chat.stop}}`.

![A red railway signal beside a station board. The unknown root train is underlined in Next stop {{train.stop}}. The diagnostic is logic.parse at line 1, column 13.](./assets/signal.svg)

<details>
<summary>Check the source position and run the corrected template</summary>

```rust
use mors_logic::{Check, Program, Scope};
use serde_json::json;

let check = Check::default();
let mut scope = Scope::new(42);
let bad = scope.evaluate("board", "Next stop {{train.stop}}", &check, false);
let error = &bad.diagnostics[0];
assert_eq!(error.code, "logic.parse");
assert_eq!((error.pos.line, error.pos.col, error.pos.offset), (1, 13, 12));

scope.set_root("chat", json!({"stop": "Pine"}));
let fixed = Program::template("Next stop {{chat.stop}}", &check).unwrap();
assert_eq!(scope.run(&fixed).output, "Next stop Pine");
```

Positions refer to the unmodified source. Lines and columns start at one. Offsets start at zero. Columns and offsets count UTF-16 code units, so a character such as 🚂 takes two units.

</details>

## Data-driven hosts and WebAssembly

| Task | Rust | JavaScript |
| --- | --- | --- |
| Compile a template | `Program::template` | `compile(source)` |
| Compile a bare expression | `Program::expression` | `compile(source, { expression: true })` |
| Supply data | `Scope::set_root` | `scope.setRoot` |
| Check declarations | `Scope::lints` | `scope.lints` |
| Evaluate a program | `Scope::run` | `scope.run` |
| Inspect grouped reads | `result.read_records()` | `result.reads` |

<details>
<summary>Compilation, declarations and values</summary>

- `Program::template` and `Program::expression` return a reusable program or load diagnostics. Use `Program::parse(item_id, text, &check, is_expression)` to label diagnostics. `Scope::evaluate` checks and runs a single source, retaining independent declaration warnings even when load errors prevent execution.
- `Check::default()` allows block content. Choose `Kind::Condition`, `OptionWhen`, `CaptureWhen`, `TransformWhen` or `Transform` for restricted contexts. Set `wrapper`, `chat_vars` and `choice_options` when the host supplies those declarations. Omitting a declaration list disables that whitelist.
- Supply resolved JSON roots, choice metadata, declared types and any prior counters on the scope. `Value::output()` renders Logic text, `Value::equals()` applies Logic equality and `Value::json()` converts to ordinary JSON. Supply finite numbers.
- `parse_seed` accepts decimal and hexadecimal seed strings. `splitmix64` returns the raw word and uniform draw for an arbitrary index.

</details>

<details>
<summary>Reads, staged writes and limits</summary>

`Scope::run` includes declaration warnings and returns output or an expression value, reads, ordered writes, draws, new picks, diagnostics and the limit name, if any. The scope holds the updated stores. If an item hits a limit, the interpreter rolls back its writes and new picks. Consumed draws, iterations and work still count.

`Evaluation.read_positions` aligns with the raw reads. `Evaluation.read_picks` identifies held keys by read index. Both the native runner and the WASM binding use `Evaluation::read_records()` to group reads by source position, evaluated path or held key, and JSON value. Records follow first completion order. Single reads omit `count`. In JavaScript, use `read.count ?? 1` when migrating from the 0.1.0 development build.

</details>

<details>
<summary>Custom policies and host functions</summary>

Set `Check.policy = Some(Policy { read, write, random })` before compiling to replace the Preset root and randomness grants for a source kind. The program keeps that policy. Readable and writable roots are independent.

Each writable root has `Writable { staged, strict, types }`. With `strict` enabled, the top-level name must occur in `types`. Set `staged` to mark persistent writes in the result. Populate granted roots with `Scope::set_root`, provide choice metadata in `Scope.choices` and use a fresh scope per generation. For S0, set `ignore_chat = true` and `picks = None`.

The 0.3.0 bindings expose parsed access paths, host function grants and synchronous write validation. In Rust, `Check.functions` grants exact arities. Use `..Default::default()` for unused fields of a `Check` literal. `Scope::run_hosted` accepts a JSON request handler. A call contains `call` and `args` and expects `{"result": value}`. The [host extension guide](https://github.com/MORS-RP/mors-logic-rs/blob/main/logic/README.md#host-extensions-in-030) documents write requests and responses.

Keep host callbacks pure so a later limit can safely roll back the item. The original host and its 775 cases use no extensions.

</details>

<details>
<summary>Native dependencies and the host boundary</summary>

The native library uses `serde` and `serde_json` for JSON, including round-trip float parsing, plus `regex` and its parser `regex-syntax`. Large patterns that exceed the byte automaton's compilation threshold use a scalar Thompson machine sharing Unicode classes. Both matchers avoid backtracking.

The library implements the Logic interpreter and the host interface exercised by the table. The embedding app handles data preparation, full preset loading, prompt assembly, transform substitution and persistence. The [TypeScript engine](https://github.com/MORS-RP/mors-js) uses this interpreter through its WASM bindings.

</details>

## Conformance

<img align="right" src="./assets/merge-11-mint.svg" width="100" alt="Merge smiling with his eyes closed">

**All 775 cases passed in both runtimes.** The command-line runner and the Node.js tests use the same [reference table](https://github.com/MORS-RP/mors-logic-rs/blob/main/tests/logic-cases.json) from [MORS revision 63ad5bf](https://github.com/MORS-RP/mors/tree/63ad5bfc96ba04e96fca51baa3890043b6817783).

| Case type | Native Rust | Node.js + WASM |
| --- | ---: | ---: |
| Templates | 738 / 738 | 738 / 738 |
| Expressions | 31 / 31 | 31 / 31 |
| Random number generation | 6 / 6 | 6 / 6 |
| **Total** | **775 / 775** | **775 / 775** |

The [implementation notes](https://github.com/MORS-RP/mors-logic-rs/blob/main/NOTES.md) explain the host boundary, read grouping and limits of regex translation.

## Reproduce from a clean clone

The repository includes the test table. The first build may fetch crates. The evaluator and runner work offline.

```sh
gh repo clone MORS-RP/mors-logic-rs
cd mors-logic-rs
cargo build --locked
cargo test --locked
cargo run --locked --bin logic-table -- tests/logic-cases.json
```

<details>
<summary>Expected output, exit codes and custom tables</summary>

```text
expr 31/31
rng 6/6
template 738/738
total 775/775
```

To check another `mors.logic.cases` 0.1 table, run `target/debug/logic-table /absolute/path/to/logic-cases.json` after the build. The runner compares diagnostics as a multiset and trace records in order. It prints each failing row and its mismatched fields. It reports malformed cases separately and excludes them from both pass and failure totals, including every occurrence of a duplicate ID, unknown members and out-of-range input numbers.

| Exit code | Meaning |
| --- | --- |
| `0` | All cases passed. |
| `1` | At least one result differed from the expectation. |
| `2` | Invocation, table or case error. |

The integration test runs the same executable. Additional tests cover host state across items, UTF-16 positions, skipped branches, work accounting, deeply nested data, regex translation and negative checks of the comparator.

Tested on Linux x86-64 with `rustc 1.100.1` and `cargo 1.100.1`. Once dependencies are cached, run `cargo test --offline --locked`.

</details>

<details>
<summary>Build local API documentation with illustrations</summary>

The crate includes this README in its Rust API docs. Copy the SVG files beside the generated page so its relative image links work locally.

```sh
cargo doc --locked --no-deps
cp -R assets target/doc/mors_logic/
```

Open `target/doc/mors_logic/index.html` in your browser.

</details>

## Verify the npm bindings

<details>
<summary>Build WebAssembly and check the package with Node.js 24</summary>

Run these commands from the repository root.

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
npm --prefix logic run build
npm --prefix logic test
cd logic
npm pack
```

The Node test prints the same three totals by kind and ends the table run with `Logic WASM 775/775`. [CI](https://github.com/MORS-RP/mors-logic-rs/blob/main/.github/workflows/conformance.yml) also runs generation-scope smoke tests in Bun and Deno.

</details>

<details>
<summary>Stage a release for npm</summary>

The [npm workflow](https://github.com/MORS-RP/mors-logic-rs/blob/main/.github/workflows/npm.yml) accepts a `logic-v<version>` tag matching [the binding version](https://github.com/MORS-RP/mors-logic-rs/blob/main/logic/package.json). It reuses the conformance build, skips existing versions and sends the tested archive to npm staging with provenance. The first release tag was `logic-v0.2.0`.

The repository must be public. Configure the GitHub Actions secret `NPM_TOKEN` with granular “Read and write (stage only)” access to the package and no 2FA bypass. A maintainer reviews and approves the staged version with 2FA on npmjs.com. Confirm `npm view @mors-rp/logic@0.3.0 version` before migrating [the engine](https://github.com/MORS-RP/mors-js).

</details>

## License and fixture

Code is licensed under [Apache 2.0](https://github.com/MORS-RP/mors-logic-rs/blob/main/LICENSE). The [bundled fixture](https://github.com/MORS-RP/mors-logic-rs/blob/main/tests/logic-cases.json) is a byte-for-byte copy of `tests/logic/logic-cases.json` at the pinned MORS revision. Its description dedicates the test data to CC0. Its SHA-256 is `5b566884365389ce66e5c72a1fbbdd67c6ab930fd78823a8ad700b947d2dc95e`.

Merge the walrus and the MORS wordmark come from the [official artwork](https://github.com/MORS-RP/mors/tree/main/website/src/assets). See the [MORS name and logo policy](https://github.com/MORS-RP/mors/blob/main/TRADEMARK.md).
