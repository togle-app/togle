import { existsSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { parseEnv } from 'node:util'

/** Check the account service before its public key becomes part of an app. */
export function accountConfig(address, key, development = false) {
  if (!address && !key) return undefined
  if (!address || !key) throw new Error('Set both the Togle account URL and its publishable key.')
  const url = new URL(address)
  const local = ['localhost', '127.0.0.1', '[::1]'].includes(url.hostname)
  if ((url.protocol !== 'https:' && !(development && local && url.protocol === 'http:')) ||
      (!development && local) || url.username || url.password || url.search || url.hash || url.pathname !== '/') {
    throw new Error('Use the HTTPS origin of the shared Togle account service. Local development also accepts HTTP on loopback.')
  }
  let publicKey = /^sb_publishable_[\w-]+$/.test(key)
  if (!publicKey) {
    try {
      const parts = key.split('.')
      publicKey = parts.length === 3 && parts.every(part => /^[A-Za-z0-9_-]+$/.test(part)) &&
        JSON.parse(Buffer.from(parts[1], 'base64url').toString()).role === 'anon'
    } catch { /* Only a legacy anon JWT or a publishable key belongs in a build. */ }
  }
  if (!publicKey) throw new Error('Togle account builds require a Supabase publishable key or legacy anon key.')
  return { url: url.origin, publicKey: key }
}

/** Read only the public settings that belong in a Dev build. */
export function devConfig(root, env = process.env) {
  const custom = join(root, '.env.dev')
  const file = existsSync(custom) ? custom : join(root, 'dist-dev', 'services.env')
  const values = existsSync(file) ? parseEnv(readFileSync(file, 'utf8')) : {}
  const setting = name => (env[name] ?? values[name] ?? '').trim()
  const accountUrl = setting('TOGLE_DEV_ACCOUNT_URL')
  const key = setting('TOGLE_DEV_ACCOUNT_KEY')
  const address = setting('TOGLE_DEV_RELAY')
  // A desktop on its own needs neither an account nor a server.
  if (!accountUrl && !key && !address) return { accountUrl: '', key: '', relay: '', local: false }
  if (!accountUrl || !key || !address) {
    throw new Error('Set TOGLE_DEV_ACCOUNT_URL, TOGLE_DEV_ACCOUNT_KEY and TOGLE_DEV_RELAY together in .env.dev.')
  }
  const origin = new URL(accountUrl)
  if (origin.hostname === 'ipqnsfzjepjhdbbpwjfu.supabase.co' || origin.hostname.endsWith('.') ||
      origin.pathname !== '/' || origin.search || origin.hash || origin.username || origin.password) {
    throw new Error('Use the separate Dev account origin.')
  }
  const local = origin.protocol === 'http:' && origin.hostname === '127.0.0.1'
  const relay = new URL(address)
  const allowed = local ? relay.protocol === 'ws:' && relay.hostname === '127.0.0.1'
    : origin.protocol === 'https:' && !['127.0.0.1', 'localhost', '[::1]'].includes(origin.hostname) &&
      relay.protocol === 'wss:' && relay.hostname.endsWith('.togle.app') &&
      !relay.port && !['togle-courier.togle.app', 'prod-relay.togle.app'].includes(relay.hostname)
  if (!allowed || relay.pathname !== '/v1' || relay.username || relay.password || relay.hash || relay.search) {
    throw new Error('Use a dedicated Dev relay ending in /v1. Local Dev services must both use 127.0.0.1.')
  }
  return { accountUrl: origin.origin, key, relay: relay.href, local }
}
