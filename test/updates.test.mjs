import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { EventEmitter } from 'node:events'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { test } from 'node:test'
import { generate, sign, writeUpdateManifest } from '../scripts/release-key.mjs'

const { Updates, HostUpdates, newer, assetFor, releaseFeed, prepareMacUpdate } = await import('./.build/togle.mjs')
const { key, pub } = generate()
const manifestName = 'togle-update.json'
const togle = Buffer.from('a simulated Togle installer')
const win = version => `Togle.Setup.${version}.exe`

function release(tag, builds, options = {}) {
  const assets = Object.fromEntries(Object.entries(builds).map(([name, data]) => [name, {
    size: data.length,
    sha256: createHash('sha256').update(data).digest('hex')
  }]))
  const manifest = Buffer.from(JSON.stringify({ schema: 1, tag: options.signedTag ?? tag, assets }))
  const files = { ...builds, [manifestName]: manifest, [`${manifestName}.sig`]: sign(options.signer ?? key, manifest) }
  return {
    listing: {
      tag_name: tag,
      prerelease: tag.includes('-beta.'),
      draft: options.draft,
      assets: Object.keys(files).map(name => ({ name, browser_download_url: `https://example.test/${tag}/${encodeURIComponent(name)}` }))
    },
    files
  }
}

function feed(...releases) {
  const calls = []
  const fetch = async url => {
    calls.push(url)
    if (url === releaseFeed('stable') || url === releaseFeed('beta')) return new Response(JSON.stringify(releases.map(release => release.listing)))
    const [, tag, name] = new URL(url).pathname.split('/')
    const bytes = releases.find(release => release.listing.tag_name === tag)?.files[decodeURIComponent(name)]
    return bytes ? new Response(bytes) : new Response('', { status: 404 })
  }
  return { fetch, calls }
}

function app(t, fetch, options = {}) {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'togle-updates-'))
  t.after(() => fs.rmSync(folder, { recursive: true, force: true }))
  return { folder, updates: new Updates({ current: '0.1.0', key: pub, folder, channel: 'stable', fetch, platform: 'win32', arch: 'x64', changed() {}, ...options }) }
}

test('versions compare numerically and the update asset belongs to the version and platform', () => {
  assert.equal(newer('v0.2.0', '0.1.9'), true)
  assert.equal(newer('0.2.0', '0.2.0-beta.1'), true)
  assert.equal(newer('v0.1.0-beta.10', '0.1.0-beta.9'), true)
  assert.equal(newer('0.1.0-beta.9', '0.1.0-beta.10'), false)
  assert.equal(newer('v0.4.0old', '0.1.0'), false)
  const tag = 'v0.2.0'
  const assets = release(tag, Object.fromEntries([
    win('0.1.0'), win('0.2.0'), 'Togle-0.2.0-arm64-mac.zip', 'Togle-0.2.0-mac.zip', 'Togle-0.2.0.AppImage',
    'Togle-0.2.0-linux-x64-host.tar.gz'
  ].map(name => [name, togle]))).listing.assets
  assert.equal(assetFor('win32', 'x64', assets, tag).name, win('0.2.0'))
  assert.equal(assetFor('darwin', 'arm64', assets, tag).name, 'Togle-0.2.0-arm64-mac.zip')
  assert.equal(assetFor('darwin', 'x64', assets, tag).name, 'Togle-0.2.0-mac.zip')
  assert.equal(assetFor('linux', 'x64', assets, tag).name, 'Togle-0.2.0.AppImage')
  assert.equal(assetFor('linux', 'x64', assets, tag, 'host').name, 'Togle-0.2.0-linux-x64-host.tar.gz')
  assert.equal(assetFor('linux', 'arm64', assets, tag), undefined)
  assert.equal(assetFor('win32', 'x64', assets, 'v0.2.1'), undefined)
})

