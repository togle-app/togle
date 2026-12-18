import { existsSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { parseEnv } from 'node:util'

// Read only the public settings that belong in a Dev binary. Never inherit the release job's credentials.
export function devConfig(root: string, env: NodeJS.ProcessEnv = process.env) {
  const custom = join(root, '.env.dev')
  const file = existsSync(custom) ? custom : join(root, 'dist-dev', 'services.env')
  const values = existsSync(file) ? parseEnv(readFileSync(file, 'utf8')) : {}
  const setting = (name: string) => (env[name] ?? values[name] ?? '').trim()
  return serviceConfig(setting('TOGLE_DEV_ACCOUNT_URL'), setting('TOGLE_DEV_ACCOUNT_KEY'), setting('TOGLE_DEV_RELAY'), true)
}

// Production must opt in with a separate account project and relay. An unconfigured public app remains local.
export function productionConfig(env: NodeJS.ProcessEnv = process.env) {
  return serviceConfig(env.TOGLE_PRODUCTION_ACCOUNT_URL?.trim() ?? '', env.TOGLE_PRODUCTION_ACCOUNT_KEY?.trim() ?? '',
    env.TOGLE_PRODUCTION_RELAY?.trim() ?? '', false)
}

function serviceConfig(accountUrl: string, key: string, address: string, development: boolean) {
  const label = development ? 'Dev' : 'production'
  if (accountUrl || key || address) {
    if (!accountUrl || !key || !address) throw new Error(development
      ? 'Set TOGLE_DEV_ACCOUNT_URL, TOGLE_DEV_ACCOUNT_KEY and TOGLE_DEV_RELAY together in .env.dev.'
      : 'Set TOGLE_PRODUCTION_ACCOUNT_URL, TOGLE_PRODUCTION_ACCOUNT_KEY and TOGLE_PRODUCTION_RELAY together.')
    const origin = new URL(accountUrl)
    if (origin.hostname === 'ipqnsfzjepjhdbbpwjfu.supabase.co' || origin.hostname.endsWith('.') ||
        origin.pathname !== '/' || origin.search || origin.hash || origin.username || origin.password)
      throw new Error(`Use the separate ${label} account origin.`)
    const local = development && origin.protocol === 'http:' && origin.hostname === '127.0.0.1'
    const relay = new URL(address)
    const allowed = local ? relay.protocol === 'ws:' && relay.hostname === '127.0.0.1'
      : origin.protocol === 'https:' && !['127.0.0.1', 'localhost', '[::1]'].includes(origin.hostname) && relay.protocol === 'wss:' && relay.hostname.endsWith('.togle.app') &&
        !relay.port && relay.hostname !== 'togle-courier.togle.app'
    if (!allowed || relay.pathname !== '/v1' || relay.username || relay.password || relay.hash || relay.search)
      throw new Error(`Use a dedicated ${label} relay ending in /v1. Local Dev services must both use 127.0.0.1.`)
    return { accountUrl: origin.origin, key, relay: relay.href, local }
  }
  // Desktop-only development needs neither an account nor a server.
  return { accountUrl: '', key: '', relay: '', local: false }
}
