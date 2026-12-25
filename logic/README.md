# @mors-rp/logic

ESM bindings for the Rust implementation of MORS Logic 0.1 revision 2. Apache-2.0.

## Install

```sh
npm install @mors-rp/logic@0.2.0
```

This package implements [MORS Logic 0.1 revision 2](https://github.com/MORS-RP/mors/tree/e9c533ae2c34d12c1bcf7dc7119285879693174a) at commit `e9c533ae2c34d12c1bcf7dc7119285879693174a`. All 775 reference cases pass in both native Rust and WebAssembly (738 templates, 31 expressions, 6 RNG cases). In the 0.2.0 JS API the `count` field is optional. When upgrading from a 0.1.0 development build, use `read.count ?? 1`.

## Usage

Call `await init()` once before creating any programs or scopes. A browser loads the adjacent `pkg/logic_bg.wasm` asset over HTTP. Node, Bun and Deno can load local package files. Deno needs read permission. For a separate asset pipeline, pass a URL, a Response, bytes or a compiled WebAssembly.Module to `init`. The package exports the binary as `@mors-rp/logic/wasm`.

```js
import { init, compile, Scope } from '@mors-rp/logic'

await init()
const program = compile('{{#set world.n = world.n + 1}}{{world.n}}', {
  item: 'visits',
  policy: {
    read: ['world'],
    write: { world: { staged: true, strict: true, types: { n: 'number' } } },
    random: false,
  },
})
const scope = new Scope({ seed: '42', roots: { world: { n: 0 } } })
try {
  if (program.diagnostics.length) throw Error(JSON.stringify(program.diagnostics))
  console.log(scope.run(program).output) // 1
  console.log(scope.run(program).output) // 2
  console.log(scope.state.roots.world)   // { n: 2 }
} finally {
  scope.free()
  program.free()
}
```

Compile once per source. Without a custom policy, `kind` selects the Preset host context (`template`, `condition`, `option_when`, `capture_when`, `transform_when`, `transform`). Use `expression: true` for a bare expression with a custom template policy. `wrapper`, `chatVars` and `choiceOptions` provide declaration checks. A policy grants the listed root reads and writes independently. A strict write grant requires a declared top-level variable. Load errors retain source positions. `scope.lints(program)` checks declarations and `scope.run(program, false)` skips repeated declaration warnings.

Use one Scope per generation. Supply JSON roots, choice metadata, chat and turn declarations, a decimal or hexadecimal seed (or bigint), and prior picks. Set `picks: null` to disable the store. `setRoot` replaces a root without resetting the counters. Each result includes output, an expression value when applicable, positioned reads, writes, draws, newly held picks and diagnostics. The state getter returns JSON snapshots, including work and loop counters. A failing item rolls back its writes and picks while consumed budget and random draws stay consumed. The caller persists accepted writes. Release scopes and programs after use.

Read records follow Logic §4. Each has a `path` or held `pick` key, a snapshot of the JSON `value`, and the root or call's UTF-16 `pos`. Identical reads at one position share a record in first completion order. Use `read.count ?? 1` for the number of occurrences. Parentheses end a chain, so `(global.m).k` records `global.m` with its whole map value.

## Source build

From the Rust repository, install `wasm32-unknown-unknown` with rustup and install `wasm-bindgen-cli` version 0.2.130 with Cargo using `--locked`. Run `npm --prefix logic run build`. The wrapper and binary have no npm runtime dependencies. The release WASM is about 1.75 MiB uncompressed and 0.5 MiB compressed. Run `npm --prefix logic test` from the repository root to verify the 775 Logic cases through these bindings. The [TypeScript engine](https://github.com/MORS-RP/mors-js) also tests browser loading against its pinned dependency. See its [report](https://github.com/MORS-RP/mors-js/blob/main/NOTES.md) for exact measurements and the pinned MORS revision.