test('public and Beta updates stage separately and choose the latest build for their platform', async t => {
  const catalog = feed(
    release('v0.1.0-beta.20', { [win('0.1.0-beta.20')]: togle }, { draft: true }),
    release('v0.1.0-beta.19', { 'Togle-0.1.0-beta.19.AppImage': togle }),
    release('v0.1.0-beta.18', { [win('0.1.0-beta.18')]: togle }),
    release('v0.2.0', { [win('0.2.0')]: togle }),
    release('v0.3.0-beta.1', { 'Togle-0.3.0-beta.1.AppImage': togle })
  )
  const stable = app(t, catalog.fetch).updates
  let betaFeed = catalog.fetch
  const beta = app(t, url => betaFeed(url), { channel: 'beta', current: '0.1.0-beta.17' }).updates
  await Promise.all([stable.check(), beta.check()])
  assert.equal(stable.status().version, '0.2.0')
  assert.equal(beta.status().version, '0.1.0-beta.18')
  assert.equal(stable.status().phase, 'ready')
  assert.equal(beta.status().phase, 'ready')
  assert.ok(catalog.calls.includes(releaseFeed('stable')) && catalog.calls.includes(releaseFeed('beta')))
  await beta.check()
  assert.equal(catalog.calls.filter(url => url.endsWith(win('0.1.0-beta.18'))).length, 1, 'a manual recheck reuses the verified download')

  betaFeed = feed(release('v0.1.0-beta.21', { [win('0.1.0-beta.21')]: togle })).fetch
  await beta.check()
  assert.equal(beta.status().version, '0.1.0-beta.21', 'a newer release supersedes an update still waiting to install')
})

test('Beta checks can use the website listing and retry interrupted signature downloads', async t => {
  const releaseTag = 'v0.1.0-beta.38'
  const published = release(releaseTag, { [win('0.1.0-beta.38')]: togle })
  const catalog = feed(published)
  const website = 'https://togle.app/beta/release.json'
  let reads = 0
  let signatureRequests = 0
  const { updates } = app(t, async url => {
    if (url === website) {
      reads++
      return new Response(JSON.stringify(published.listing))
    }
    if (url.endsWith('/togle-update.json.sig') && ++signatureRequests === 1) throw new Error('Connection interrupted.')
    return catalog.fetch(url)
  }, { channel: 'beta', current: '0.1.0-beta.36' })
  await updates.check()
  assert.equal(reads, 1)
  assert.equal(signatureRequests, 2)
  assert.equal(updates.status().phase, 'ready')
  assert.equal(updates.status().version, '0.1.0-beta.38')
  assert.ok(!catalog.calls.includes(releaseFeed('beta')))
})

test('Beta checks fall back to GitHub when the website listing stalls', { timeout: 5_000 }, async t => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  const published = release('v0.1.0-beta.38', { [win('0.1.0-beta.38')]: togle })
  const catalog = feed(published)
  const { updates } = app(t, (url, init) => {
    if (url === 'https://togle.app/beta/release.json') {
      return new Promise((_, reject) => init.signal.addEventListener('abort', () => reject(init.signal.reason), { once: true }))
    }
    return catalog.fetch(url)
  }, { channel: 'beta', current: '0.1.0-beta.36' })
  const checking = updates.check()
  t.mock.timers.tick(4_999)
  assert.deepEqual(catalog.calls, [])
  t.mock.timers.tick(1)
  await checking
  assert.equal(catalog.calls[0], releaseFeed('beta'))
  assert.equal(updates.status().phase, 'ready')
})

test('a staged update must match its signed version and digest', async t => {
  const tag = 'v0.2.0', name = win('0.2.0'), files = { [name]: togle }
  const forged = app(t, feed(release(tag, files, { signer: generate().key })).fetch)
  await forged.updates.check()
  assert.equal(forged.updates.status().phase, 'refused')
  assert.deepEqual(fs.readdirSync(forged.folder), [])
  const relabelled = app(t, feed(release(tag, files, { signedTag: 'v0.1.0-beta.15' })).fetch)
  await relabelled.updates.check()
  assert.equal(relabelled.updates.status().phase, 'refused')
  assert.deepEqual(fs.readdirSync(relabelled.folder), [])
  const changed = release(tag, files)
  changed.files[name] = Buffer.alloc(togle.length, 'x')
  const damaged = app(t, feed(changed).fetch)
  await damaged.updates.check()
  assert.equal(damaged.updates.status().phase, 'refused')
  assert.deepEqual(fs.readdirSync(damaged.folder), [])

  const good = app(t, feed(release(tag, files)).fetch).updates
  await good.check()
  assert.equal(good.status().phase, 'ready')
  const next = await good.install()
  assert.equal(next.after, 'quit-and-run')
  assert.deepEqual(next.args, ['/S', '--force-run'])
  assert.deepEqual((await good.install(undefined, { reopen: false })).args, ['/S'])
  fs.writeFileSync(next.file, 'something else')
  await assert.rejects(good.install(), /changed after it was checked/)
})

