import path from 'node:path'
import { rolldown } from 'rolldown'

const root = path.resolve(import.meta.dirname, '..')

export async function bundleHost(staged, { account, channel, localTest = false, relay }) {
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
        __TOGLE_RELEASE_CHANNEL__: JSON.stringify(channel),
        __TOGLE_CUSTOM_RELAY__: JSON.stringify(relay) ?? 'undefined',
        __TOGLE_HEADLESS_DEV__: JSON.stringify(localTest),
        __TOGLE_USE_HOSTED_CLOUDFLARE_RELAY__: JSON.stringify(!localTest && channel === 'beta'),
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
}
