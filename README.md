# MORS Logic for Rust

Independent implementation of the MORS Logic 0.1 draft with the MORS Preset §7 reference host. The crate parses templates and expressions, checks their context, and evaluates valid items in a deterministic generation scope. It includes a command-line runner for `mors.logic.cases` 0.1.

**646 of 646 rows pass** at MORS revision [00728ea](https://github.com/MORS-RP/mors/tree/00728ea70133fa8633fd19f0fa3b3e8f149058de). [NOTES.md](NOTES.md) records the readings needed to get there, the host boundary and limits of the regex translation.

## Reproduce from a clean clone

Tested on Linux x86-64 with `rustc 1.100.1 (20ddd0171 2026-11-25)` and `cargo 1.100.1 (3acc79c0c 2026-11-05)`, edition 2024. The clone requires an authenticated GitHub CLI account with read access to this private repository. The original MORS repository is unnecessary.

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
expr 27/27
rng 6/6
template 613/613
total 646/646
```

The runner prints one line per failing row, including the mismatched fields. Its exit status is 0 for a passing table, 1 for row failures and 2 for an invocation or table-level error. The integration test runs the same executable. Additional tests cover host state across items, UTF-16 positions, skipped branches, work accounting, deeply nested data, regex translation and negative checks of the comparator.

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
- `Scope::lints` checks nested targets against declarations without evaluating the program. `Scope::run` includes those warnings and returns output or a raw expression value, reads, ordered writes, draws, new picks, diagnostics and the limit name, if any. Updated stores are on the scope. The caller decides when to persist staged chat state.
- `Value::output()` renders Logic text, `Value::equals()` applies Logic equality and `Value::json()` converts to ordinary JSON. Supply finite numbers. `parse_seed` accepts decimal and hexadecimal seed strings. `splitmix64` returns the raw word and uniform draw for an arbitrary index.

The only direct dependencies are Rust `regex` and `serde_json` with round-trip float parsing. The library implements the Logic interpreter and the host interface exercised by the table. Full preset loading, assembly, transform substitution, persistence and host data preparation belong to the embedding application.

## License and fixture

Code is licensed under [Apache-2.0](LICENSE). [The bundled fixture](tests/logic-cases.json) is a byte-for-byte copy of `tests/logic/logic-cases.json` at the revision above. Its own description dedicates the test data to CC0. Its SHA-256 is `4d49a2439af7f1b1e1655d20fcc4d19016b0a910fb5eb4d82324a6d495ac7eb3`.