test('the update reports bytes received while the rest of the download is held back', { timeout: 5_000 }, async t => {
  const name = win('0.2.0')
  const catalog = feed(release('v0.2.0', { [name]: togle }))
  const remaining = Promise.withResolvers()
  const progress = Promise.withResolvers()
  const first = togle.subarray(0, 8)
  t.after(() => remaining.resolve())
  const { folder, updates } = app(t, async url => url.endsWith(name)
    ? new Response(new ReadableStream({
      async start(controller) {
        controller.enqueue(first)
        await remaining.promise
        controller.enqueue(togle.subarray(first.length))
        controller.close()
      }
    })) : catalog.fetch(url), {
    changed(state) { if (state.download?.received === first.length) progress.resolve(state) }
  })

  fs.writeFileSync(path.join(folder, '.togle-update.part'), 'an interrupted download')
  const checking = updates.check()
  const state = await progress.promise
  assert.equal(state.phase, 'downloading')
  assert.deepEqual(state.download, { received: first.length, total: togle.length })
  assert.equal(updates.ready, undefined)
  assert.equal(fs.existsSync(path.join(folder, name)), false)
  remaining.resolve()
  await checking
  assert.equal(updates.status().phase, 'ready')
  assert.equal(updates.status().download, undefined)
  assert.deepEqual(fs.readFileSync(updates.ready), togle)
  assert.deepEqual(fs.readdirSync(folder), [name])
})

test('an installer download times out on a stall, with time to finish while bytes arrive', { timeout: 5_000 }, async t => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  const name = win('0.2.0')
  const catalog = feed(release('v0.2.0', { [name]: togle }))
  const reads = Array.from({ length: 7 }, () => Promise.withResolvers())
  let readIndex = 0
  const { folder, updates } = app(t, async (url, init) => {
    if (!url.endsWith(name)) return catalog.fetch(url)
    return new Response(new ReadableStream({
      start(controller) {
        init.signal.addEventListener('abort', () => controller.error(init.signal.reason), { once: true })
      },
      pull(controller) { reads[readIndex++].resolve(controller) }
    }, { highWaterMark: 0 }))
  })

  const checking = updates.check()
  for (let index = 0; index < 6; index++) {
    const controller = await reads[index].promise
    t.mock.timers.tick(45_000)
    assert.equal(updates.status().phase, 'downloading')
    controller.enqueue(togle.subarray(index, index + 1))
  }
  await reads[6].promise
  t.mock.timers.tick(59_999)
  assert.equal(updates.status().phase, 'downloading')
  t.mock.timers.tick(1)
  await checking
  assert.equal(updates.status().phase, 'failed')
  assert.equal(updates.status().version, '0.2.0')
  assert.match(updates.status().message, /download stopped responding/)
  const [partial] = fs.readdirSync(folder)
  assert.match(partial, /\.part$/)
  assert.deepEqual(fs.readFileSync(path.join(folder, partial)), togle.subarray(0, 6))
})

test('an interrupted installer resumes from disk in a new updater', async t => {
  const name = win('0.2.0')
  const catalog = feed(release('v0.2.0', { [name]: togle }))
  const prefix = togle.subarray(0, 8)
  let first = true
  const interrupted = app(t, async url => {
    if (!url.endsWith(name)) return catalog.fetch(url)
    return new Response(new ReadableStream({
      pull(controller) {
        if (first) {
          first = false
          controller.enqueue(prefix)
        } else controller.error(new Error('Connection lost'))
      }
    }, { highWaterMark: 0 }))
  })
  await interrupted.updates.check()
  assert.equal(interrupted.updates.status().phase, 'failed')
  assert.equal(interrupted.updates.ready, undefined)

  const requests = []
  const next = app(t, async (url, init) => {
    if (!url.endsWith(name)) return catalog.fetch(url)
    requests.push(new Headers(init?.headers).get('Range'))
    return new Response(togle.subarray(prefix.length), {
      status: 206, headers: { 'Content-Range': `bytes ${prefix.length}-${togle.length - 1}/${togle.length}` }
    })
  }, { folder: interrupted.folder }).updates
  await next.check()
  assert.deepEqual(requests, [`bytes=${prefix.length}-`])
  assert.equal(next.status().phase, 'ready')
  assert.deepEqual(fs.readFileSync(next.ready), togle)
  assert.deepEqual(fs.readdirSync(interrupted.folder), [name])
})

