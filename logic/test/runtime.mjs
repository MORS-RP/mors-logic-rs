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
