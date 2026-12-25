// Run the reference-host fixture through the actual packaged JS interface.
import { readFileSync } from 'node:fs'
import { isDeepStrictEqual as same } from 'node:util'
import assert from 'node:assert/strict'
import { init, compile, Scope, splitmix64 } from '../index.js'

const table = JSON.parse(readFileSync(new URL('../../tests/logic-cases.json', import.meta.url)))
await init()

function expand(value) {
  if (Array.isArray(value)) return value.map(expand)
  if (value === null || typeof value !== 'object') return value
  if (Object.keys(value).length === 1) {
    if ('$range' in value) return Array.from({ length: value.$range }, (_, i) => i)
    if ('$repeat' in value) return value.$repeat[0].repeat(value.$repeat[1])
  }
  return Object.fromEntries(Object.entries(value).map(([k, v]) => [k, expand(v)]))
}

function fields(expected, actual) {
  return Object.entries(expected).every(([k, v]) => same(v, actual?.[k]))
}

// Positions are partial. Match diagnostics one to one, even when a less
// specific expectation could take another expectation's only possible match.
function diagnostics(expected, actual) {
  const owner = new Map()
  function assign(want, seen) {
    for (const got of actual) {
      if (seen.has(got) || got.code !== want.code || got.data?.limit !== want.data?.limit) continue
      if (!fields(want.pos ?? {}, got.pos)) continue
      seen.add(got)
      if (!owner.has(got) || assign(owner.get(got), seen)) {
        owner.set(got, want)
        return true
      }
    }
    return false
  }
  return expected.length === actual.length && expected.every((w) => assign(w, new Set()))
}

function check(row) {
  const seed = row.seed ?? table.defaults.seed
  if (row.kind === 'rng') {
    const draw = splitmix64(seed, row.k)
    assert.ok(fields(row.expect, draw), 'SplitMix64')
    return
  }
  const {
    draws_before: draws,
    loops_before: loops,
    chatTypes,
    turnTypes,
    picks,
    choices,
    ...roots
  } = expand(row.inputs ?? {})
  const program = compile(row.template, {
    kind: row.kind === 'expr' ? 'condition' : 'template',
    ...row.check,
  })
  const scope = new Scope({
    roots: { ...table.defaults.roots, ...roots },
    seed,
    draws,
    loops,
    chatTypes,
    turnTypes,
    picks,
    choices,
  })
  try {
    const result = scope.run(program)
    const state = scope.state
    assert.deepEqual(result.missingChoices, [])
    const actual = {
      ...result,
      draws: typeof row.expect.draws === 'number' ? result.draws.length : result.draws,
      run_draws: state.draws,
      output_length: Buffer.byteLength(result.output),
      chat_after: state.roots.chat,
      turn_after: state.roots.turn,
      picks_after: state.picks,
    }
    for (const [k, want] of Object.entries({ diagnostics: [], ...row.expect })) {
      const got = actual[k]
      if (k === 'diagnostics') assert.ok(diagnostics(want, got), k)
      else if (['draws', 'writes', 'reads', 'picks'].includes(k) && Array.isArray(want)) {
        assert.equal(got.length, want.length, k)
        want.forEach((v, i) => {
          const record = k === 'reads' ? { count: 1, ...got[i] } : got[i]
          assert.ok(fields(v, record), k + '[' + i + ']')
        })
      } else assert.deepEqual(got, want, k)
    }
  } finally {
    program.free()
    scope.free()
  }
}

assert.equal(table.format, 'mors.logic.cases')
assert.equal(table.version, '0.1')
assert.ok(table.rows.length > 0)
const ids = new Set()
const counts = new Map()
let passed = 0
for (const row of table.rows) {
  assert.ok(row.expect && row.id && !ids.has(row.id), 'Malformed or duplicate row ' + row.id)
  ids.add(row.id)
  const kind = row.kind ?? 'template'
  if (!counts.has(kind)) counts.set(kind, { passed: 0, total: 0 })
  const count = counts.get(kind)
  count.total++
  try {
    check(row)
    count.passed++
    passed++
  } catch (error) {
    console.error('FAIL', row.id, String(error).replaceAll('\n', ' '))
    process.exitCode = 1
  }
}
for (const kind of [...counts.keys()].sort()) {
  const count = counts.get(kind)
  console.log(kind, count.passed + '/' + count.total)
}
console.log('Logic WASM', passed + '/' + table.rows.length)
