import { mkdir, readFile, writeFile } from 'node:fs/promises'
import path from 'node:path'
import { rolldown } from 'rolldown'
import { pinnedReleaseKey } from '../../scripts/release-key.mjs'
import { iosChannelSettings, iosUpdatePlist } from './ios-update-plist.mjs'

const root = path.resolve(import.meta.dirname, '..')
const core = path.join(root, 'device-core')
const development = process.argv.includes('--development') || process.argv.includes('--dev')
const channel = development ? 'dev' : process.env.TOGLE_MOBILE_UPDATE_CHANNEL ?? 'beta'
if (!development && !['production', 'beta'].includes(channel)) throw new Error('Choose beta or production for TOGLE_MOBILE_UPDATE_CHANNEL.')
const production = channel === 'production'
const settings = development ? (await import('../../src/main/dev-config.ts')).devConfig(path.resolve(root, '..'))
  : production ? (await import('../../src/main/dev-config.ts')).productionConfig() : undefined
let local = false
function address(value, secure, plain, service) {
  if (!value) return ''
  const url = new URL(value)
  if (url.username || url.password || url.search || url.hash) throw new Error('Enter a plain Togle service address.')
  if (url.protocol === plain && development && url.hostname === '127.0.0.1') local = true
  else if (url.protocol !== secure) throw new Error('Togle service addresses require TLS.')
  if (service === 'account' && url.pathname !== '/') throw new Error('Use the account service origin.')
  if (service === 'relay' && (url.pathname !== '/v1' || (url.protocol === secure && !url.hostname.endsWith('.togle.app')))) {
    throw new Error('Use the Togle relay endpoint.')
  }
  return service === 'account' ? url.origin : url.href
}
const accountUrl = address(settings?.accountUrl ?? process.env.TOGLE_ACCOUNT_SUPABASE_URL, 'https:', 'http:', 'account')
// Every build speaks the Cloudflare relay's protocol. A development build can name another relay that does.
const relay = development || production ? address(settings.relay, 'wss:', 'ws:', 'relay') : (accountUrl ? 'wss://togle-courier.togle.app/v1' : '')
const publishableKey = (settings?.key ?? process.env.TOGLE_ACCOUNT_SUPABASE_KEY ?? '').trim()
if (channel === 'beta' && accountUrl && accountUrl !== 'https://ipqnsfzjepjhdbbpwjfu.supabase.co') {
  throw new Error('Use the Togle Beta account project for a Beta build. Run npm run configure:dev for Dev settings.')
}
if (!!accountUrl !== !!publishableKey) throw new Error('Set both account settings.')
let publicKey = /^sb_publishable_[a-zA-Z0-9_-]+$/.test(publishableKey)
if (!publicKey && publishableKey.split('.').length === 3) {
  try { publicKey = JSON.parse(Buffer.from(publishableKey.split('.')[1], 'base64url')).role === 'anon' } catch {}
}
if (publishableKey && !publicKey) throw new Error('Use the account publishable key.')

const outputDir = process.argv.find(arg => arg.startsWith('--output-dir='))?.slice('--output-dir='.length)
const output = outputDir ? path.resolve(outputDir) : path.join(root, development ? 'dev-generated' : 'src')
await mkdir(output, { recursive: true })
const aliases = {
  '@shared': path.join(root, '../src/shared'),
  // The keys, device list and pairing come from the desktop's src/main/reach. They use the phone's copy of the curves.
  '@noble/curves': path.join(root, 'node_modules/@noble/curves'),
  '@noble/post-quantum': path.join(root, 'node_modules/@noble/post-quantum'),
  'node:crypto': path.join(core, 'native-crypto.mjs'),
  'node:events': path.join(core, 'platform.mjs'),
  'node:path': path.join(core, 'phone-path.mjs'),
  ws: path.join(core, 'platform.mjs'),
  buffer: path.join(root, 'node_modules/buffer/index.js')
}
const build = await rolldown({
  input: path.join(core, 'native-client.mjs'),
  platform: 'browser',
  external: ['react-native', '@react-native-community/netinfo'],
  resolve: { alias: aliases },
  transform: { target: 'es2020', define: { __TOGLE_COURIER__: JSON.stringify(relay) },
    inject: { Buffer: [path.join(core, 'bytes.mjs'), 'Bytes'] } },
  onwarn(warning, fallback) {
    if (warning.code === 'UNRESOLVED_IMPORT') throw new Error(warning.message)
    fallback(warning)
  }
})
// Metro reloads when generated modules are written. A desktop-only edit should leave a phone session alone.
async function writeChanged(file, contents) {
  const before = await readFile(file, 'utf8').catch(error => {
    if (error.code !== 'ENOENT') throw error
  })
  if (contents !== before) await writeFile(file, contents)
}
try {
  const file = path.join(output, 'device-client.js')
  const result = await build.generate({ file, format: 'esm' })
  if (result.output.length !== 1 || result.output[0].type !== 'chunk') throw new Error('Expected a single mobile client bundle.')
  await writeChanged(file, result.output[0].code)
}
finally { await build.close() }
await writeChanged(path.join(output, 'config.generated.ts'), 'export const config = ' + JSON.stringify({ channel, relay, accountUrl, publishableKey, local,
  releaseKey: development ? '' : pinnedReleaseKey() }) + ';\n')

if (!outputDir && development) {
  await writeChanged(path.join(output, 'Expo.plist'), await iosUpdatePlist('dev', false))
} else if (!outputDir) {
  const plistDir = path.join(root, 'ios', 'Togle', 'Supporting')
  // Simulator builds from the build branch can embed Dev JS without changing the Debug target.
  const iosChannel = process.env.TOGLE_RELEASE_CHANNEL === 'dev' ? 'dev' : channel
  const plist = await iosUpdatePlist(iosChannel, iosChannel !== 'dev')
  await mkdir(plistDir, { recursive: true })
  await writeFile(path.join(plistDir, 'Expo.plist'), plist)
  await writeFile(path.join(plistDir, 'Channel.xcconfig'), iosChannelSettings(iosChannel))
}
