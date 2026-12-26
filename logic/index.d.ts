export type Json = null | boolean | number | string | Json[] | { [key: string]: Json }
export type Types = Record<string, 'text' | 'number' | 'bool' | 'list' | 'map' | 'any'>
export type Kind =
  'template' | 'condition' | 'option_when' | 'capture_when' | 'transform_when' | 'transform'
export interface Check {
  item?: string
  kind?: Kind
  functions?: Record<string, number>
  expression?: boolean
  wrapper?: boolean
  chatVars?: string[]
  choiceOptions?: string[]
  policy?: {
    read: string[]
    write?: Record<string, { staged?: boolean; strict?: boolean; types?: Types }>
    random?: boolean
  }
}
export interface Diagnostic {
  item: string
  code: string
  pos: { line: number; col: number; offset: number }
  data?: { limit: string }
}
export type Access = (
  | { root: string; keys: (string | null)[] }
  | { target: string }
  | { call: string; literal: string | null }
) & { pos: Diagnostic['pos'] }
export interface Configuration {
  call?: (name: string, args: Json[]) => Json | undefined
  write?: (request: { target: string; current: Json; value: Json; pos: Diagnostic['pos'] }) =>
    { stored: Json } | { skip: true } | { reject: true } | { error: 'type' | 'size' } | undefined
  seed?: string | bigint
  roots?: Record<string, Json>
  picks?: Record<string, Json> | null
  choices?: Record<
    string,
    { choices: { value: Json; label: string; text?: string }[]; separator?: string }
  >
  chatTypes?: Types
  turnTypes?: Types
  ignoreChat?: boolean
  draws?: number
  loops?: number
  work?: number
}
export interface Evaluation {
  output: string
  value?: Json
  truthy?: boolean
  unsupported: boolean
  limit?: string
  missingChoices: string[]
  reads: { pos: Diagnostic['pos']; path?: string; pick?: string; count?: number; value: Json }[]
  draws: { pos: Diagnostic['pos']; index: number; fn: string; result: Json; u: number }[]
  writes: { pos: Diagnostic['pos']; target: string; value: Json; staged: boolean }[]
  picks: { key: string; value: Json }[]
  diagnostics: Diagnostic[]
}
export function init(input?: URL | Response | BufferSource | WebAssembly.Module): Promise<void>
export class Program {
  constructor(source: string, options?: Check)
  readonly access: Access[]
  readonly state: boolean
  readonly logic: boolean
  readonly comparisons: { key: string; pos: Diagnostic['pos'] }[]
  readonly diagnostics: Diagnostic[]
  readonly options: string[]
  free(): void
}
export function compile(source: string, options?: Check): Program
export class Scope {
  constructor(config?: Configuration)
  run(program: Program, includeLints?: boolean): Evaluation
  lints(program: Program): Diagnostic[]
  setRoot(root: string, value: Json): void
  readonly state: Required<Pick<Configuration, 'roots' | 'picks' | 'draws' | 'work' | 'loops'>>
  free(): void
}
export function splitmix64(seed: string | bigint, k: number | bigint): { x: string; u: number }
export function portable(pattern: string): boolean
export function tagLength(source: string): number | undefined
export function equals(a: Json, b: Json): boolean
export function number(value: Json): number | undefined
