import assert from 'node:assert/strict'
import { mkdir, readFile, writeFile } from 'node:fs/promises'
import { registerHooks } from 'node:module'
import path from 'node:path'
import { test } from 'node:test'
import electron from './electron.mjs'
import { workDir } from './helpers.mjs'

const folder = workDir('device-identity-storage')
const name = 'reach-identity.bin'
const file = path.join(folder, name)
const hook = registerHooks({
  resolve: (specifier, context, next) => next(specifier === 'electron' ? new URL('./electron.mjs', import.meta.url).href : specifier, context)
})
const { readSecret, writeSecret } = await import('../src/main/storage.ts').finally(() => hook.deregister())

test('desktop identity is created only if the file is missing', async () => {
  const load = async () => {
    const saved = await readSecret(name)
    if (saved !== null) return saved
    const identity = { device: 'test-device', sign: 'test-sign', agree: 'test-agree', signKey: 'test-sign-key', agreeKey: 'test-agree-key' }
    await writeSecret(name, identity)
    return identity
  }

  const identity = await load()
  const original = await readFile(file)
  const decrypt = electron.safeStorage.decryptString
  electron.safeStorage.decryptString = () => { throw Object.assign(new Error('Key temporarily unavailable'), { code: 'ENOENT' }) }
  try {
    await assert.rejects(load(), /Could not read the saved device identity/)
    assert.deepEqual(await readFile(file), original)
  } finally {
    electron.safeStorage.decryptString = decrypt
  }
  assert.deepEqual(await load(), identity)

  for (const invalid of ['ENC:{invalid', 'ENC:null', 'ENC:false']) {
    await writeFile(file, invalid)
    await assert.rejects(load(), /Could not read the saved device identity/)
    assert.equal(await readFile(file, 'utf8'), invalid)
  }
  await mkdir(path.join(folder, 'optional.bin'))
  assert.equal(await readSecret('optional.bin'), null)
})
