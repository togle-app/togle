import assert from 'node:assert/strict'
import { execFile } from 'node:child_process'
import { createHash } from 'node:crypto'
import { mkdtemp, rm, writeFile } from 'node:fs/promises'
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

  const install = (tag, args = []) => run('sh', [installer, ...args], {
    timeout: 10_000,
    env: {
      ...process.env, HOME: folder, TOGLE_INSTALL_PLATFORM: 'linux-x64', TOGLE_INSTALL_DRY_RUN: '1',
      TOGLE_INSTALL_RELEASES: 'http://127.0.0.1:' + server.address().port + '/tags/' + tag
    }
  })
  const { stdout } = await install(requested, ['--managed-update'])
  assert.match(stdout, /Signature checked\./)
  assert.match(stdout, /Checked, not installed: Togle-0\.1\.0-beta\.23/)
  await assert.rejects(install('v0.1.0-beta.24', ['--managed-update']), { stderr: /Expected Togle v0\.1\.0-beta\.24/ })
  await assert.rejects(install(requested, ['--headless']), { stderr: /Expected Togle v0\.1\.0-beta\.22/ })
})
