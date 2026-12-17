import { get } from 'node:http'

type Callback = { host: '127.0.0.1' | 'localhost'; port: number; state: string }
const fields = new Set([
  'client_id', 'response_type', 'redirect_uri', 'state', 'code_challenge', 'code_challenge_method', 'scope',
  'id_token_add_organizations', 'codex_cli_simplified_flow', 'originator', 'allowed_workspace_id',
  'current_workspace_id', 'login_hint', 'connection'
])
const scopes = new Set(['openid', 'email', 'profile', 'offline_access', 'api.connectors.read', 'api.connectors.invoke'])

/** Check the app-server response on both ends of the pair. A host cannot
 * choose a browser target, a different OAuth client or a port to tunnel to. */
export function codexCallback(value: unknown): Callback | undefined {
  if (typeof value !== 'string' || value.length > 8192 ||
      !/^https:\/\/auth\.openai\.com\/oauth\/authorize\?[A-Za-z0-9%_&=.+~-]+$/.test(value)) return
  const query = new URL(value).searchParams
  for (const [key, entry] of query) {
    if (!fields.has(key) || query.getAll(key).length !== 1 || /[\x00-\x1f\x7f]/.test(entry)) return
  }
  const state = query.get('state') ?? ''
  const redirect = /^http:\/\/(127\.0\.0\.1|localhost):(1455|1457)\/auth\/callback$/.exec(query.get('redirect_uri') ?? '')
  const requested = query.get('scope')?.split(' ')
  if (!redirect || query.get('client_id') !== 'app_EMoamEEZ73f0CkXaXp7hrann' ||
      query.get('response_type') !== 'code' || query.get('code_challenge_method') !== 'S256' ||
      !/^[A-Za-z0-9_-]{43}$/.test(query.get('code_challenge') ?? '') ||
      !/^[A-Za-z0-9_-]{43}$/.test(state) || !requested?.includes('openid') ||
      requested.some(scope => !scopes.has(scope))) return
  return { host: redirect[1] as Callback['host'], port: Number(redirect[2]), state }
}

export function validAuthCode(value: unknown): value is string {
  return typeof value === 'string' && /^[\x21-\x7e]{1,4096}$/.test(value)
}

/** Talk only to the loopback listener of this Codex login. A redirect may
 * contain credentials. Discard its query, headers and body on the host.
 * Codex signals completion over app-server after the local success visit. */
export async function finishCodexBrowser(callback: Callback, code: string, signal: AbortSignal): Promise<void> {
  if (!validAuthCode(code)) throw new Error('Invalid authorization response.')
  const { port, state } = callback
  const visit = (path: string): Promise<boolean> => new Promise((resolve, reject) => {
    const req = get({ hostname: '127.0.0.1', port, path, signal, agent: false, timeout: 30_000 }, res => {
      res.on('error', () => undefined)
      res.resume()
      const status = res.statusCode ?? 0
      if (status >= 300 && status < 400) {
        const location = res.headers.location?.split('?', 1)[0]
        return resolve(location === `http://127.0.0.1:${port}/success` || location === `http://localhost:${port}/success`)
      }
      resolve(false)
    })
    req.on('timeout', () => req.destroy(new Error('Sign-in timed out.')))
    req.on('error', reject)
  })
  if (await visit('/auth/callback?' + new URLSearchParams({ code, state }))) await visit('/success')
}
