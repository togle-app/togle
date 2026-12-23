import test from 'node:test'
import assert from 'node:assert/strict'
import { mkdtemp, readFile, rename, unlink, rmdir, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { watchNativeSources } from '../scripts/dev-native-sources.mjs'

const sources = [['.', false, /\.rs$/]]

async function project(t) {
  const root = await mkdtemp(join(tmpdir(), 'togle-watch-source-'))
  const file = join(root, 'main.rs')
  await writeFile(file, 'first')
  const controller = new AbortController()
  let running
  t.after(async () => {
    controller.abort()
    await running
    await unlink(file)
    await rmdir(root)
  })
  return {
    read: () => readFile(file, 'utf8'),
    save: async text => {
      await writeFile(file + '.tmp', text)
      // Windows refuses to replace a file while another program reads it.
      for (let left = 20; ; left--) {
        try {
          return await rename(file + '.tmp', file)
        } catch (error) {
          if (error.code !== 'EPERM' || !left) throw error
          await delay(5)
        }
      }
    },
    start: (compile, options) => {
      running = watchNativeSources(root, sources, controller.signal, compile, {
        debounce: 15, checkInterval: 50, watchFiles: silent, ...options
      })
    }
  }
}

async function * silent(_, { signal }) {
  await delay(60_000, undefined, { signal })
  yield { filename: 'main.rs', eventType: 'change' }
}

async function until(check) {
  for (let i = 0; i < 200; i++) {
    if (check()) return
    await delay(15)
  }
  assert.fail('The native Dev watcher did not recover.')
}

test('missed saves recover even while notifications are silent and failed code is not rebuilt in a loop', { timeout: 10_000 }, async t => {
  const { start, read, save } = await project(t)
  const attempts = [], installed = [], errors = []
  start(async (_signal, _superseded, changed) => {
    const value = await read()
    attempts.push(value)
    if (value === 'broken') throw Error('fixture build failed')
    if (!await changed()) installed.push(value)
  }, { onError: message => errors.push(message) })
  await until(() => installed.length === 1)
  await save('broken')
  await until(() => errors.length === 1)
  await delay(175)
  assert.deepEqual(errors, ['fixture build failed'])
  assert.deepEqual(installed, ['first'])
  await save('fixed')
  await until(() => installed.length === 2)
  await save('fixed')
  await delay(175)
  assert.deepEqual(attempts, ['first', 'broken', 'fixed'])
  assert.deepEqual(installed, ['first', 'fixed'])
})

test('the last content check rejects a silent edit during compilation before the next poll', { timeout: 6000 }, async t => {
  const { start, read, save } = await project(t)
  const installed = [], errors = []
  start(async (_signal, _superseded, changed) => {
    const value = await read()
    if (value === 'first') await save('second')
    if (!await changed()) installed.push(value)
  }, { checkInterval: 60_000, onError: error => errors.push(error) })
  await until(() => installed.length > 0)
  assert.deepEqual(errors, [])
  assert.deepEqual(installed, ['second'])
})

test('a lost source directory watcher reconnects and an identical explicit save retries a failed build', { timeout: 6000 }, async t => {
  const { start, read } = await project(t)
  const installed = [], errors = []
  let observers = 0, attempts = 0
  const notify = Promise.withResolvers()
  start(async () => {
    if (++attempts === 1) throw Error('compile failed')
    installed.push(await read())
  }, {
    onError: error => errors.push(error),
    async * watchFiles(root, options) {
      if (++observers === 1) throw Error('lost file event stream')
      options.signal.addEventListener('abort', notify.resolve, { once: true })
      await notify.promise
      yield { filename: 'main.rs', eventType: 'change' }
      yield * silent(root, options)
    }
  })
  await until(() => observers === 2 && attempts === 1)
  notify.resolve()
  await until(() => installed.length === 1)
  assert.deepEqual(installed, ['first'])
  assert.ok(errors.some(line => line.includes('lost file event stream')))
  assert.ok(errors.includes('compile failed'))
})

test('idle device checks do not repeat a build or publish after a save', { timeout: 6000 }, async t => {
  const { start, read, save } = await project(t)
  const builds = []
  let idle = 0, firstCheck
  start(async () => { builds.push(await read()) }, {
    onStable: async (signal, stale) => {
      assert.equal(signal.aborted, false)
      assert.equal(stale(), false)
      firstCheck ??= stale
      idle++
    }
  })
  await until(() => idle >= 2)
  assert.deepEqual(builds, ['first'])
  await save('second')
  await until(() => builds.length === 2)
  assert.equal(firstCheck(), true)
  await until(() => idle >= 4)
  assert.deepEqual(builds, ['first', 'second'])
})
