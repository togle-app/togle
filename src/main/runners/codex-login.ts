import { CODEX_DEVICE_PAGE, validDeviceCode } from '@shared/codex-login'
import { rec, type RpcPeer } from './jsonrpc'
import { codexCallback, finishCodexBrowser } from './codex-browser'

export type CodexChallenge = { completed: Promise<boolean> } & (
  | { userCode: string }
  | { authUrl: string; submit: (code: string) => Promise<void> }
)

/** One managed login per app-server. The provider owns polling, the token
 * exchange and credential storage. Login notifications are not thread events. */
export class CodexAccountLogin {
  private pending?: {
    loginId?: string
    early?: { id: string; ok: boolean }
    finish: (ok: boolean) => void
  }
  constructor(private readonly peer: RpcPeer) {}

  async start(signal: AbortSignal, method: 'browser' | 'device' = 'device'): Promise<CodexChallenge> {
    const unavailable = method === 'browser' ? 'Codex could not start browser sign-in.' : 'Codex could not start device sign-in.'
    if (this.pending || signal.aborted) throw new Error('This sign-in is unavailable. Try again.')
    let settle!: (success: boolean) => void
    const completed = new Promise<boolean>(resolve => { settle = resolve })
    const pending: NonNullable<CodexAccountLogin['pending']> = {
      finish: success => {
        if (this.pending !== pending) return
        this.pending = undefined
        signal.removeEventListener('abort', cancel)
        settle(success)
      }
    }
    const cancel = () => {
      if (pending.loginId) this.cancel(pending.loginId)
      pending.finish(false)
    }
    this.pending = pending
    signal.addEventListener('abort', cancel, { once: true })
    try {
      // Do not replace an existing account, including an API-key account,
      // based on a stale task status or an old report from the server.
      const status = rec(await this.peer.request('account/read', { refreshToken: false }, 5_000))
      if (status.account !== null || status.requiresOpenaiAuth !== true || signal.aborted || this.pending !== pending)
        throw new Error(unavailable)
      const type = method === 'browser' ? 'chatgpt' : 'chatgptDeviceCode'
      const result = rec(await this.peer.request('account/login/start', { type }, 15_000))
      const id = result.loginId
      if (typeof id !== 'string' || !id || id.length > 128) throw new Error(unavailable)
      pending.loginId = id
      if (signal.aborted || this.pending !== pending || result.type !== type) throw new Error(unavailable)
      let login: CodexChallenge
      if (method === 'browser') {
        const { authUrl } = result
        const callback = codexCallback(authUrl)
        if (typeof authUrl !== 'string' || !callback) throw new Error(unavailable)
        login = { authUrl, completed, submit: code => finishCodexBrowser(callback, code, signal) }
      } else {
        if (result.verificationUrl !== CODEX_DEVICE_PAGE || !validDeviceCode(result.userCode)) throw new Error(unavailable)
        login = { userCode: result.userCode, completed }
      }
      if (pending.early?.id === id) pending.finish(pending.early.ok)
      return login
    } catch {
      if (pending.loginId) this.cancel(pending.loginId)
      pending.finish(false)
      // Raw provider errors can include sign-in data.
      throw new Error(unavailable)
    }
  }

  completed(params: Record<string, unknown>): void {
    const pending = this.pending
    const id = params.loginId
    if (!pending || typeof id !== 'string' || !id || id.length > 128) return
    // The RPC reply and a fast failure can be decoded in one stream read,
    // before the awaiting start() continuation has stored its login ID.
    if (!pending.loginId) pending.early = { id, ok: params.success === true }
    else if (pending.loginId === id) pending.finish(params.success === true)
  }

  closed(): void { this.pending?.finish(false) }

  private cancel(loginId: string): void {
    void this.peer.request('account/login/cancel', { loginId }, 5_000).catch(() => undefined)
  }
}
