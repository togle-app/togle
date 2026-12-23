import { CHAT_FOLLOW_LEASE_MS, type ChatFollowNote, type ChatFollowQuery } from '@shared/chat-follow'
import { phoneQueueToken } from '@shared/phone-queue-token'
import { requestChatUsageToken } from '@shared/phone-report'
import { coalesceChatReads } from '@shared/reach-time'
import type { phoneReport } from './phone-report'

type Update = Extract<ChatFollowNote, { kind: 'chat-update' }>
const EXTERNAL_CHAT_REFRESH_MS = 1_500

type Watch = {
  device: string
  id: string
  query: ChatFollowQuery
  allowed: () => boolean
  read: (query: ChatFollowQuery, current: () => boolean) => ReturnType<typeof phoneReport>
  changes: ReturnType<typeof coalesceChatReads>
  busy: boolean
  dirty: boolean
  sequence: number
  revision?: string
  lease?: ReturnType<typeof setTimeout>
  pollTranscript?: true
  externalRead?: ReturnType<typeof setTimeout>
  pending?: {
    sequence: number; next: ChatFollowQuery; revision: string
    retry: ReturnType<typeof setTimeout>; expire: ReturnType<typeof setTimeout>
  }
}

/** Keep at most one conversation per viewer and wait for its receipt before advancing the cursor. */
export class ChatHost {
  private readonly viewers = new Map<string, Watch>()
  private readonly reading = new Map<string, number>()
  private readonly seen = new Map<string, number>()

  constructor(private readonly send: (device: string, note: ChatFollowNote) => Promise<void>) {}

  open(device: string, id: string, query: ChatFollowQuery, allowed: Watch['allowed'], read: Watch['read']): void {
    if (!this.remember(device, id)) return
    this.close(device)
    const watch: Watch = { device, id, query, allowed, read, busy: false, dirty: false, sequence: 0,
      changes: coalesceChatReads(() => { watch.dirty = true; this.publish(watch) }) }
    this.viewers.set(device, watch)
    this.renew(watch)
    watch.changes.request()
  }

  close(device: string, id?: string): void {
    if (id !== undefined) this.remember(device, id)
    const watch = this.viewers.get(device)
    if (!watch || (id !== undefined && watch.id !== id)) return
    this.viewers.delete(device)
    watch.changes.cancel()
    clearTimeout(watch.lease)
    clearTimeout(watch.externalRead)
    clearTimeout(watch.pending?.retry)
    clearTimeout(watch.pending?.expire)
  }

  clear(): void {
    for (const device of this.viewers.keys()) this.close(device)
  }

  changed(): void {
    this.check()
    for (const watch of this.viewers.values()) watch.changes.request(true)
  }

  check(): void {
    for (const watch of this.viewers.values()) if (!watch.allowed()) this.end(watch)
  }

  receipt(device: string, id: string, sequence: number): void {
    const watch = this.viewers.get(device)
    const pending = watch?.pending
    if (!watch || watch.id !== id || !pending || pending.sequence !== sequence) return
    if (!watch.allowed()) return this.end(watch)
    clearTimeout(pending.retry)
    clearTimeout(pending.expire)
    watch.pending = undefined
    watch.query = pending.next
    watch.revision = pending.revision
    this.renew(watch)
    this.publish(watch)
    this.checkExternalLater(watch)
  }

  /** Other programs and active native screens can append to the transcript
   * without changing the task state or emitting a message event. */
  private checkExternalLater(watch: Watch): void {
    if (!watch.pollTranscript || watch.busy || watch.pending || watch.dirty || watch.externalRead ||
        this.viewers.get(watch.device) !== watch) return
    watch.externalRead = setTimeout(() => {
      watch.externalRead = undefined
      watch.changes.request()
    }, EXTERNAL_CHAT_REFRESH_MS)
    watch.externalRead.unref?.()
  }

  private publish(watch: Watch): void {
    if (this.viewers.get(watch.device) !== watch || watch.busy || watch.pending || !watch.dirty) return
    if (!watch.allowed()) return this.end(watch)
    const reading = this.reading.get(watch.device) ?? 0
    if (reading >= 2) return
    clearTimeout(watch.externalRead)
    watch.externalRead = undefined
    this.reading.set(watch.device, reading + 1)
    watch.busy = true
    watch.dirty = false
    void this.readAndSend(watch).catch(() => this.end(watch)).finally(() => {
      watch.busy = false
      const remaining = (this.reading.get(watch.device) ?? 1) - 1
      if (remaining) this.reading.set(watch.device, remaining)
      else this.reading.delete(watch.device)
      const current = this.viewers.get(watch.device)
      if (current) {
        this.publish(current)
        this.checkExternalLater(current)
      }
    })
  }

  private async readAndSend(watch: Watch): Promise<void> {
    const current = () => this.viewers.get(watch.device) === watch && watch.allowed()
    const result = await watch.read(watch.query, current)
    if (this.viewers.get(watch.device) !== watch) return
    if (!watch.allowed() || result?.report.kind !== 'session' || !result.cursor) return this.end(watch)
    watch.pollTranscript = result.pollTranscript
    const { report, cursor } = result
    const queueToken = report.queue === 'unchanged' ? watch.query.queueToken : report.queue && phoneQueueToken(report.queue)
    const revision = JSON.stringify([cursor.token, report.history?.earlier, report.livePreview, report.model, report.runner,
      report.usage.token ?? report.usage, queueToken, report.progress])
    if (revision === watch.revision) return
    const next = { ...watch.query, since: cursor, usageToken: requestChatUsageToken(report.usage), queueToken, livePreview: undefined }
    const note: Update = { kind: 'chat-update', id: watch.id, sequence: ++watch.sequence, report }
    const send = () => {
      if (this.viewers.get(watch.device) !== watch) return
      if (!watch.allowed()) return this.end(watch)
      void this.send(watch.device, note).catch(() => undefined)
    }
    const retry = setTimeout(send, 1_000)
    const expire = setTimeout(() => this.end(watch), 5_000)
    retry.unref?.()
    expire.unref?.()
    watch.pending = { sequence: note.sequence, next, revision, retry, expire }
    if (report.livePreview) watch.dirty = true
    send()
  }

  private renew(watch: Watch): void {
    clearTimeout(watch.lease)
    watch.lease = setTimeout(() => this.end(watch), CHAT_FOLLOW_LEASE_MS)
    watch.lease.unref?.()
  }

  private remember(device: string, id: string): boolean {
    const now = Date.now()
    for (const [key, expires] of this.seen) {
      if (expires > now) break
      this.seen.delete(key)
    }
    const key = `${device}:${id}`
    if (this.seen.has(key)) return false
    // Reject previously seen opens even after a close overtakes one or a viewer reconnects.
    this.seen.set(key, now + 4 * 60_000)
    while (this.seen.size > 1_024) this.seen.delete(this.seen.keys().next().value!)
    return true
  }

  private end(watch: Watch): void {
    if (this.viewers.get(watch.device) !== watch) return
    this.close(watch.device)
    void this.send(watch.device, { kind: 'chat-ended', id: watch.id }).catch(() => undefined)
  }
}