test('an interrupted installer retries automatically and handles a server ignoring Range', async t => {
  const name = win('0.2.0')
  const catalog = feed(release('v0.2.0', { [name]: togle }))
  const requests = []
  let now = 0
  const { updates } = app(t, async (url, init) => {
    if (!url.endsWith(name)) return catalog.fetch(url)
    requests.push(new Headers(init?.headers).get('Range'))
    return new Response(requests.length === 1 ? togle.subarray(0, 8) : togle)
  }, { now: () => now })
  await updates.check()
  assert.equal(updates.status().phase, 'failed')
  await updates.retryDownloadIfDue()
  assert.deepEqual(requests, [null])
  now += 60_000
  await updates.retryDownloadIfDue()
  assert.deepEqual(requests, [null, 'bytes=8-'])
  assert.equal(updates.status().phase, 'ready', updates.status().message)
  assert.deepEqual(fs.readFileSync(updates.ready), togle)
})

test('a resumed download verifies the saved prefix as part of the signed package', async t => {
  const name = win('0.2.0')
  const catalog = feed(release('v0.2.0', { [name]: togle }))
  const { folder, updates } = app(t, async (url, init) => {
    if (!url.endsWith(name)) return catalog.fetch(url)
    assert.equal(new Headers(init?.headers).get('Range'), 'bytes=8-')
    return new Response(togle.subarray(8), { status: 206, headers: { 'Content-Range': `bytes 8-${togle.length - 1}/${togle.length}` } })
  })
  const digest = createHash('sha256').update(togle).digest('hex')
  fs.writeFileSync(path.join(folder, `.togle-update-${digest}.part`), Buffer.alloc(8, 'x'))
  await updates.check()
  assert.equal(updates.status().phase, 'refused')
  assert.equal(updates.ready, undefined)
  assert.deepEqual(fs.readdirSync(folder), [])
})

test('automatic installation waits for a verified update, opt-in and idle time', async t => {
  const { updates } = app(t, feed(release('v0.2.0', { [win('0.2.0')]: togle })).fetch)
  let enabled = false
  let idle = true
  let restarted = 0
  const allowed = () => enabled && idle
  const restart = async stillIdle => {
    const next = await updates.install(undefined, { stillIdle })
    if (next.after === 'cancelled') return false
    assert.equal(next.after, 'quit-and-run')
    assert.deepEqual(next.args, ['/S', '--force-run'])
    restarted++
    return true
  }
  assert.equal(await updates.installAutomatically(() => true, restart), false, 'the installer has not been verified yet')
  await updates.check()
  assert.equal(await updates.installAutomatically(allowed, restart), false, 'automatic installation is off')
  enabled = true
  idle = false
  assert.equal(await updates.installAutomatically(allowed, restart), false, 'work is in progress')
  idle = true
  const staging = Promise.withResolvers(), resume = Promise.withResolvers()
  const attempt = updates.installAutomatically(allowed, async stillIdle => {
    staging.resolve()
    await resume.promise
    return restart(stillIdle)
  })
  await staging.promise
  assert.equal(await updates.installAutomatically(allowed, restart), false, 'only one automatic restart can prepare at a time')
  idle = false
  resume.resolve()
  assert.equal(await attempt, false, 'work resumed before the restart')
  assert.equal(restarted, 0)
  idle = true
  assert.equal(await updates.installAutomatically(allowed, restart), true)
  assert.equal(restarted, 1)
})

