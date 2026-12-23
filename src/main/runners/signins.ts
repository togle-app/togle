import type { Backend } from './types'
import { changedLogin, type AgentLogin } from '@shared/agent-account'

export interface SessionAccounts {
  get(key: string): string | undefined
  remember(key: string, tag: string): void
  /** Only the local desktop can confirm a change to an existing binding. */
  replace?(key: string, previous: string, next: string): Promise<void>
}

/** Short-lived status for display. Every dispatch uses a new observation from
 * the actual worker. Concurrent status refreshes cannot replace a newer one. */
export class RunnerSignins {
  private observations = new WeakMap<Backend, { at: number; value: AgentLogin }>()
  private pending = new WeakMap<Backend, Promise<AgentLogin>>()
  private readonly bindings = new Map<string, string>()
  constructor(private readonly changed: (backend: Backend, previous?: AgentLogin) => void, private readonly book?: SessionAccounts) {}

  login(backend: Backend): AgentLogin | undefined { return this.observations.get(backend)?.value }

  async read(backend: Backend, fresh = false, folder?: string): Promise<AgentLogin> {
    if (!backend.account) return { state: 'unknown' }
    const saved = this.observations.get(backend)
    if (!fresh && saved && Date.now() - saved.at < 20_000) return saved.value
    // Serialize fresh checks. Multiple dispatches queued behind a status
    // probe must never supersede each other or inherit a different cwd.
    while (this.pending.has(backend)) {
      const running = this.pending.get(backend)!
      if (!fresh) return running
      await running
    }
    const request = this.probe(backend, folder)
    this.pending.set(backend, request)
    try {
      const observed = await request
      if (this.pending.get(backend) !== request) {
        if (fresh) throw new Error('The account is being checked. Try again.')
        return this.pending.get(backend) ?? this.login(backend) ?? { state: 'unknown' }
      }
      const previous = this.login(backend)
      this.observations.set(backend, { at: Date.now(), value: observed })
      if (previous?.state !== observed.state || previous?.tag !== observed.tag) this.changed(backend, previous)
      return observed
    } finally {
      if (this.pending.get(backend) === request) this.pending.delete(backend)
    }
  }

  private async probe(backend: Backend, folder?: string): Promise<AgentLogin> {
    try { return await backend.account!(folder) }
    catch { return { state: 'unknown' } }
  }

  origin(key: string): string | undefined { return this.bindings.get(key) ?? this.book?.get(key) }

  bind(key: string, login?: AgentLogin): void {
    if (!login?.tag || this.origin(key)) return
    this.bindings.set(key, login.tag)
    this.book?.remember(key, login.tag)
  }

  /** Ordinary bind/remember calls stay first-write-only. Do not enable
   * delivery under the new sign-in if saving the decision failed. */
  async replace(key: string, previous: string, next: string): Promise<void> {
    if (!previous || previous === next || this.origin(key) !== previous || !/^[a-f0-9]{32}$/.test(next))
      throw new Error(changedLogin)
    if (this.book) {
      if (!this.book.replace) throw new Error('Change accounts on the computer running Codex.')
      await this.book.replace(key, previous, next)
    }
    this.bindings.set(key, next)
  }

  async check(backend: Backend, expected?: string, folder?: string): Promise<AgentLogin> {
    const active = await this.read(backend, true, folder)
    if (expected !== undefined && (!expected || active.tag !== expected)) throw new Error(changedLogin)
    return active
  }

  status(key: string, backend?: Backend): { origin?: string; accountChanged?: true } {
    const origin = this.origin(key)
    if (!origin) return {}
    return { origin, ...(backend && this.login(backend)?.tag === origin ? {} : { accountChanged: true as const }) }
  }
}
