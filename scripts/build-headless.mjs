import { execFileSync } from 'node:child_process'
import { createRequire } from 'node:module'
import { promises as fs } from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { rolldown } from 'rolldown'
import { installers, pinnedReleaseKey } from './release-key.mjs'
import { accountConfig } from '../src/main/account-config.ts'

const root = path.resolve(import.meta.dirname, '..')
const require = createRequire(import.meta.url)
const { version } = require('../package.json')
const [directory = 'dist', ...options] = process.argv.slice(2)
const localTest = options.includes('--local-test')
const account = accountConfig(process.env.TOGLE_ACCOUNT_SUPABASE_URL, process.env.TOGLE_ACCOUNT_SUPABASE_KEY, localTest)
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
  const build = await rolldown({
    input: {
      host: path.join(root, 'src/main/headless/entry.ts'),
      cli: path.join(root, 'src/main/cli/headless.ts'),
      isolation: path.join(root, 'src/main/headless/isolation.ts'),
    },
    platform: 'node',
    external: ['node-pty', 'koffi'],
    resolve: { alias: { '@shared': path.join(root, 'src/shared') } },
    transform: {
      define: {
        __TOGLE_ACCOUNT_CONFIG__: account ? JSON.stringify(account) : 'undefined',
        __TOGLE_RELEASE_CHANNEL__: JSON.stringify('beta'),
        __TOGLE_HEADLESS_DEV__: JSON.stringify(localTest),
        __TOGLE_USE_HOSTED_CLOUDFLARE_RELAY__: JSON.stringify(!localTest),
      },
    },
    plugins: [{
      name: 'pure-node-host',
      resolveId(id) {
        if (id === 'electron' || id === 'electron/main') throw new Error('The Togle host cannot depend on Electron.')
      },
    }],
  })
  try {
    await build.write({ dir: staged, format: 'esm', entryFileNames: '[name].mjs', chunkFileNames: 'chunks/[name]-[hash].mjs' })
  } finally {
    await build.close()
  }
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
  await fs.writeFile(path.join(staged, 'togle-beta'), '#!/bin/sh\nset -eu\nroot=$(dirname "$(readlink -f "$0")")\nexec "$root/node" "$root/cli.mjs" "$@"\n', { mode: 0o755 })
  const releaseKey = pinnedReleaseKey()
  if (releaseKey) await fs.writeFile(path.join(staged, 'install-host.sh'), installers(releaseKey, `v${version}`).sh)
  // Check the packaged native module against the runtime that ships beside it.
  execFileSync(path.join(staged, 'node'), ['-e', "require('./node_modules/node-pty')"], { cwd: staged })
  execFileSync(path.join(staged, 'togle-beta'), ['--help'], { cwd: staged })
  await fs.mkdir(output, { recursive: true })
  execFileSync('tar', ['-czf', archive, '-C', scratch, 'togle'])
  console.log(archive)
} finally {
  await fs.rm(scratch, { force: true, recursive: true })
}
