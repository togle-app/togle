import { resolve } from 'node:path'
import { defineConfig } from 'electron-vite'
import react from '@vitejs/plugin-react'
import { accountConfig } from './src/main/account-config'

const shared = { '@shared': resolve(__dirname, 'src/shared') }

export default defineConfig(({ command }) => {
  const beta = process.env.TOGLE_RELEASE_CHANNEL === 'beta'
  const account = accountConfig(process.env.TOGLE_ACCOUNT_SUPABASE_URL, process.env.TOGLE_ACCOUNT_SUPABASE_KEY, command === 'serve')
  if (beta && account?.url !== 'https://ipqnsfzjepjhdbbpwjfu.supabase.co') {
    throw new Error('Build Togle Beta with the hosted Togle account origin and its public key.')
  }
  return {
  main: {
    define: {
      __TOGLE_ACCOUNT_CONFIG__: JSON.stringify(account) ?? 'undefined',
      __TOGLE_RELEASE_CHANNEL__: JSON.stringify(beta ? 'beta' : 'stable'),
      __TOGLE_USE_HOSTED_CLOUDFLARE_RELAY__: JSON.stringify(beta && command === 'build')
    },
    resolve: { alias: shared },
    build: {
      rollupOptions: {
        input: {
          index: resolve(__dirname, 'src/main/index.ts'),
          // Run in utility processes of their own (native code that must not take the app down).
          'parakeet-worker': resolve(__dirname, 'src/main/stt/parakeet-worker.ts'),
          'whisper-worker': resolve(__dirname, 'src/main/stt/whisper-worker.ts'),
          'voice-worker': resolve(__dirname, 'src/main/stt/voice-worker.ts'),
          'meeting-worker': resolve(__dirname, 'src/main/meeting-worker.ts'),
          // The `togle` command in a terminal: plain Node, started by Electron with ELECTRON_RUN_AS_NODE.
          cli: resolve(__dirname, 'src/main/cli/entry.ts')
        }
      }
    }
  },
  preload: {
    resolve: { alias: shared }
  },
  renderer: {
    resolve: { alias: shared },
    plugins: [react()],
    // Minified, the window's script is a third the size: it's read and compiled sooner as Togle starts.
    build: { minify: true, rollupOptions: { input: { index: resolve(__dirname, 'src/renderer/index.html') } } },
    // Bind IPv4 explicitly; "localhost" can resolve to ::1 for Vite but 127.0.0.1 for Electron.
    server: { host: '127.0.0.1' }
  }
  }
})
