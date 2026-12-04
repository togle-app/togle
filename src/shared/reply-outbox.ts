import { isDeviceId } from './courier-protocol'
import type { QueuedRemoteReply, RemoteAct, RemoteReplyConfirmation } from './reach'
import { attachmentId } from './remote-attachments'
import type { PhoneDelivery } from './phone-report'

type Message = Extract<RemoteAct, { what: 'send-message' }>
type StoredReply = Omit<QueuedRemoteReply, 'state'> & { began?: number }
type Readiness = 'ready' | 'wait' | 'denied'
interface ReplyStore {
  read<T>(name: string): Promise<T | null>
  write(name: string, value: unknown): Promise<void>
}
export const OUTBOX_FILE = 'reach-reply-outbox'
const LIMIT = 60
const RECEIPT_WINDOW = 24 * 60 * 60_000
const CONFIRMATION_MS = 30_000

/** A host's negative reply is final. A transport failure can be retried with the original request ID. */
export class RemoteReplyRefused extends Error {}

export class RemoteActionUnconfirmed extends Error {
  constructor(device: string) { super(`Togle lost its connection to ${device} before confirming the result.`) }
}

function valid(reply: StoredReply): boolean {
  return !!reply && isDeviceId(reply.device) && attachmentId(reply.id) && typeof reply.task === 'string' && !!reply.task && reply.task.length <= 200 &&
    typeof reply.text === 'string' && !!reply.text.trim() && reply.text.length <= 4_000 && !/[\x00-\x08\x0b\x0c\x0e-\x1f\x7f-\x9f]/.test(reply.text) &&
    (reply.quote === undefined || (typeof reply.quote === 'string' && reply.quote.length <= 500)) && Number.isSafeInteger(reply.at) &&
    (reply.began === undefined || Number.isSafeInteger(reply.began)) && (reply.error === undefined || typeof reply.error === 'string')
}

export class ReplyOutbox {
  private entries: StoredReply[] = []
  private writing: Promise<void> = Promise.resolve()
  private readonly busy = new Set<string>()
  private readonly pendingWake = new Set<string>()
  private readonly sending = new Set<string>()
  private readonly retries = new Map<string, ReturnType<typeof setTimeout>>()
  private readonly recent = new Map<string, { confirmation: RemoteReplyConfirmation; timer: ReturnType<typeof setTimeout> }>()
  private stopped = false
  private readable = false

  constructor(private readonly store: ReplyStore, private readonly now: () => number, private readonly changed: () => void,
    private readonly readiness: (device: string, task: string) => Readiness,
    private readonly send: (device: string, message: Message) => Promise<PhoneDelivery | undefined>) {}

  get available(): boolean { return this.readable && !this.stopped }

  async load(): Promise<void> {
    const saved = await this.store.read<StoredReply[]>(OUTBOX_FILE)
    if (saved !== null && (!Array.isArray(saved) || !saved.every(valid))) throw new Error('Couldn’t read queued replies.')
    this.entries = saved ?? []
    this.readable = true
  }

  list(device?: string, task?: string): QueuedRemoteReply[] {
    return this.entries.filter(reply => (!device || reply.device === device) && (!task || reply.task === task)).map(({ began: _began, ...reply }) => ({
      ...reply, state: reply.error ? 'failed' : this.sending.has(reply.id) ? 'sending' : 'waiting'
    }))
  }

  confirmations(): RemoteReplyConfirmation[] {
    const since = this.now() - CONFIRMATION_MS
    return [...this.recent.values()].map(({ confirmation }) => confirmation).filter(confirmation => confirmation.at > since)
  }

  /** A reply already sent must keep the timestamp from its first attempt. */
  async add(device: string, message: Message, began?: number): Promise<void> {
    const { id, task, text, quote } = message
    const reply = { device, task, id, text, quote, at: began ?? this.now(), began }
    if (!valid(reply)) throw new Error('This reply could not be queued.')
    await this.update(entries => {
      const existing = entries.find(item => item.id === id)
      if (existing?.device === device && existing.task === task && existing.text === text && existing.quote === quote &&
        (began === undefined || existing.began === began)) return entries
      if (existing) throw new Error('Compose this reply again.')
      if (entries.length >= LIMIT) throw new Error('The reply queue is full. Remove a queued reply first.')
      const later = began === undefined ? -1 : entries.findIndex(entry => entry.device === device && entry.began === undefined && entry.at > began)
      return later < 0 ? [...entries, reply] : [...entries.slice(0, later), reply, ...entries.slice(later)]
    })
    if (began !== undefined && this.readiness(device, task) === 'ready') this.retry(device)
    else this.wake(device)
  }