test('Linux replaces a running AppImage and macOS receives the verified ZIP', async t => {
  const catalog = feed(release('v0.2.0', { 'Togle-0.2.0.AppImage': togle, 'Togle-0.2.0-arm64-mac.zip': togle }))
  const linux = app(t, catalog.fetch, { platform: 'linux' })
  await linux.updates.check()
  const appImage = path.join(linux.folder, 'Running.AppImage')
  fs.writeFileSync(appImage, 'the running one')
  assert.deepEqual(await linux.updates.install(appImage, { reopen: false }), { after: 'replaced' })
  assert.deepEqual(fs.readFileSync(appImage), togle)

  const mac = app(t, catalog.fetch, { platform: 'darwin', arch: 'arm64', nativeMac: true }).updates
  await mac.check()
  const next = await mac.install()
  assert.equal(next.after, 'install-mac')
  const updater = new EventEmitter()
  let endpoint
  updater.setFeedURL = ({ url }) => { endpoint = url }
  updater.checkForUpdates = () => {
    void (async () => {
      assert.equal(new URL(endpoint).hostname, '127.0.0.1')
      const manifest = await (await fetch(endpoint)).json()
      assert.equal(manifest.name, '0.2.0')
      assert.deepEqual(Buffer.from(await (await fetch(manifest.url)).arrayBuffer()), togle)
      updater.emit('update-downloaded')
    })().catch(error => updater.emit('error', error))
  }
  await prepareMacUpdate(updater, next.data, next.version)
  assert.equal(updater.listenerCount('update-downloaded'), 0)
})

test('the release tool binds a signed installer to its release tag', async t => {
  const { folder, updates } = app(t, async (url) => {
    if (url === releaseFeed('stable')) return new Response(JSON.stringify(published.listing))
    const name = decodeURIComponent(new URL(url).pathname.split('/').at(-1))
    return new Response(fs.readFileSync(path.join(folder, name)))
  })
  const name = win('0.2.0'), asset = path.join(folder, name), tag = 'v0.2.0'
  const published = release(tag, { [name]: togle })
  fs.writeFileSync(asset, togle)
  fs.writeFileSync(asset + '.sig', sign(key, togle))
  assert.throws(() => writeUpdateManifest(key, 'v0.2.1', folder, [asset]), /does not name an installer/)
  writeUpdateManifest(key, tag, folder, [asset])
  await updates.check()
  assert.equal(updates.status().phase, 'ready')
})

test('a Linux host schedules only a verified update and checks for work again at restart', async t => {
  const current = '0.1.0-beta.22', next = '0.1.0-beta.23'
  const asset = `Togle-${next}-linux-${process.arch}-host.tar.gz`
  const catalog = feed(release(`v${next}`, { [asset]: togle }))
  const signature = Promise.withResolvers()
  const jobs = []
  let idle = false
  let allowed = true
  const updates = new HostUpdates(current, (version, ticket, mode) => {
    const child = new EventEmitter()
    child.unref = () => {}
    child.kill = () => { child.killed = true }
    jobs.push({ version, ticket, mode, child })
    return child
  }, () => idle, () => {}, {
    key: pub, fetch: async url => {
      if (url.endsWith('.sig')) await signature.promise
      return catalog.fetch(url)
    }
  })
  t.after(() => updates.close())

  const check = updates.check()
  assert.equal(updates.status().phase, 'checking')
  assert.throws(() => updates.request(next, 'when-idle', () => allowed), /unavailable/)
  signature.resolve()
  assert.deepEqual(await check, { current, available: next, phase: 'available', canUpdate: true })
  assert.equal(catalog.calls.some(url => url.endsWith('.tar.gz')), false)
  assert.throws(() => updates.request(next, 'now', () => allowed), /host is in use/)

  updates.request(next, 'when-idle', () => allowed)
  assert.equal(updates.status().phase, 'queued')
  assert.throws(() => updates.request(next, 'when-idle', () => allowed), /already scheduled/)
  const job = jobs[0]
  assert.equal(updates.handoff(job.ticket, next), 'busy')
  idle = true
  allowed = false
  assert.throws(() => updates.handoff(job.ticket, next), /no longer authorized/)
  job.child.emit('exit', 1)
  assert.deepEqual(updates.status(), { current, available: next, phase: 'failed', canUpdate: true })

  allowed = true
  updates.request(next, 'now', () => allowed)
  idle = false
  const retry = jobs[1]
  assert.equal(updates.handoff(retry.ticket, next), 'busy')
  assert.throws(() => updates.handoff(job.ticket, next), /no longer authorized/)
  idle = true
  assert.equal(updates.handoff(retry.ticket, next), 'ready')
  updates.close()
  assert.equal(retry.child.killed, undefined, 'the staged installer survives the host shutdown')
})
