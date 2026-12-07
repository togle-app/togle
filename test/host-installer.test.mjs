import assert from 'node:assert/strict'
import { execFile } from 'node:child_process'
import { createHash } from 'node:crypto'
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { createServer } from 'node:http'
import os from 'node:os'
import path from 'node:path'
import { test } from 'node:test'
import { promisify } from 'node:util'
import { encodeUpdateManifest, generate, installers, sign } from '../scripts/release-key.mjs'

const run = promisify(execFile)

test('the installer bundled with an older host checks the exact requested signed update', {
  skip: process.platform !== 'linux', timeout: 20_000
}, async t => {
  const folder = await mkdtemp(path.join(os.tmpdir(), 'togle-host-update-'))
  t.after(() => rm(folder, { recursive: true, force: true }))
  const { key, pub } = generate()
  const installed = 'v0.1.0-beta.22', requested = 'v0.1.0-beta.23'
  const installer = path.join(folder, 'install-host.sh')
  await writeFile(installer, installers(pub, installed).sh)

  const archive = Buffer.from('simulated Linux host bundle')
  const name = 'Togle-0.1.0-beta.23-linux-x64-host.tar.gz'
  const manifest = encodeUpdateManifest(requested, {
    [name]: { sha256: createHash('sha256').update(archive).digest('hex'), size: archive.length }
  })
  const assets = { [name]: archive, 'togle-update.json': manifest, 'togle-update.json.sig': sign(key, manifest) }
  const server = createServer((request, response) => {
    if (request.url.startsWith('/tags/')) {
      const origin = 'http://127.0.0.1:' + server.address().port
      return response.end(JSON.stringify({ tag_name: requested, prerelease: true,
        assets: Object.keys(assets).map(asset => ({ browser_download_url: origin + '/' + asset }))
      }))
    }
    const bytes = assets[request.url.slice(1)]
    response.statusCode = bytes ? 200 : 404
    response.end(bytes)
  })
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve))
  t.after(() => new Promise(resolve => server.close(resolve)))

  const install = (tag, args = [], dryRun = '1') => run('sh', [installer, ...args], {
    timeout: 10_000,
    env: {
      ...process.env, HOME: folder, TOGLE_INSTALL_PLATFORM: 'linux-x64', TOGLE_INSTALL_DRY_RUN: dryRun,
      TOGLE_INSTALL_RELEASES: 'http://127.0.0.1:' + server.address().port + '/tags/' + tag
    }
  })
  const { stdout } = await install(requested, ['--managed-update'])
  assert.match(stdout, /Signature checked\./)
  assert.match(stdout, /Checked, not installed: Togle-0\.1\.0-beta\.23/)
  await assert.rejects(install('v0.1.0-beta.24', ['--managed-update']), { stderr: /Expected Togle v0\.1\.0-beta\.24/ })
  await assert.rejects(install(requested, ['--headless']), { stderr: /Expected Togle v0\.1\.0-beta\.22/ })

  const payload = path.join(folder, 'togle')
  await mkdir(payload)
  await Promise.all([
    writeFile(path.join(payload, 'isolation.mjs'), ''),
    writeFile(path.join(payload, 'node'), '#!/bin/sh\nexit 1\n', { mode: 0o755 }),
    writeFile(path.join(payload, 'togle-beta'), '#!/bin/sh\n[ "$1" = check-isolation ] || exit 0\nexit 1\n', { mode: 0o755 })
  ])
  const packed = path.join(folder, name)
  await run('tar', ['-czf', packed, '-C', folder, 'togle'])
  const bytes = assets[name] = await readFile(packed)
  assets['togle-update.json'] = encodeUpdateManifest(requested, {
    [name]: { sha256: createHash('sha256').update(bytes).digest('hex'), size: bytes.length }
  })
  assets['togle-update.json.sig'] = sign(key, assets['togle-update.json'])
  await assert.rejects(install(requested, ['--managed-update'], '0'), { stderr: /The Linux agent sandbox is unavailable\. Togle did not stop the existing host\./ })
})
