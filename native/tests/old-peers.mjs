// The desktop and the phone app from before the Rust version. People who have
// not updated still connect with them, so the paired tests talk to both. Git
// history has their source. The first run bundles it and later runs reuse that.
import { execFileSync } from 'node:child_process'
import { existsSync } from 'node:fs'
import { mkdir, mkdtemp, rename, rm, writeFile } from 'node:fs/promises'
import path from 'node:path'
import { pathToFileURL } from 'node:url'

// The last commit with both apps.
const commit = '67b3c08d0bf302d68001daef4fb05dea792489ae'
const checkout = path.resolve(import.meta.dirname, '../..')
const builds = path.join(checkout, 'test/.build')
const ready = path.join(builds, 'old-peers-' + commit.slice(0, 12))

function git(...args) {
  return execFileSync('git', args, { cwd: checkout, windowsHide: true, maxBuffer: 64 * 1024 * 1024, stdio: ['ignore', 'pipe', 'ignore'] })
}

function sources() {
  try {
    git('cat-file', '-e', commit + '^{commit}')
  } catch {
    throw new Error(`This test talks to the last desktop and phone app from before the Rust version. Their source is in commit ${commit}, and this checkout does not have that commit. Run "git fetch origin ${commit}" in ${checkout} and start the test again.`)
  }
  return git('archive', '--format=tar', commit, '--', 'src/main', 'src/shared', 'mobile/device-core',
    'test/electron.mjs', 'test/phone-connection-events.mjs')
}

async function bundle(folder) {
  const archive = sources()
  console.error('Bundling the earlier desktop and phone app for this test. This happens once.')
  const { build } = await import('rolldown')
  const at = name => path.join(folder, 'source', name)
  await mkdir(at('.'))
  execFileSync('tar', ['-xf', '-'], { cwd: at('.'), input: archive, windowsHide: true })
  await writeFile(at('desktop.ts'), `
export { Reach } from './src/main/reach/reach'
export { StudioAccount } from './src/main/reach/studio-account'
export { Book } from './src/main/reach/book'
export { deviceId, issuePass, publicKeys } from './src/main/reach/crypto'
export { issueRelayPass } from './src/shared/cloudflare-client'
`)
  const shared = { platform: 'node', tsconfig: false, external: ['ws'], logLevel: 'warn' }
  await build([{
    ...shared,
    input: at('desktop.ts'),
    output: { file: path.join(folder, 'desktop.mjs'), format: 'esm' },
    resolve: { alias: { '@shared': at('src/shared'), electron: at('test/electron.mjs') } }
  }, {
    // A phone has no Node. Its app brought these parts along.
    ...shared,
    input: at('mobile/device-core/reach.ts'),
    output: { file: path.join(folder, 'phone.mjs'), format: 'esm' },
    resolve: { alias: {
      '@shared': at('src/shared'),
      'node:crypto': at('mobile/device-core/native-crypto.mjs'),
      './connection-events.mjs': at('test/phone-connection-events.mjs')
    } },
    transform: { inject: { Buffer: [at('mobile/device-core/bytes.mjs'), 'Bytes'] } }
  }])
  await rm(at('.'), { recursive: true })
}

if (!existsSync(ready)) {
  await mkdir(builds, { recursive: true })
  // Only a finished folder gets the name that the next run looks for.
  const pending = await mkdtemp(path.join(builds, '.old-peers-'))
  try {
    await bundle(pending)
    await rename(pending, ready).catch(error => {
      // Another test finished the same folder first.
      if (!existsSync(ready)) throw error
    })
  } finally {
    await rm(pending, { recursive: true, force: true })
  }
}

const load = name => import(pathToFileURL(path.join(ready, name)).href)
const [desktop, phone] = await Promise.all([load('desktop.mjs'), load('phone.mjs')])
export const { Reach, StudioAccount, Book, deviceId, issuePass, issueRelayPass, publicKeys } = desktop
export const PhoneReach = phone.Reach
