import bind, { Compiled, Generation, draw, portable, tag_length, equal, numeric } from './pkg/logic.js'

let pending
export function init(input) {
  return (pending ??= (async () => {
    let source = input ?? new URL('./pkg/logic_bg.wasm', import.meta.url)
    if (source instanceof URL && source.protocol === 'file:' && globalThis.process?.versions?.node) {
      const fs = await import('node:fs/promises')
      source = await fs.readFile(source)
    }
    await bind({ module_or_path: source })
  })().catch((error) => {
    pending = undefined
    throw error
  }))
}
export class Program {
  constructor(source, options = {}) {
    this.handle = new Compiled(source, JSON.stringify(options))
    Object.assign(this, JSON.parse(this.handle.info()))
  }
  free() {
    this.handle.free()
  }
}
export const compile = (source, options) => new Program(source, options)
export class Scope {
  constructor(config = {}) {
    const { call, write } = config
    if (call || write) this.host = (json) => {
      const request = JSON.parse(json)
      if ('call' in request) return JSON.stringify({ result: call?.(request.call, request.args) })
      return JSON.stringify(write?.(request) ?? null)
    }
    this.handle = new Generation(JSON.stringify({ ...config, seed: String(config.seed ?? 0) }))
  }
  run(program, includeLints = true) {
    return JSON.parse(this.handle.run(program.handle, includeLints, this.host))
  }
  lints(program) {
    return JSON.parse(this.handle.lints(program.handle))
  }
  setRoot(root, value) {
    this.handle.set(root, JSON.stringify(value))
  }
  get state() {
    return JSON.parse(this.handle.state())
  }
  free() {
    this.handle.free()
  }
}
export const splitmix64 = (seed, k) => JSON.parse(draw(String(seed), BigInt(k)))
export const equals = (a, b) => equal(JSON.stringify(a), JSON.stringify(b))
export const number = (value) => numeric(JSON.stringify(value))
export { portable, tag_length as tagLength }
