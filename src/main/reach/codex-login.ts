import { CODEX_LOGIN_MS, validDeviceCode, type CodexLoginRequest, type CodexLoginResult } from '@shared/codex-login'
import type { CodexChallenge } from '../runners/codex-login'
import { codexCallback, validAuthCode } from '../runners/codex-browser'

export type CodexCallbackReply = Pick<CodexLoginRequest, 'id' | 'token' | 'runner'> & {
  state: string
  code?: string // omitted for an explicit browser denial
}

type Attempt = {
  device: string
  request: CodexLoginRequest
  allowed: () => boolean
  controller: AbortController
  timer: NodeJS.Timeout
  browser?: { state: string; submit: (code: string) => Promise<void>; answer?: (ok: boolean) => void }
}

type Launch = (runner: string, signal: AbortSignal, method: 'browser' | 'device') => Promise<CodexChallenge>

/** A headless host has one managing desktop. Only direct replies carry a
 * challenge. Task reports carry just the final outcome. */
export class ServerCodexLogin {
  private active?: Attempt
  private outcome?: { device: string; token: string; result: CodexLoginResult }
  private cancelled?: string

  constructor(private readonly changed: () => void) {}

  result(device: string, token: string): CodexLoginResult | undefined {
    const row = this.outcome
    if (row?.device === device && row.token === token) return row.result
  }

  async request(device: string, request: CodexLoginRequest, launch: Launch, allowed: () => boolean): Promise<string | undefined> {
    const { id, runner, token } = request
    const current = this.active
    if (!allowed()) throw new Error('Codex sign-in is unavailable.')
    if (request.action === 'cancel') {
      // A cancel can arrive while the start is still checking access.
      this.cancelled = id
      if (current?.device === device && current.request.id === id &&
          current.request.runner === runner && current.request.token === token) this.drop(current)
      return
    }
    if (current || this.cancelled === id) throw new Error('Codex sign-in is unavailable.')
    const controller = new AbortController()
    const timer = setTimeout(() => this.finish(attempt, 'expired'), CODEX_LOGIN_MS)
    timer.unref()
    const attempt: Attempt = this.active = { device, request, allowed, controller, timer }
    this.outcome = undefined
    try {
      const browser = request.action === 'browser'
      const login = await launch(runner, controller.signal, browser ? 'browser' : 'device')
      if (this.active !== attempt || !allowed()) throw new Error()
      let challenge: string
      if ('authUrl' in login) {
        const callback = codexCallback(login.authUrl)
        if (!browser || !callback) throw new Error()
        attempt.browser = { state: callback.state, submit: login.submit }
        challenge = login.authUrl
      } else {
        if (browser || !validDeviceCode(login.userCode)) throw new Error()
        challenge = login.userCode
      }
      void login.completed.then(
        ok => this.finish(attempt, ok ? 'connected' : 'failed'),
        () => this.finish(attempt, 'failed')
      )
      return challenge
    } catch {
      this.drop(attempt)
      throw new Error('Codex could not start sign-in.')
    }
  }

  /** An HTTP response alone never proves success. Wait for the matching
   * app-server notification and a fresh account read from the selected profile. */
  async callback(device: string, reply: CodexCallbackReply): Promise<boolean> {
    const attempt = this.active
    const browser = attempt?.browser
    if (!attempt || !browser || browser.answer || device !== attempt.device || !attempt.allowed() ||
        reply.token !== attempt.request.token || reply.runner !== attempt.request.runner ||
        reply.id !== attempt.request.id || reply.state !== browser.state) return false
    if (reply.code === undefined) {
      this.finish(attempt, 'failed')
      return false
    }
    if (!validAuthCode(reply.code)) return false
    clearTimeout(attempt.timer)
    attempt.timer = setTimeout(() => this.finish(attempt, 'expired'), 40_000)
    attempt.timer.unref()
    const confirmed = new Promise<boolean>(resolve => { browser.answer = resolve })
    // The CLI may close its listener as soon as it stores the account.
    // A lost HTTP response must not overrule the login notification or
    // cause the one-time code to be submitted again.
    void browser.submit(reply.code).catch(() => undefined)
    return confirmed
  }

  check(): void {
    if (this.active && !this.active.allowed()) this.drop(this.active)
  }

  close(device?: string): void {
    if (this.active && (!device || device === this.active.device)) this.drop(this.active)
    if (!device || device === this.outcome?.device) this.outcome = undefined
  }

  private drop(attempt: Attempt, connected = false): void {
    if (this.active !== attempt) return
    this.active = undefined
    clearTimeout(attempt.timer)
    attempt.browser?.answer?.(connected)
    attempt.controller.abort()
  }

  private finish(attempt: Attempt, state: CodexLoginResult['state']): void {
    if (this.active !== attempt) return
    const allowed = attempt.allowed()
    this.drop(attempt, allowed && state === 'connected')
    if (!allowed) return
    const { id, runner, token } = attempt.request
    this.outcome = { device: attempt.device, token, result: { id, runner, state } }
    this.changed()
  }
}