  async remove(device: string, id: string): Promise<void> {
    await this.update(entries => {
      if (this.sending.has(id)) throw new Error('Wait for the reply to finish sending.')
      return entries.filter(entry => entry.device !== device || entry.id !== id)
    })
  }

  async discard(device?: string): Promise<void> {
    await this.update(entries => entries.filter(entry => device !== undefined && entry.device !== device), () => {
      for (const [key, { confirmation }] of this.recent) {
        if (device === undefined || confirmation.device === device) this.clearConfirmation(key)
      }
    })
  }

  wake(device: string): void {
    if (this.stopped || !this.readable || this.retries.has(device)) return
    if (!this.entries.some(reply => reply.device === device && !reply.error)) return
    if (this.busy.has(device)) { this.pendingWake.add(device); return }
    this.busy.add(device)
    void this.flush(device).catch(() => this.retry(device)).finally(() => {
      this.busy.delete(device)
      if (this.pendingWake.delete(device)) this.wake(device)
    })
  }

  stop(): Promise<void> {
    this.stopped = true
    for (const timer of this.retries.values()) clearTimeout(timer)
    this.retries.clear()
    for (const key of this.recent.keys()) this.clearConfirmation(key)
    return this.writing
  }

  private retry(device: string): void {
    if (this.stopped || this.retries.has(device)) return
    const timer = setTimeout(() => { this.retries.delete(device); this.wake(device) }, 5_000)
    timer.unref?.()
    this.retries.set(device, timer)
  }

  private async flush(device: string): Promise<void> {
    while (!this.stopped) {
      const entry = this.entries.find(reply => reply.device === device && !reply.error)
      if (!entry) return
      const { id, task, text, quote } = entry
      const ready = this.readiness(device, task)
      if (ready === 'wait') return
      if (ready === 'denied' || (entry.began !== undefined && entry.began + RECEIPT_WINDOW <= this.now())) {
        await this.fail(id, ready === 'denied' ? 'The device is no longer accepting replies for this session.' : 'Delivery could not be confirmed. Check the conversation before sending again.')
        continue
      }
      this.sending.add(id)
      this.changed()
      try {
        const createdAt = entry.began ?? this.now()
        if (entry.began === undefined) await this.update(entries => entries.map(reply => reply.id === id ? { ...reply, began: createdAt } : reply))
        if (this.stopped || this.readiness(device, task) !== 'ready') return
        const result = await this.send(device, { what: 'send-message', id, task, text, quote, createdAt })
        if (result !== 'sent' && result !== 'queued') throw new RemoteReplyRefused('Check the conversation before sending again.')
        await this.complete(entry, result)
      } catch (error) {
        if (error instanceof RemoteReplyRefused) await this.fail(id, error.message)
        else {
          // A fresh report after reconnect can release a reply with the same saved ID and timestamp.
          if (error instanceof RemoteActionUnconfirmed) this.wake(device)
          else this.retry(device)
          return
        }
      } finally {
        this.sending.delete(id)
        this.changed()
      }
    }
  }

  private complete({ device, task, id }: StoredReply, delivery: PhoneDelivery): Promise<void> {
    return this.update(entries => {
      const remaining = entries.filter(reply => reply.id !== id)
      return remaining.length === entries.length ? entries : remaining
    }, () => {
      if (this.stopped) return
      const key = `${device}:${task}`
      this.clearConfirmation(key)
      const timer = setTimeout(() => { this.recent.delete(key); this.changed() }, CONFIRMATION_MS)
      timer.unref?.()
      this.recent.set(key, { confirmation: { id, device, task, delivery, at: this.now() }, timer })
      if (this.recent.size > LIMIT) this.clearConfirmation(this.recent.keys().next().value!)
    })
  }

  private clearConfirmation(key: string): void {
    const entry = this.recent.get(key)
    if (entry) clearTimeout(entry.timer)
    this.recent.delete(key)
  }

  private fail(id: string, error: string): Promise<void> {
    return this.update(entries => entries.map(entry => entry.id === id ? { ...entry, error: error.slice(0, 240) } : entry))
  }

  private update(change: (entries: StoredReply[]) => StoredReply[], saved?: () => void): Promise<void> {
    const write = this.writing.then(async () => {
      if (!this.available) throw new Error('Queued replies are unavailable.')
      const next = change(this.entries)
      if (next === this.entries) return
      await this.store.write(OUTBOX_FILE, next)
      this.entries = next
      saved?.()
      this.changed()
    })
    this.writing = write.catch(() => undefined)
    return write
  }
}
