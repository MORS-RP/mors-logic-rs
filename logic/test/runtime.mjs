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
