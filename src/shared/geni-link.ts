/** Geni lives on one desktop. These messages are only accepted inside an
 * authenticated device session. They never enter task delivery or the outbox. */
import { randomBytes } from 'node:crypto'
import { geniError, type GeniBadge, type GeniQuery, type GeniResponse } from './geni'
import { requestIsFresh, REQUEST_TIME_ERROR } from './reach-time'
import { isGeniResponse } from './geni-response'

export type GeniRequestNote =
  | { kind: 'geni-watch'; n: string; at: number }
  | { kind: 'geni-query'; n: string; at: number; watch: string; query: GeniQuery }
export type GeniReplyNote =
  | { kind: 'geni-state'; n: string; sequence: number; allowed: boolean; badge?: GeniBadge }
  | { kind: 'geni-error'; n: string; error: string }
  | { kind: 'geni-data'; n: string; index: number; parts: number; payload: string }
export type GeniNote = GeniRequestNote | GeniReplyNote

export type GeniService = {
  canUse(device: string): boolean
  badge?(device?: string): GeniBadge
  query(value: unknown, phone: string): Promise<GeniResponse>
}
type Send<N> = (device: string, note: N) => Promise<void>
const validId = (id: string) => typeof id === 'string' && /^[\da-f]{24}$/.test(id)
const newId = () => randomBytes(12).toString('hex')
const fresh = 120_000
// 72 KiB → 96 KiB base64 → ~128 KiB after encryption and envelope.
// Every part fits the 256 KiB relay frame. Reassemble UTF-8 before decoding.
const chunk = 72 * 1024
const maxParts = 48
const tooLarge = 'This desktop has too much data for one phone request. Narrow the request or use Geni on the desktop.'
const lost = 'Connection to this Geni ended. Reconnect before continuing.'
const denied = 'Allow this phone in Settings → Devices → Review Geni access on the desktop.'
const unconfirmed = 'The desktop didn’t confirm this change. Check Activity before trying again.'
type Subscription = { n: string; sequence: number; allowed?: boolean; pending: Set<string> }

export class GeniLinkHost {
  private readonly watchers = new Map<string, Subscription>()
  private service?: GeniService
  constructor(private readonly send: Send<GeniReplyNote>, private readonly authorised: (device: string) => boolean,
    private readonly now: () => number) {}

  register(service: GeniService): void {
    this.service = service
    this.changed(false)
  }

  /** Notify clients to refresh. Even a live status notification contains
   * no meeting state, agent text, access token, provider or profile. */
  changed(content = true): void {
    for (const [device, watch] of this.watchers) this.status(device, watch, content)
  }

  private allowed(device: string) { return this.authorised(device) && this.service?.canUse(device) === true }
  private status(device: string, w: Subscription, content: boolean, requested = false): void {
    const allowed = this.allowed(device)
    if (!requested && w.allowed === allowed && (!content || !allowed)) return
    w.allowed = allowed
    const sequence = ++w.sequence
    void this.send(device, { kind: 'geni-state', n: w.n, allowed, sequence, ...(allowed && this.service?.badge ? { badge: this.service.badge(device) } : {}) }).catch(() => {
      if (w.sequence === sequence) w.allowed = undefined
    })
  }

  close(device?: string): void { if (device) this.watchers.delete(device); else this.watchers.clear() }

  async receive(device: string, note: GeniRequestNote): Promise<void> {
    const { n, at } = note
    if (!validId(n) || !Number.isFinite(at)) return
    const fail = (error: string) => this.send(device, { kind: 'geni-error', n, error }).catch(() => {})
    if (!requestIsFresh(at, this.now(), fresh)) return fail(REQUEST_TIME_ERROR)
    if (note.kind === 'geni-watch') {
      const previous = this.watchers.get(device)
      // A manual check needs an answer even if access is still off. Ordinary
      // workspace activity remains invisible to a phone without permission.
      if (previous?.n === n) { this.status(device, previous, true, true); return }
      const w: Subscription = { n, sequence: 0, pending: new Set() }
      this.watchers.set(device, w)
      this.status(device, w, true)
      return
    }
    const watch = this.watchers.get(device)
    const service = this.service
    if (!watch || note.watch !== watch.n || !service || !this.allowed(device)) {
      if (watch) this.status(device, watch, false)
      return fail(denied)
    }
    if (watch.pending.has(n)) return
    if (watch.pending.size >= 8) return fail('Wait for pending Geni requests to finish.')
    const current = () => this.watchers.get(device) === watch && this.service === service && this.allowed(device)
    watch.pending.add(n)
    try {
      const answer = await service.query(note.query, device)
      if (!current()) return
      const bytes = Buffer.from(JSON.stringify(answer), 'utf8')
      const parts = Math.ceil(bytes.length / chunk)
      if (parts > maxParts) return fail(tooLarge)
      for (let index = 0; index < parts && current(); index++) {
        const payload = bytes.subarray(index * chunk, (index + 1) * chunk).toString('base64')
        await this.send(device, { kind: 'geni-data', n, index, parts, payload })
      }
    } catch (error) { if (current()) await fail(geniError(error)) }
    finally {
      watch.pending.delete(n)
      if (this.watchers.get(device) === watch) this.status(device, watch, false)
    }
  }
}

