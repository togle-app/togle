import { execFileSync } from 'node:child_process'
import { createRequire } from 'node:module'
import { promises as fs } from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { productionConfig } from '../src/main/dev-config.ts'
import channels from './channels.cjs'
import { bundleHost } from './bundle-headless.mjs'
import { installers, pinnedReleaseKey } from './release-key.mjs'
import { accountConfig } from '../src/main/account-config.ts'

const root = path.resolve(import.meta.dirname, '..')
const require = createRequire(import.meta.url)
const { version } = require('../package.json')
const [directory = 'dist', ...options] = process.argv.slice(2)
const localTest = options.includes('--local-test')
const channel = localTest ? 'beta' : channels.releaseChannel(channels.currentBranch(), version, process.env.TOGLE_RELEASE_CHANNEL)
const command = channels.channels[channel].cli
const production = channel === 'stable' ? productionConfig() : undefined
const account = production ? accountConfig(production.accountUrl, production.key)
  : accountConfig(process.env.TOGLE_ACCOUNT_SUPABASE_URL, process.env.TOGLE_ACCOUNT_SUPABASE_KEY, localTest)
if (!localTest && !account) throw new Error('Set the Togle account URL and publishable key for Linux host pairing.')
if (options.some(option => option !== '--local-test')) throw new Error('Usage: node scripts/build-headless.mjs [output] [--local-test]')
if (process.platform !== 'linux' || !['x64', 'arm64'].includes(process.arch)) {
  throw new Error('Build the Togle host on Linux x64 or Linux arm64, with Node and native node-pty installed.')
}

const output = path.resolve(root, directory)
const scratch = await fs.mkdtemp(path.join(os.tmpdir(), 'togle-host-package-'))
const archive = path.join(output, `Togle-${version}-linux-${process.arch}-host${localTest ? '-local-test' : ''}.tar.gz`)
const staged = path.join(scratch, 'togle')
try {
  await fs.mkdir(staged)
  await bundleHost(staged, { account, localTest, channel, relay: production?.relay })
  const pty = path.dirname(require.resolve('node-pty/package.json'))
  const ptyOut = path.join(staged, 'node_modules/node-pty')
  await fs.mkdir(path.join(ptyOut, 'build/Release'), { recursive: true })
  for (const file of ['package.json', 'LICENSE', 'lib', 'build/Release/pty.node']) {
    await fs.cp(path.join(pty, file), path.join(ptyOut, file), { recursive: true })
  }
  await fs.copyFile(process.execPath, path.join(staged, 'node'))
  await fs.chmod(path.join(staged, 'node'), 0o755)
  const nodeLicense = process.env.TOGLE_NODE_LICENSE || path.resolve(path.dirname(process.execPath), '../LICENSE')
  await fs.copyFile(nodeLicense, path.join(staged, 'Node-LICENSE'))
  await fs.copyFile(path.join(root, 'LICENSE'), path.join(staged, 'LICENSE'))
  await fs.copyFile(path.join(root, 'resources/licenses/xterm.txt'), path.join(staged, 'xterm-LICENSE'))
  for (const name of ['@noble/curves', '@noble/hashes', '@noble/post-quantum', 'ws', 'entities', 'marked']) {
    const license = path.join(root, 'node_modules', name, 'LICENSE')
    try {
      await fs.copyFile(license, path.join(staged, name.replace(/[/@]/g, '') + '-LICENSE'))
    } catch (error) {
      if (error.code !== 'ENOENT') throw error
    }
  }
  await fs.writeFile(path.join(staged, command), '#!/bin/sh\nset -eu\nroot=$(dirname "$(readlink -f "$0")")\nexec "$root/node" "$root/cli.mjs" "$@"\n', { mode: 0o755 })
  const releaseKey = pinnedReleaseKey()
  if (releaseKey) await fs.writeFile(path.join(staged, 'install-host.sh'), installers(releaseKey, `v${version}`).sh)
  // Check the packaged native module against the runtime that ships beside it.
  execFileSync(path.join(staged, 'node'), ['-e', "require('./node_modules/node-pty')"], { cwd: staged })
  execFileSync(path.join(staged, command), ['--help'], { cwd: staged })
  await fs.mkdir(output, { recursive: true })
  execFileSync('tar', ['-czf', archive, '-C', scratch, 'togle'])
  console.log(archive)
} finally {
  await fs.rm(scratch, { force: true, recursive: true })
}
