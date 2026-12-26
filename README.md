# MORS Logic for Rust

[![@mors-rp/logic on npm](https://img.shields.io/npm/v/@mors-rp/logic?logo=npm&logoColor=white&color=cb3837)](https://www.npmjs.com/package/@mors-rp/logic)
[![Monthly npm downloads](https://img.shields.io/npm/dm/@mors-rp/logic?color=007ec6)](https://www.npmjs.com/package/@mors-rp/logic)
[![CI on main](https://img.shields.io/github/actions/workflow/status/MORS-RP/mors-logic-rs/conformance.yml?branch=main&label=CI&logo=githubactions&logoColor=white)](https://github.com/MORS-RP/mors-logic-rs/actions/workflows/conformance.yml)

Independent implementation of the MORS Logic 0.1 draft, revision 2, with the MORS Preset §7 reference host. The crate parses templates and expressions, checks their context, and evaluates valid items in a deterministic generation scope. It includes a command-line runner for `mors.logic.cases` 0.1.

**775 of 775 rows pass in both Rust and WebAssembly** at MORS revision [63ad5bf](https://github.com/MORS-RP/mors/tree/63ad5bfc96ba04e96fca51baa3890043b6817783). [NOTES.md](NOTES.md) records the readings needed to get there, the host boundary and limits of the regex translation.

## Reproduce from a clean clone

Tested on Linux x86-64 with `rustc 1.100.1 (20ddd0171 2026-11-25)` and `cargo 1.100.1 (3acc79c0c 2026-11-05)`, edition 2024. The reference table is included. The original MORS repository is unnecessary.

```sh
gh repo clone MORS-RP/mors-logic-rs
cd mors-logic-rs
cargo build --locked
cargo test --locked
cargo run --locked --bin logic-table -- tests/logic-cases.json
```

The first build may fetch crates. The evaluator and runner do no networking. Once the dependencies are cached, `cargo test --offline --locked` works offline. To check a separately supplied table, run `target/debug/logic-table /absolute/path/to/logic-cases.json` after the build.

Expected summary for the bundled table

```text
expr 31/31
rng 6/6
template 738/738
total 775/775
```

The runner compares diagnostics as a multiset and trace records in order. It prints one line per failing row, including the mismatched fields. Malformed cases are reported separately and excluded from both pass and failure totals. This includes every occurrence of a duplicate id, unknown members and out-of-range input numbers. Exit status 0 means success, 1 means mismatches and 2 means an invocation, table or case error. The integration test runs the same executable. Additional tests cover host state across items, UTF-16 positions, skipped branches, work accounting, deeply nested data, regex translation and negative checks of the comparator.

## Use the library

```rust
use mors_logic::{Check, Program, Scope};
use serde_json::json;

let check = Check::default();
let template = Program::template(
    "{{#set chat.visits = chat.visits + 1}}Hello {{user}} ({{chat.visits}})",
    &check,
).unwrap();
let mut generation = Scope::new(42);
generation.set_root("user", json!("Ada"));
generation.set_root("chat", json!({"visits": 2}));

let result = generation.run(&template);
assert_eq!(result.output, "Hello Ada (3)");
assert_eq!(result.writes[0].target, "chat.visits");
assert!(result.writes[0].staged);

let expr = Program::expression("chat.visits > 2", &check).unwrap();
assert!(generation.run(&expr).value.unwrap().truthy());
```

- `Program::template` and `Program::expression` return either a reusable program or load diagnostics. `Program::parse(item_id, text, &check, is_expression)` attaches an item id. Positions refer to the unmodified source.
- `Check::default()` allows block content. Choose `Kind::Condition`, `OptionWhen`, `CaptureWhen`, `TransformWhen` or `Transform` for restricted contexts. Set `wrapper`, `chat_vars` and `choice_options` when the host supplies those declarations. An omitted declaration list disables that whitelist.
- Supply resolved JSON roots, choice metadata, declared types and any prior counters on `Scope`. Set `picks = None` for a host without a pick store. A new scope begins a new generation. Reuse the scope to share staged writes, picks, draws, iterations and work across items.
- `Scope::evaluate(item_id, text, &check, is_expression)` checks and runs a single source. It retains independent declaration warnings when load errors prevent execution.
- `Scope::lints` checks nested targets against declarations without evaluating the program. `Scope::run` includes those warnings and returns output or a raw expression value, reads, ordered writes, draws, new picks, diagnostics and the limit name, if any. Updated stores are on the scope. The caller decides when to persist staged chat state.
- `Value::output()` renders Logic text, `Value::equals()` applies Logic equality and `Value::json()` converts to ordinary JSON. Supply finite numbers. `parse_seed` accepts decimal and hexadecimal seed strings. `splitmix64` returns the raw word and uniform draw for an arbitrary index.

The native code uses `serde` and `serde_json` for JSON, including round-trip float parsing, plus `regex` and its parser `regex-syntax`. Large patterns that exceed the byte automaton's compilation threshold use a scalar Thompson machine sharing Unicode classes. Both matchers avoid backtracking. The library implements the Logic interpreter and the host interface exercised by the table. Full preset loading, assembly, transform substitution, persistence and host data preparation belong to the embedding application.

## Data-driven hosts and WebAssembly

For a custom host, set `Check.policy = Some(Policy { read, write, random })` per source kind before compiling. This replaces the Preset root and randomness grants. Readable roots and writable roots are independent. Each writable root has `Writable { staged, strict, types }`. With `strict` enabled, the top-level name must occur in `types`. Set `staged` to mark persistent writes in the result. A policy is frozen into the compiled program. Populate the granted values with `Scope::set_root`, provide choice metadata in `Scope.choices`, and pass a fresh scope per generation. For S0, set `ignore_chat = true` and `picks = None`.

A limit rolls back the item's writes and new picks. Consumed draws, iterations and work still count. `Evaluation.read_positions` aligns with the raw reads, and `Evaluation.read_picks` identifies held keys by read index. The native runner and WASM binding both use `Evaluation::read_records()` (Logic §4). It groups reads by source position, evaluated path or held pick key, and JSON value. Records follow first completion order and omit `count` for a single occurrence. The WASM interface ships in [@mors-rp/logic](logic/README.md) and the [TypeScript engine](https://github.com/MORS-RP/mors-js) consumes that same interpreter. Building the native crate needs neither Node nor a WASM toolchain.

## Install the npm bindings

```sh
npm install @mors-rp/logic@0.3.0
```

See the [JS API](logic/README.md) for a working example and the revision 2 migration note on optional read counts. The npm package version and the MORS specification version are independent.

The 0.3.0 bindings also expose parsed access paths, host function grants and synchronous write validation.
For native hosts, `Check.functions` gives the granted arities and `Scope::run_hosted` accepts a JSON request handler.
It receives a call with `call` and `args` (return `{"result": value}`) or a write as described in the [JS API](logic/README.md#host-extensions-in-030).
Use `..Default::default()` for unused fields of a Rust `Check` literal. The original host and its 775 cases use no extensions.

## Verify the npm bindings

The native and WebAssembly CI jobs both run the same fixture in this repository. For a local build with Node 24, use

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
npm --prefix logic run build
npm --prefix logic test
cd logic
npm pack
```

The Node test prints the same three totals by kind and ends the table run with `Logic WASM 775/775`. CI also runs generation-scope smoke tests in Bun and Deno. The [npm workflow](.github/workflows/npm.yml) accepts a tag of the form `logic-v<version>` matching `logic/package.json`. It reuses the conformance build, skips existing versions and sends the tested archive to npm staging with provenance. The first release tag is `logic-v0.2.0`.

Before tagging, make the repository public and configure the GitHub Actions secret `NPM_TOKEN` with granular “Read and write (stage only)” access to the package and no 2FA bypass. A maintainer reviews and approves the staged version with 2FA on npmjs.com. Confirm `npm view @mors-rp/logic@0.3.0 version` before migrating [the engine](https://github.com/MORS-RP/mors-js).

## License and fixture

Code is licensed under [Apache-2.0](LICENSE). [The bundled fixture](tests/logic-cases.json) is a byte-for-byte copy of `tests/logic/logic-cases.json` at the revision above. Its own description dedicates the test data to CC0. Its SHA-256 is `5b566884365389ce66e5c72a1fbbdd67c6ab930fd78823a8ad700b947d2dc95e`.
