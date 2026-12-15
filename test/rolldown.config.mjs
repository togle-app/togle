// Bundles the code under test for Node: the main-process modules (with a fake Electron), and the renderer's
// voice activity detection and dictation capture.
import { existsSync } from 'node:fs'
import path from 'node:path'

const here = import.meta.dirname
const shared = path.resolve(here, '../src/shared')
const phone = path.resolve(here, '../mobile/device-core')
// Match the mobile build's curve alias when its dependencies are installed. Desktop-only
// checkouts provide the same versions of curves, hashes and ciphers in the root package.
const phoneCurves = path.resolve(here, '../mobile/node_modules/@noble/curves')

export default [
  {
    input: path.join(here, 'entry.ts'),
    output: { file: path.join(here, '.build/togle.mjs'), format: 'esm' },
    platform: 'node',
    external: ['jszip', 'unpdf', 'mammoth', 'koffi', 'node-pty', '@anthropic-ai/sdk', '@anthropic-ai/claude-agent-sdk', 'zod', 'ws'],
    resolve: { alias: { '@shared': shared, electron: path.join(here, 'electron.mjs') } }
  },
  {
    input: path.join(phone, 'reach.ts'),
    output: { file: path.join(here, '.build/phone-reach.mjs'), format: 'esm' },
    platform: 'node',
    // The device core is excluded from the React Native app's tsconfig. Desktop CI runs without mobile dependencies.
    tsconfig: false,
    external: ['ws'],
    resolve: { alias: {
      '@shared': shared,
      ...(existsSync(phoneCurves) ? { '@noble/curves': phoneCurves } : {}),
      'node:crypto': path.join(phone, 'native-crypto.mjs'),
      './connection-events.mjs': path.join(here, 'phone-connection-events.mjs')
    } },
    transform: { inject: { Buffer: [path.join(phone, 'bytes.mjs'), 'Bytes'] } }
  },
  {
    input: path.resolve(here, '../src/main/cli/headless.ts'),
    output: { file: path.join(here, '.build/headless-cli.mjs'), format: 'esm' },
    platform: 'node',
    resolve: { alias: { '@shared': shared } }
  },
  {
    input: path.resolve(here, '../src/main/headless/isolation.ts'),
    output: { file: path.join(here, '.build/headless-isolation.mjs'), format: 'esm' },
    platform: 'node'
  },
  {
    input: path.resolve(here, '../src/renderer/src/audio/capture.ts'),
    output: { file: path.join(here, '.build/capture.mjs'), format: 'esm' },
    platform: 'node',
    resolve: { alias: { '@shared': shared } }
  },
  {
    input: path.resolve(here, '../src/renderer/src/audio/dictation.ts'),
    output: { file: path.join(here, '.build/dictation-capture.mjs'), format: 'esm' },
    platform: 'node',
    resolve: { alias: { '@shared': shared } }
  }
]
