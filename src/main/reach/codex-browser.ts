import { randomBytes } from 'node:crypto'
import { createServer, type Server, type ServerResponse } from 'node:http'
import { CODEX_LOGIN_MS, type CodexLoginRequest, type CodexLoginResult } from '@shared/codex-login'
import { codexCallback, validAuthCode } from '../runners/codex-browser'
import type { CodexCallbackReply } from './codex-login'

type Attempt = {
  device: string
  hostName?: string
  request: CodexLoginRequest
  allowed: () => boolean
  listeners: Server[]
  timer: NodeJS.Timeout
  response?: ServerResponse
  denied?: boolean
}

type Outcome = 'connected' | 'failed' | 'unconfirmed'

function finishPage(response: ServerResponse, outcome: Outcome, hostName?: string): void {
  const nonce = randomBytes(18).toString('base64')
  const host = hostName && /^[\p{L}\p{N}_. -]{1,60}$/u.test(hostName) ? hostName : 'your server'
  const ok = outcome === 'connected'
  const pending = outcome === 'unconfirmed'
  const heading = ok ? 'Signed in to Codex' : pending ? 'Check sign-in in Togle' : 'Sign-in didn’t finish'
  const detail = ok ? `Codex is connected on <b>${host}</b>. You can close this tab and return to Togle.`
    : pending ? `Your browser step is complete. Return to Togle to check the connection to <b>${host}</b>.`
    : `Return to Togle and choose Sign in with ChatGPT to try again on <b>${host}</b>.`
  response.writeHead(200, {
    'Content-Type': 'text/html; charset=utf-8',
    'Content-Security-Policy': `default-src 'none'; base-uri 'none'; frame-ancestors 'none'; script-src 'nonce-${nonce}'; style-src 'nonce-${nonce}'`
  })
  response.end(`<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width">
<title>${heading} · Togle</title><script nonce="${nonce}">history.replaceState(null, '', '/')</script>
<style nonce="${nonce}">body{color-scheme:light dark;background:Canvas;color:CanvasText;font:1rem/1.55 system-ui;text-align:center;margin:22vh auto;max-width:26rem;padding:0 1rem;overflow-wrap:anywhere}h1{font-size:1.55rem;letter-spacing:-.03em;margin:.6em 0 .25em}p{margin:.3rem 0;opacity:.82}strong{font-size:.9rem;color:light-dark(#394ac7,#aeb7ff)}</style>
<main><strong>Togle</strong><h1>${heading}</h1><p>${detail}</p></main></html>`)
}

/** A single local browser navigation for a user-initiated, paired login.
 * Never proxy an arbitrary URL, request headers, cookies or response body. */
export class DesktopCodexLogin {
  private active?: Attempt

  async start(device: string, request: CodexLoginRequest, allowed: () => boolean,
    obtain: () => Promise<string | undefined>, open: (url: string) => Promise<void>,
    submit: (reply: CodexCallbackReply) => Promise<void>, hostName?: string): Promise<void> {
    if (this.active) throw new Error('A Codex sign-in is already open.')
    const timer = setTimeout(() => this.drop(attempt), CODEX_LOGIN_MS)
    timer.unref()
    const attempt: Attempt = this.active = { device, hostName, request, allowed, timer, listeners: [] }
    const current = () => this.active === attempt && allowed()
    try {
      const url = await obtain()
      const callback = codexCallback(url)
      if (!url || !callback || !current()) throw new Error()
      const { host, port, state } = callback
      const { runner, token, id } = request
      const listen = async (address: string) => {
        const server = createServer({ headersTimeout: 5000, requestTimeout: 5000 }, (req, res) => {
          res.setHeader('Cache-Control', 'no-store')
          res.setHeader('Referrer-Policy', 'no-referrer')
          res.setHeader('Connection', 'close')
          const path = req.url ?? ''
          const reject = () => res.writeHead(400).end()
          if (!current() || attempt.response || req.method !== 'GET' || req.headers.host !== `${host}:${port}` ||
              !path.startsWith('/auth/callback?') || path.length > 8192 || path.includes('#') ||
              (req.headers['sec-fetch-mode'] && req.headers['sec-fetch-mode'] !== 'navigate')) return reject()
          const query = new URLSearchParams(path.slice(path.indexOf('?')))
          const codes = query.getAll('code')
          const errors = query.getAll('error')
          if (query.getAll('state').length !== 1 || query.get('state') !== state || codes.length + errors.length !== 1 ||
              (codes.length && !validAuthCode(codes[0])) || (errors.length && !errors[0])) return reject()
          attempt.response = res
          attempt.denied = !codes.length
          for (const listener of attempt.listeners) listener.close()
          // A denial cancels the provider login without relaying its error details.
          void submit({ runner, token, id, state, ...(codes.length ? { code: codes[0] } : {}) }).then(
            () => this.drop(attempt, codes.length && allowed() ? 'connected' : 'unconfirmed'),
            () => this.drop(attempt)
          )
        })
        server.maxConnections = 8
        server.setTimeout(65_000)
        server.on('clientError', (_error, socket) => socket.destroy())
        attempt.listeners.push(server)
        await new Promise<void>((resolve, reject) => {
          server.once('error', reject)
          server.listen({ host: address, port, exclusive: true, ipv6Only: address === '::1' }, () => {
            server.off('error', reject)
            server.on('error', () => this.drop(attempt))
            if (!current()) server.close()
            resolve()
          })
        })
      }
      await listen('127.0.0.1')
      if (host === 'localhost' && current()) {
        try { await listen('::1') } catch (error) {
          if (!['EADDRNOTAVAIL', 'EAFNOSUPPORT'].includes((error as NodeJS.ErrnoException).code ?? '')) throw error
        }
      }
      if (!current()) throw new Error()
      await open(url)
    } catch {
      this.drop(attempt)
      throw new Error('Could not open Codex sign-in. Try a device code.')
    }
  }

  check(device?: string, result?: CodexLoginResult): void {
    const attempt = this.active
    if (!attempt) return
    if (!attempt.allowed()) this.drop(attempt)
    else if (device === attempt.device && result?.id === attempt.request.id && result.runner === attempt.request.runner)
      this.drop(attempt, result.state === 'expired' ? 'unconfirmed' : result.state)
  }

  confirming(device: string, request: CodexLoginRequest): boolean {
    const active = this.active
    return !!active?.response && active.allowed() && active.device === device && active.request.id === request.id &&
      active.request.token === request.token && active.request.runner === request.runner
  }

  close(device?: string, request?: CodexLoginRequest): void {
    const attempt = this.active
    if (!attempt || (device && attempt.device !== device)) return
    if (request && (attempt.request.id !== request.id || attempt.request.token !== request.token ||
        attempt.request.runner !== request.runner)) return
    this.drop(attempt)
  }

  private drop(attempt: Attempt, outcome: Outcome = 'unconfirmed'): void {
    if (this.active !== attempt) return
    this.active = undefined
    clearTimeout(attempt.timer)
    for (const server of attempt.listeners) {
      server.close()
      if (!attempt.response) server.closeAllConnections()
    }
    if (attempt.response) finishPage(attempt.response, attempt.denied ? 'failed' : outcome, attempt.hostName)
  }
}
