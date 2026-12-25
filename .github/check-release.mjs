import { appendFileSync, readFileSync } from 'node:fs'
import assert from 'node:assert/strict'

const read = (file) => JSON.parse(readFileSync(file, 'utf8'))
const { name, version, repository } = read('logic/package.json')
const { GITHUB_REF_NAME: tag, GITHUB_REPOSITORY: repo, GITHUB_OUTPUT: out } = process.env
assert.equal(name, '@mors-rp/logic')
assert.equal(tag, 'logic-v' + version, 'Tag must match ' + name + '@' + version)
assert.equal(repository.url, 'git+https://github.com/' + repo + '.git', 'Unexpected repository for provenance')

const response = await fetch('https://registry.npmjs.org/@mors-rp%2flogic', {
  signal: AbortSignal.timeout(30000),
})
if (!response.ok && response.status !== 404) throw Error('npm registry HTTP ' + response.status)
const exists = response.ok && Object.hasOwn((await response.json()).versions, version)
if (exists) {
  console.log(name + '@' + version + ' is already on npm. Skipping.')
} else {
  assert.equal(process.env.REPO_PRIVATE, 'false', 'Provenance requires a public repository')
  assert.equal(repository.directory, 'logic')
  assert.ok(read('tests/logic-cases.json').rows.length >= 775, 'Logic revision 2 or later required')
}
appendFileSync(out, 'stage=' + !exists + '\n')
