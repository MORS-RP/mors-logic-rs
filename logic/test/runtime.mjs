import { init, compile, Scope } from '../index.js'
await init()
const p = compile('{{#set world.counter = world.counter + 1}}{{world.counter}}', {
  policy: {
    read: ['world'],
    write: { world: { staged: true, strict: true, types: { counter: 'number' } } },
    random: false,
  },
})
const s = new Scope({ roots: { world: { counter: 0 } } })
if (s.run(p).output !== '1' || s.run(p).output !== '2') throw Error('scope did not persist')
p.free()
s.free()
console.log('WASM scope passed')

const source = "😀{{(global.m).k}}{{#each i in [1,2]}}{{pick(global.l,'k')}}{{/each}}"
const readsProgram = compile(source)
const readsScope = new Scope({ roots: { global: { m: { k: 3 }, l: [1] } }, picks: { k: 1 } })
try {
  const { reads, output } = readsScope.run(readsProgram)
  if (output !== '😀311' || reads.length !== 3) throw Error('unexpected read result')
  const [map, list, pick] = reads
  if (map.path !== 'global.m' || map.value.k !== 3 || 'count' in map) throw Error('grouped chain')
  if (list.path !== 'global.l' || list.count !== 2) throw Error('pick arguments')
  if (pick.pick !== 'k' || pick.count !== 2 || 'path' in pick) throw Error('held pick')
  for (const [read, token] of [[map, 'global.m'], [list, 'global.l'], [pick, 'pick(']]) {
    const offset = source.indexOf(token)
    if (read.pos.offset !== offset || read.pos.line !== 1 || read.pos.col !== offset + 1) {
      throw Error('incorrect UTF-16 position for ' + token)
    }
  }
} finally {
  readsProgram.free()
  readsScope.free()
}
console.log('WASM read records passed')

// A host grants a function at compile time. No document can supply code.
const check = {
  functions: { state_rank: 2 },
  policy: { read: ['state'], write: { state: { staged: true } } },
}
for (const opts of [{}, check]) {
  const invalid = compile(opts.policy ? "{{state_rank('x')}}" : "{{state_rank('x', 1)}}", opts)
  if (invalid.diagnostics[0]?.code !== 'logic.parse') throw Error('function must be granted with exact arity')
  invalid.free()
}
const hosted = compile(
  "{{#set state.sea.tide = 12}}{{state_rank('state.sea.tide', state.sea.tide)}}" +
  "{{#set state.sea.tide = 'bad'}}{{#set state.sea.tide = 4}}{{state.sea['tide']}}",
  check,
)
const generation = new Scope({
  roots: { state: { sea: { tide: 1 } } },
  call(name, [path, value]) {
    if (name === 'state_rank' && path === 'state.sea.tide') return value + 1
  },
  write({ current, value }) {
    if (typeof value !== 'number') return { error: 'type' }
    if (value === 4) return { skip: true }
    return { stored: { ...current, tide: Math.min(7, value) } }
  },
})
try {
  const result = generation.run(hosted)
  if (hosted.diagnostics.length || !hosted.access.some(a => a.literal === 'state.sea.tide') ||
      !hosted.access.some(a => a.root === 'state' && a.keys.join('.') === 'sea.tide'))
    throw Error('missing access information')
  if (result.output !== '87' || result.writes.length !== 2 || result.writes[0].value !== 12 ||
      result.writes[1].value !== 4 || result.diagnostics.length !== 1 ||
      result.diagnostics[0].code !== 'logic.type' || generation.state.roots.state.sea.tide !== 7)
    throw Error('host write and replay contract: ' + JSON.stringify(result))
} finally {
  hosted.free()
  generation.free()
}
console.log('WASM host functions, access metadata and staged writes passed')
