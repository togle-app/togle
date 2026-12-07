import { randomBytes } from 'node:crypto'
import { phoneQueueToken } from './phone-queue-token'
import {
  expandSessionCursor, fillRecentReport, isChatCursor, requestChatUsageToken, type ChatCursor, type ChatFollowEvent, type PhoneQuery,
  type PhoneReport, type PhoneSessionReport
} from './phone-report'

export type ChatFollowQuery = Extract<PhoneQuery, { kind: 'session' }>
export type ChatUpdate = Extract<PhoneReport, { kind: 'session' }>
export type ChatFollowNote =
  | { kind: 'follow-chat'; id: string; at: number; query: ChatFollowQuery }
  | { kind: 'unfollow-chat'; id: string }
  | { kind: 'chat-update'; id: string; sequence: number; report: ChatUpdate }
  | { kind: 'chat-receipt'; id: string; sequence: number }
  | { kind: 'chat-ended'; id: string; error?: 'request-time' }

export const CHAT_FOLLOW_LEASE_MS = 90_000
const CHAT_FOLLOW_RENEW_MS = 55_000
const FIRST_REPORT_MS = 5_000

export const isChatFollowId = (value: unknown): value is string => typeof value === 'string' && /^[A-Za-z0-9_-]{16}$/.test(value)

function recentCursor(recent?: PhoneSessionReport): ChatCursor | null {
  const history = recent?.history
  const cursor = history?.cursor && { session: history.session, recorded: history.recorded, entries: history.cursor,
    token: history.token, compact: true as const }
  return isChatCursor(cursor) && cursor.entries.length === recent?.activity.length ? cursor : null
}

type View = {
  token: string
  device: string
  task: string
  desktop?: boolean
  allowed: () => boolean
  decode: (report: unknown, since: ChatCursor | null) => PhoneSessionReport | undefined
  update: (event: ChatFollowEvent) => void
}
type Following = View & {
  recent?: PhoneSessionReport
  since: ChatCursor | null
  id: string
  previousId?: string
  sequence: number
  timer?: ReturnType<typeof setTimeout>
}

/** A device follows one open conversation. Its latest accepted page is enough to reopen the feed. */
export class ChatFollower {
  private active?: Following

  constructor(private readonly send: (device: string, note: ChatFollowNote) => Promise<void>, private readonly now: () => number) {}

  open(view: View, recent?: PhoneSessionReport): boolean {
    if (!view.allowed()) return false
    this.close()
    const cached = recent?.task === view.task && !recent.history?.before ? recent : undefined
    const active = this.active = { ...view, recent: cached, since: null, id: '', sequence: 0 }
    this.request(active)
    return true
  }

  close(token?: string): void {
    const active = this.active
    if (!active || (token !== undefined && active.token !== token)) return
    this.active = undefined
    clearTimeout(active.timer)
    if (active.id) void this.send(active.device, { kind: 'unfollow-chat', id: active.id }).catch(() => undefined)
    if (active.previousId) void this.send(active.device, { kind: 'unfollow-chat', id: active.previousId }).catch(() => undefined)
  }

  check(): void {
    if (this.active && !this.active.allowed()) this.fail(this.active)
  }

  receive(device: string, note: Extract<ChatFollowNote, { kind: 'chat-update' | 'chat-ended' }>, receivedAt?: number): void {
    const active = this.active
    if (!active || active.device !== device || active.id !== note.id) return
    if (note.kind === 'chat-ended') return this.fail(active, note.error === 'request-time' ? note.error : undefined)
    if (!active.allowed() || !Number.isSafeInteger(note.sequence) || note.sequence <= 0) return
    const acknowledge = () => void this.send(device, { kind: 'chat-receipt', id: note.id, sequence: note.sequence }).catch(() => undefined)
    if (note.sequence === active.sequence) return acknowledge()
    if (note.sequence !== active.sequence + 1) return
    const expanded = expandSessionCursor(note.report, active.since)
    if (expanded?.queue === 'unchanged' && !active.recent?.queue) return this.fail(active)
    const report = active.decode(expanded?.queue === 'unchanged' ? { ...expanded, queue: active.recent?.queue } : expanded, active.since)
    if (!report?.history?.cursor || report.history.before) return this.fail(active)
    let recent: PhoneSessionReport
    try { recent = fillRecentReport(report, active.recent) } catch { return this.fail(active) }
    const since = recentCursor(recent)
    if (!since) return this.fail(active)
    active.sequence = note.sequence
    active.previousId = undefined
    active.recent = recent
    active.since = { ...since, usageToken: recent.usage.token }
    clearTimeout(active.timer)
    // A quiet feed also reconciles against the last cursor before the host's lease can expire.
    active.timer = setTimeout(() => this.request(active), CHAT_FOLLOW_RENEW_MS)
    active.timer.unref?.()
    acknowledge()
    active.update({ report: recent, receivedAt })
  }

  private request(active: Following): void {
    if (this.active !== active) return
    if (!active.allowed()) return this.fail(active)
    active.previousId = active.id || undefined
    const id = active.id = randomBytes(12).toString('base64url')
    active.sequence = 0
    active.since = recentCursor(active.recent)
    const usageToken = requestChatUsageToken(active.recent?.usage)
    if (active.since && usageToken) active.since.usageToken = usageToken
    const queue = active.recent?.queue
    const query: ChatFollowQuery = { kind: 'session', task: active.task, view: 'chat', ...(active.desktop ? { longReplies: true } : {}),
      since: active.since, cursorToken: true, ...(!active.since ? { livePreview: true } : {}), usageToken: usageToken ?? true,
      ...(queue ? { queueToken: phoneQueueToken(queue) } : {}) }
    active.timer = setTimeout(() => this.fail(active), FIRST_REPORT_MS)
    active.timer.unref?.()
    void this.send(active.device, { kind: 'follow-chat', id, at: this.now(), query }).catch(() => {
      if (active.id === id && !active.sequence) this.fail(active)
    })
  }

  private fail(active: Following, error?: 'request-time'): void {
    if (this.active !== active) return
    this.close(active.token)
    active.update({ error })
  }
}