type Watch = { n: string; sequence: number; allowed?: boolean; at: number; badge?: GeniBadge }
type Pending = { device: string; op: GeniQuery['op']; resolve(result: GeniResponse): void; reject(error: Error): void
  timer: ReturnType<typeof setTimeout>; parts?: number; blocks: Map<number, Buffer> }
export class GeniLinkClient {
  private readonly watchers = new Map<string, Watch>()
  private readonly pending = new Map<string, Pending>()
  constructor(private readonly send: Send<GeniRequestNote>, private readonly connected: (device: string) => boolean,
    private readonly now: () => number, private readonly changed: () => void) {}

  state(device: string): { allowed: boolean; revision: number; badge?: GeniBadge } | undefined {
    const watch = this.watchers.get(device)
    if (watch?.allowed !== undefined && this.connected(device)) return { allowed: watch.allowed, revision: watch.sequence, ...(watch.badge ? { badge: watch.badge } : {}) }
  }

  /** Old desktops ignore the new note. Probe once per encrypted connection
   * and retry on a later task report if the response was lost. */
  watch(device: string, force = false): void {
    if (!this.connected(device)) return
    const prior = this.watchers.get(device)
    if (!force && prior && (prior.allowed !== undefined || prior.at > this.now() - 60_000)) return
    const w = prior ?? { n: newId(), sequence: 0, at: this.now() }
    w.at = this.now()
    this.watchers.set(device, w)
    void this.send(device, { kind: 'geni-watch', n: w.n, at: w.at }).catch(() => { w.at = 0 })
  }

  close(device?: string): void {
    if (device) this.watchers.delete(device)
    else this.watchers.clear()
    for (const [n, pending] of this.pending) if (!device || pending.device === device) {
      this.reject(n, pending.op === 'change' ? unconfirmed : lost)
    }
  }

  query(device: string, query: GeniQuery): Promise<GeniResponse> {
    const watch = this.watchers.get(device)
    if (!watch?.allowed || !this.connected(device)) return Promise.reject(new Error(watch?.allowed === false ? denied : lost))
    if (this.pending.size >= 8) return Promise.reject(new Error('Wait for pending Geni requests to finish.'))
    const n = newId()
    return new Promise((resolve, reject) => {
      const error = query.op === 'change' ? unconfirmed : 'The desktop did not respond. Check its connection and try again.'
      const timer = setTimeout(() => this.reject(n, error), query.op === 'ask' ? 190_000 : query.op === 'change' ? 95_000 : 25_000)
      timer.unref?.()
      this.pending.set(n, { device, resolve, reject, timer, op: query.op, blocks: new Map() })
      void this.send(device, { kind: 'geni-query', n, at: this.now(), watch: watch.n, query }).catch(() => this.reject(n, error))
    })
  }

  private reject(n: string, message: string): void {
    const pending = this.pending.get(n)
    if (!pending) return
    this.pending.delete(n)
    clearTimeout(pending.timer)
    pending.reject(new Error(message))
  }

  receive(device: string, note: GeniReplyNote): void {
    if (!validId(note.n) || !this.connected(device)) return
    const watch = this.watchers.get(device)
    if (!watch) return
    if (note.kind === 'geni-state') {
      if (watch.n !== note.n || !Number.isSafeInteger(note.sequence) || watch.sequence >= note.sequence ||
          typeof note.allowed !== 'boolean') return
      watch.allowed = note.allowed
      watch.sequence = note.sequence
      const badge = note.badge
      watch.badge = note.allowed && badge && ['online', 'paused', 'offline'].includes(badge.status) &&
        Number.isSafeInteger(badge.count) && badge.count >= 0 ? { status: badge.status, count: Math.min(badge.count, 1000) } : undefined
      if (!watch.allowed) for (const [n, p] of this.pending) if (p.device === device) this.reject(n, denied)
      this.changed()
      return
    }
    const { n } = note
    const read = this.pending.get(n)
    if (!watch.allowed || read?.device !== device) return
    if (note.kind === 'geni-error') return this.reject(n, typeof note.error === 'string' ? note.error.slice(0, 600) : lost)
    const { index, parts, payload } = note
    const invalid = () => this.reject(n, 'Couldn’t read the desktop response. Check for a Togle update.')
    if (!Number.isInteger(parts) || parts < 1 || parts > maxParts || read.parts !== undefined && read.parts !== parts ||
        !Number.isInteger(index) || index < 0 || index >= parts ||
        typeof payload !== 'string' || payload.length < 4 || payload.length > chunk * 4 / 3 ||
        !/^[a-zA-Z0-9+/]+=*$/.test(payload) || payload.length % 4 !== 0) return invalid()
    if (read.blocks.has(index)) return
    read.parts = parts
    try {
      read.blocks.set(index, Buffer.from(payload, 'base64'))
      if (read.blocks.size !== parts) return
      const bytes = Buffer.concat(Array.from({ length: parts }, (_, i) => read.blocks.get(i)!))
      const answer: unknown = JSON.parse(bytes.toString('utf8'))
      if (!isGeniResponse(answer) || answer.op !== read.op) return invalid()
      this.pending.delete(n)
      clearTimeout(read.timer)
      read.resolve(answer)
    } catch { invalid() }
  }
}
