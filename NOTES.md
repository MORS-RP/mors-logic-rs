# Logic 0.3.0 · preview-2026-12

The [preview pin](https://github.com/MORS-RP/mors/tree/63ad5bfc96ba04e96fca51baa3890043b6817783) retains the byte-identical revision 2 table. All 775 cases pass in Rust and in Node via WASM. The runtime tests pass in Node and Bun. The local release build produced a 1,863,093-byte WASM module and a 549,404-byte npm tarball (1,901,852 bytes unpacked).

Hosts can register fixed-arity functions, review literal arguments and paths, and decide each staged write synchronously. A template sees the conformed value immediately while the trace preserves the requested value for replay. The interpreter retains ownership of parsing, evaluation, type diagnostics, limits and rollback. Existing callers need no configuration changes. The State and Lore policies and their conformance results belong to the Engine repository. The original revision 2 report follows.

# Revision 2

**775/775 passed in Rust and 775/775 through the WebAssembly package.** Both runs include all 54 additions. There were zero mismatches, skips, case errors or disputed expectations.

| Kind | Revision 1 | Added | Native Rust | Node + WASM |
| --- | ---: | ---: | ---: | ---: |
| Template | 685 | 53 | 738/738 | 738/738 |
| Expression | 30 | 1 | 31/31 | 31/31 |
| Raw RNG | 6 | 0 | 6/6 | 6/6 |
| **Total** | **721** | **54** | **775/775** | **775/775** |

The source is [MORS e9c533a](https://github.com/MORS-RP/mors/tree/e9c533ae2c34d12c1bcf7dc7119285879693174a). [The fixture](tests/logic-cases.json) matches Git blob `78fdd944c657db1f0bc60614c2e4fcaa29d4a90c` byte for byte. Its first 721 decoded rows match revision 1. The runner uses ids only for identification and duplicate detection. See the [reproduction commands](README.md) and the [revision 1 report](https://github.com/MORS-RP/mors-logic-rs/blob/9c4aa7544acfe8b5172a42ae606153bb6f215e39/NOTES.md).

## Was Logic §4 enough for reads?

**Yes.** I used Logic revision 2, the Logic section of FORMAT, the table and Preset §7 for the host cross-check. I did not consult Trace 0.3 or another MORS implementation. This was an update of the existing Rust interpreter and its WASM binding. The binding already tracked positions. The new text independently specifies the behavior needed for all 16 rows with read expectations.

- §4 defines the chain boundary. In `(global.m).k` the record holds the entire map at `global.m`. For `global.m[opt.k]` the key read completes first. The outer path uses the evaluated key in canonical JSON, including quotes for strings, signs for negative indices and the literal `null`.
- The first character of the root or held call anchors the position. I used the UTF-16 convention in Logic §10 and canonical spelling from §8. Loop locals and implicit host lookups produce no reads. An answered pick follows its argument reads. A new pick produces a draw and a stored value.
- At each position, the path or held key and the JSON value determine identity. For the values `1, 2, 1` there are two records, the first with `count: 2`. The string `"1"` is distinct from the number `1`. A single occurrence omits `count`. The runner accepts an explicit expected count of one.

The table exercises identity through record order, lengths and counts. It does not assert exact read coordinates or check that singleton counts are absent. Supplementary Rust and JS tests verify these details, including a non-BMP character before a read. Rust also tests canonical list and map keys, signed zero, changing value types, and a custom root called `picks`.

## Changes since revision 1

The previous native runner passed 768/775. These were the seven mismatches on the unchanged revision 2 data.

| Rows | Resolution |
| --- | --- |
| `reads.same_chain_two_places`, `reads.held_pick_twice` | Keep different source positions distinct. The runner and the binding now share one implementation of §4. |
| `reads.loop_value_returns` | Group a returning value with its first occurrence even after intervening writes. |
| `reads.null_key` | Render every evaluated index as canonical JSON. The text output of null is empty, while its key spelling is `[null]`. |
| `reads.parenthesised_chain` | Finish the read before evaluating any suffix outside the parentheses. |
| `parse.dot_after_number_spaced` | Check token adjacency before using the end-of-input rule (§3). |
| `cond.transform_output_deep_value` | Bound the rendered tag text. Reading and emitting a deep host value builds no container (§10 and FORMAT, Kinds). |

Additional checks cover both lazy paths of `default` as function results, invalid targets containing a quote, and declaration lints alongside a rejected write in a custom policy. The native CLI checks the closed member sets, flags every occurrence of duplicate ids and decodes each row separately. A number beyond the double range is a case error for its own row. The CLI test mixes these errors with passes and an intentional mismatch to check the totals and exit status.

## Remaining editorial questions

None prevents running this table. The choice, property-name, warning propagation, rollback and read rules now resolve the corresponding revision 1 questions.

| Text | Reading used and suggested clarification |
| --- | --- |
| Logic §6, `round(1.7976931348623157e308, -308)`, and §3, `number = digit { digit } [ "." digit { digit } ]` | The example uses exponent notation outside the grammar. Treat it as a mathematical illustration. The executable form in `fn.round_result_not_finite` supplies the double via `global.n`. Use that form in §6. |
| Logic §10, “they report every error they find”, and the revision 2 changelog, “still reports the load-time lints of its tags” | The changelog attributes the lint requirement to §10, whose load-error paragraph only explicitly discusses errors. FORMAT and Preset §7.1 settle `set.lint_with_parse_error`. Repeat the general rule in §10 for other hosts. |
| Logic §2, “whatever characters it holds” and “not inside a string literal” | Quoting is unavailable in targets. A stray quote in `{{#set turn.x' = 1}}` is part of the bad target here. A scanner tracking quotes everywhere could report an unterminated tag and consume the next one. The new invalid-target rows cover punctuation, brackets and non-ASCII characters. A stray quote would distinguish these scanners. |
| Logic §3, “unless only whitespace follows it” | Apply the adjacent final-dot rule to any number token, including `1.5.`. If the exception is intended only for an integer part followed by its first dot, say so. `parse.dot_after_number_spaced` covers the gap before a dot. No row covers a second terminal dot. |
| Logic §10, “any value a template builds” and “every list literal” | The implementation bounds a string literal on evaluation too. The explicit list of bounded constructs mentions only list literals. A literal longer than 1 MiB used directly in `len` would distinguish these readings. The existing large-string rows use host inputs. |
| FORMAT, Kinds, “bounds the text of each tag”, and Preset §7.8, “the `output` limit counts per block” | The fixture presents a replacement as one template. This interpreter checks `size` per tag and `output` on the combined template text. `limit.transform_tag_size` settles one oversized tag. Two individually small tags exceeding 1 MiB together would clarify whether the aggregate output limit applies in this context. |

## Matcher and verification scope

The implementation checks the original pattern before translating the supported ECMAScript `u` syntax. It uses Rust's regex automata and a scalar Thompson machine for large repetitions. The [earlier translation notes](https://github.com/MORS-RP/mors-logic-rs/blob/9c4aa7544acfe8b5172a42ae606153bb6f215e39/NOTES.md#matcher-implementation-and-verification) still apply. The corrected script examples, `Extended_Pictographic`, case checks and same-spelling complement rule all pass. Unicode data and loose alias handling in the underlying regex engine remain potential sources of differences outside this table.

The native tests include the CLI, library, comparator and documentation example. The JS test uses the built package through its public interface. Node runs the whole table. Node, Bun and Deno also exercise persistent scopes and positioned read records. The package and native runner share the interpreter, so the two totals measure binding parity.
