# Revision 1 — independent implementation report

## Result

**721/721 passed**, including all 75 additions. No failed rows, skipped rows, case errors or disputed expectations. The [first-draft report](https://github.com/MORS-RP/mors-logic-rs/blob/4b408f805b07fda62833ac7b4b63805e98fe1f6e/NOTES.md) is preserved in Git. Its open readings are historical.

| Kind | Original | Added | Passed | Failed |
| --- | ---: | ---: | ---: | ---: |
| Template | 613 | 72 | 685/685 | 0 |
| Expression | 27 | 3 | 30/30 | 0 |
| Raw RNG | 6 | 0 | 6/6 | 0 |
| **Total** | **646** | **75** | **721/721** | **0** |

The source is [MORS f6e1c43401cc07295e6310c8712f84d085465817](https://github.com/MORS-RP/mors/tree/f6e1c43401cc07295e6310c8712f84d085465817). The fixture's Git blob id is `e1216ddc45feff71e87f75376533502d5144be59`. I checked the first 646 decoded rows against the previous fixture and verified the complete file against GitHub's blob id. This mattered because the initial CLI text transfer displayed control characters as caret sequences. The committed bytes come from the base64 GitHub contents response. There is no preprocessing of the reference file or dispatch by row id.

## Can the table stand alone?

**Yes for running these 721 rows without any Preset section outside §7.** I used Logic revision 1, the Logic-table section of FORMAT, the JSON fixture and the requested Preset §7 cross-check. I did not consult MORS Trace, other Preset sections or another MORS implementation. This was an update of the original independent Rust engine, so the prior implementation already embodied choices from the first experiment.

FORMAT now gives the six contexts, root overlay, empty-map defaults, declarations, host functions, staged state, rollback, record shapes and comparisons needed here. In particular, it states the transform replacement rules directly. Preset §7 agrees on the host behavior checked by this table. Its defaults for a full generation, such as `gen.group`, must not be injected into the fixture.

**One qualification concerns reads.** Logic §12 calls the fixture “complete” but both §12 and FORMAT also cite “the read records of MORS Trace 0.3 §2.5”. The four rows are sufficient examples for the current expectations. A new implementation could not derive a complete read recorder from the two documents alone. One rule below came specifically from a row's note.

## What changed in the engine

The unchanged first implementation passed 715/721 on the verified file. These six cases account for the difference.

| Row | Previous behavior | Revision 1 behavior |
| --- | --- | --- |
| `parse.set_name_too_long` | Only key segments had a length bound. | Reject a 65-character variable name at the start of the target (§2). |
| `parse.each_name_not_a_name` | Reported column 9 at the digit. | Report column 8 just after `#each` and retain the block for recovery (§10). |
| `limit.depth_built_value` | Allowed arbitrarily deep data built by a shallow loop. | Count list and map levels independently of syntax. Level 65 stops evaluation and rolls back state (§10). |
| `cond.transform_control_tag` | Executed the conditional. | Reject the opener and closer separately at their opening braces (FORMAT, Kinds). |
| `cond.transform_tilde_trims_nothing` | Trimmed the spaces. | Accept the tildes and preserve both gaps (FORMAT, Kinds). |
| `reads.choice_lookup_not_a_read` | Logged an implicit read of `opt.muses`. | Omit internal choice lookups, keeping explicit reads in arguments (row note). |

The runner now compares diagnostics as a multiset with multiplicity and partial positions. A broad expectation cannot consume the only match for a more specific one. Trace arrays retain order and compare only the listed fields on each record. Nested JSON values require exact key sets and types, with numeric equality by value. Omitted diagnostics require zero warnings and errors. Invalid cases produce a separate report and exit status 2. They contribute to neither pass nor failure totals.

## Remaining questions for the editors

These are the places where a second engine could still make a different observable choice. Quotes refer to Logic unless labelled otherwise. “No row” means no distinguishing case in this revision.

| Section and short quote | Reading used here and what remains open | Evidence or proposed discriminator |
| --- | --- | --- |
| §7 “those ECMAScript defines, case-sensitive” and “`\p{Greek}`, not `\p{greek}`” | The positive example conflicts with the ECMAScript rule. A script needs a property name. Accept `\p{Script=Greek}` and reject the bare script. Use `\p{Script=Greek}` versus `\p{Script=greek}` in the example. | No row. The Rust tests include script spelling, a bare script and invalid case. |
| §7 “no syntax newer than ES2018” and “no minimum Unicode version” | Treat new data as distinct from new grammar. Accept supported property names in the translator's vocabulary, including `Extended_Pictographic`. L-Q1 explicitly leaves the cutoff open. An ES2018-only property list can disagree. | No row for post-2018 names. `fn.matches_escapes` and `fn.matches_negated_property_implicit_u` use stable properties. |
| §7 “a set made of a class escape and its complement” | Count a two-escape set with matching property spelling in either order. The text does not say whether aliases for the same property should count as complements. | No row. Try `[\p{L}\P{Letter}]+.*` alongside `[\p{L}\P{L}]+.*`. |
| FORMAT, reads, “in its order” and “`value` and `count`” | Record a path after its computed keys. Group equal snapshots at a path in first-read order until its value changes. Use `pick` for a held pick and bracketed JSON strings for string indexes. Omit loop locals and implicit choice metadata lookups. The count, path spelling, grouping after writes and exclusions are not fully described. | `reads.logged`, `reads.untaken_not_logged`, `reads.computed_key_first`, `reads.choice_lookup_not_a_read`. Only the last row's note states the choice exclusion. Add repeated reads around a write, a quoted key and a held pick with a count. |
| §5 “directly or in parentheses” and “Outside arithmetic … an ordinary `null`” | Carry the warning through arithmetic and parentheses only. Clear it across a ternary, a successful lazy fallback and a silent subsequent access on null. These constructs can return the same null without issuing a warning themselves. | `arith.chain_through_parens`, `arith.failed_argument_warns_again`. No row for `(true ? 1/0 : 1) + 1` or `default(null,1/0) + 1`. Each produces two warnings here. |
| §10 “a template builds” versus “builds or stores in a variable” | Treat a complete updated variable as constructed for both depth and size, including after a key write. An unmodified host value read for output is subject to the output budget. It is less clear whether assigning an already deep host value without building another container should trigger depth. | `limit.depth_built_value`, `limit.size_stored_value`. No row for copying a host list of depth 65 or growing a map through a key write. |
| §10 “the one reached first in evaluation order” and “every `~` the length it builds” | Check container depth before rendering its size, and guard concatenation size before charging the result's UTF-16 length. The order of checks within a single operation and the unit for concatenation can affect ties. | `limit.work_far` is deliberately far from the boundary. No row crosses two bounds in one construction. |
| §10 “each unknown root or function, wrong arity, and read or call the item may not make” | Diagnose a callee before its arguments, arity after the close, and report a forbidden call and wrong arity independently. The text does not explicitly settle two violations at the same name. Preserve independent static lints even when a different tag fails to parse. | `parse.arity_and_unknown_root`, `parse.syntax_error_hides_later_names`. No row for `roll()` in a condition or for a type lint alongside a parse error. |
| FORMAT, declarations, “A write whose value does not fit … warns” and “warns at load” | On a key path into a scalar declaration, issue one static lint. If the stored value is null and a map is created, do not add a second declaration warning. An actual non-map obstruction still warrants a runtime warning. The two warning rules overlap unless direct and path writes are distinguished. | `set.lint_key_into_scalar` resolves the null case. `set.lint_key_into_scalar_untaken` confirms the static timing. Add a declared scalar containing a number. |
| FORMAT, transform, “a `~` is accepted and trims nothing” | Preserve replacement text around comments too, including a comment-only line. §2 normally removes standalone comment lines independently of tildes. State explicitly whether the standalone pass runs in replacements. | `cond.transform_tilde_trims_nothing` only covers inline output. No row for a standalone comment. |
| FORMAT, choice options, “the choice whose value equals” | If several declarations compare equal under §5, take the first matching label. For text, include each selected declaration once in declaration order. The fixture does not require distinct values under Logic equality. | `fn.choice_label_numeric_value` establishes coercion. No row has both `1` and `"01"` as alternatives. |
| §6 “rounds half away from zero on the exact binary value” | A finite input can round beyond the largest finite double for negative digits. Return null and warn as for arithmetic overflow. The explicit nonfinite rule in §5 covers arithmetic, while §6 does not specify this result. | `fn.round_extreme_digits` tests large digit counts. No row for `round(global.n, -308)` with `global.n` near `1.79e308`. |
| FORMAT “a row that breaks a rule … is a case error” | The runner flags later occurrences of a duplicate id, malformed inputs and incompatible expectations. The format does not give a closed schema or say whether the first duplicate is also invalid. Unknown annotations outside compared fields are ignored. | No malformed row in the official table. A separate CLI test checks that wrong outputs and invalid cases have different totals. |

## Matcher implementation and verification

The translator checks the original atoms, group transparency, adjacency, unbounded repetition and products of braced counts before lowering. Capturing groups become noncapturing groups. Dot excludes the four ECMAScript line terminators. Word and digit classes and word boundaries use ASCII, whitespace uses the ECMAScript set, empty classes match nothing and negated empty classes match every scalar. Literal class characters are escaped to avoid Rust class operators. Unicode escapes combine surrogate pairs, and isolated surrogates match no scalar. Literal patterns are validated at load. A parenthesized literal is computed.

Both matchers avoid backtracking. The `regex` compiler's size threshold selects a representation. When its byte automaton would be too large, a scalar Thompson machine uses the same translated expression parsed by `regex-syntax`, sharing each Unicode class across repetitions. No permitted pattern is rejected solely for crossing that threshold. The supplementary test forces this path with 1,000 repetitions of four Unicode classes. Unicode property alias coverage and normalization still depend partly on the locked Rust engine. Passing this table establishes no exhaustive equivalence for all ECMAScript patterns.

The [README](README.md) contains the reproduction commands. Supplementary tests exercise the multiset comparator, invalid inputs, a 64-level variable and its first excessive write, rollback, lints on invalid items, nested failures, independent transform tags and both regex representations. The fixture is never rewritten by the runner.
