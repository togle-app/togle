import { randomBytes } from 'node:crypto'
import { MAX_FRAME_BYTES, type Box } from './courier-protocol'
import { TASK_REPORT_WAIT_MS, type TaskListCurrent, type TaskListDelta, type TaskListReport } from './task-changes'

export type DeliveryStamp = { stream: string; sequence: number }
export type TaskDeliveryNote = (TaskListReport | TaskListDelta | TaskListCurrent) & { delivery?: DeliveryStamp }
export type TaskDeliveryAck = { kind: 'task-delivery-ack'; delivery: DeliveryStamp; appliedAt?: number }
export type TaskDeliveryFeatures = { taskDelivery?: 2; taskReportAck?: true; deviceMailbox?: 1 }
export const TASK_DELIVERY_FEATURES = { taskDelivery: 2, taskReportAck: true, deviceMailbox: 1 } as const
export type TaskDeliveryOptions = { replay: boolean; report?: { at: number; confirm: () => void } }

export function isTaskDeliveryNote(note: { kind: string }): note is TaskDeliveryNote {
  return note.kind === 'tasks' || note.kind === 'task-changes' || note.kind === 'tasks-current'
}

function readStamp(value: unknown): DeliveryStamp | undefined {
  if (!value || typeof value !== 'object') return
  const { stream, sequence } = value as Partial<DeliveryStamp>
  if (typeof stream === 'string' && /^[A-Za-z0-9_-]{16}$/.test(stream) &&
      typeof sequence === 'number' && Number.isSafeInteger(sequence) && sequence > 0) return { stream, sequence }
}

const RETRY_MS = 800
const KEEP_MS = 15_000
const PENDING_PER_PEER = 4
const PENDING_TOTAL = 24
const RECEIVED_WINDOW = 128
const RECEIVED_STREAMS = 4

type Pending = {
  mail?: true
  resend?: () => void
  confirm: (applied: boolean) => void
  reportAt?: number
  retry?: ReturnType<typeof setTimeout>
  expire: ReturnType<typeof setTimeout>
}
type Received = { latest: number; sequences: number[] }
type Peer = {
  enabled?: true
  mailbox?: true
  confirmsReports?: true
  stream?: string
  sequence: number
  pending: Map<number, Pending>
  received: Map<string, Received>
}

/** A short mailbox on the sender. Each peer acknowledges the sequence it received. */
export class TaskDelivery {
  private readonly peers = new Map<string, Peer>()
  private pending = 0

  private peer(device: string): Peer {
    let peer = this.peers.get(device)
    if (!peer) {
      peer = { sequence: 0, pending: new Map(), received: new Map() }
      this.peers.set(device, peer)
    }
    return peer
  }

  advertise(device: string, capable: boolean, confirmsReports = false): void {
    if (!capable) {
      const peer = this.peers.get(device)
      if (!peer) return
      peer.enabled = undefined
      peer.confirmsReports = undefined
      for (const sequence of peer.pending.keys()) this.remove(peer, sequence)
      return
    }
    const peer = this.peer(device)
    peer.confirmsReports = confirmsReports ? true : undefined
    if (peer.enabled) return
    peer.enabled = true
    for (const note of peer.pending.values()) note.resend?.()
  }

  canConfirmReports(device: string): boolean {
    return this.peers.get(device)?.confirmsReports === true
  }

  advertiseMailbox(device: string, capable: boolean): void {
    const peer = capable ? this.peer(device) : this.peers.get(device)
    if (!peer) return
    peer.mailbox = capable ? true : undefined
    if (!capable) for (const [sequence, pending] of peer.pending) {
      if (pending.mail) this.remove(peer, sequence)
    }
  }

  /** Wait for an authenticated capability advertisement on the new connection. */
  suspend(device?: string): void {
    if (device === undefined) {
      for (const peer of this.peers.values()) peer.enabled = undefined
    } else {
      const peer = this.peers.get(device)
      if (peer) peer.enabled = undefined
    }
  }

  forget(device: string): void {
    const peer = this.peers.get(device)
    if (!peer) return
    for (const sequence of peer.pending.keys()) this.remove(peer, sequence)
    this.peers.delete(device)
  }

  clear(): void {
    for (const device of this.peers.keys()) this.forget(device)
  }

  forgetRemoved(removed: (device: string) => boolean): void {
    for (const device of this.peers.keys()) if (removed(device)) this.forget(device)
  }

  /** On retries the sender may reuse the first box or seal the same delivery stamp with its current keys. */
  send(device: string, seal: (delivery?: DeliveryStamp, previous?: Box) => Box, transmit: (box: Box) => Promise<void>, allowed: () => boolean,
    { replay, report }: TaskDeliveryOptions = { replay: true }): Promise<void> {
    const peer = this.peers.get(device)
    if (!peer?.enabled || (!replay && !report) || peer.pending.size >= PENDING_PER_PEER || this.pending >= PENDING_TOTAL)
      return transmit(seal())
    const stamp = this.stamp(peer)
    const box = seal(stamp)
    if (box.box.length >= MAX_FRAME_BYTES) return transmit(box)
    const receipt = this.track(peer, stamp, () => transmit(seal(stamp, box)), allowed, { replay, report })
    const sent = transmit(box)
    return Promise.race([report ? sent.then(() => receipt) : sent, receipt])
  }

  /** Keep a small response until the recipient's next authenticated connection. */
  mail(device: string, transmit: (stamp: DeliveryStamp) => Promise<void>, allowed: () => boolean): boolean {
    const peer = this.peers.get(device)
    if (!peer?.mailbox || peer.pending.size >= PENDING_PER_PEER || this.pending >= PENDING_TOTAL || !allowed()) return false
    const stamp = this.stamp(peer)
    const attempt = () => transmit(stamp)
    this.track(peer, stamp, attempt, allowed, { replay: true }, true)
    if (peer.enabled) void attempt().catch(() => undefined)
    return true
  }

  private stamp(peer: Peer): DeliveryStamp {
    return { stream: peer.stream ??= randomBytes(12).toString('base64url'), sequence: ++peer.sequence }
  }

  private track(peer: Peer, { sequence }: DeliveryStamp, transmit: () => Promise<void>, allowed: () => boolean,
    { replay, report }: TaskDeliveryOptions, mail?: true): Promise<void> {
    const expiresAt = Date.now() + KEEP_MS
    let settle!: () => void
    const receipt = new Promise<void>(resolve => { settle = resolve })
    const confirm = (applied: boolean) => {
      clearTimeout(wait)
      if (applied) report?.confirm()
      settle()
    }
    const resend = () => {
      if (!peer.enabled || !peer.pending.has(sequence)) return
      if (Date.now() >= expiresAt || !allowed()) return this.remove(peer, sequence)
      clearTimeout(retry)
      try { void transmit().catch(() => undefined) } catch { /* resume when the peer is ready */ }
    }
    const retry = replay ? setTimeout(resend, RETRY_MS) : undefined
    const expire = setTimeout(() => this.remove(peer, sequence), replay ? KEEP_MS : TASK_REPORT_WAIT_MS)
    // A live packet can be replayed after reconnecting, even after the sender stops waiting for its receipt.
    const wait = report && replay ? setTimeout(settle, TASK_REPORT_WAIT_MS) : undefined
    retry?.unref?.()
    expire.unref?.()
    wait?.unref?.()
    this.pending++
    peer.pending.set(sequence, { mail, resend: replay ? resend : undefined, confirm, reportAt: report?.at, retry, expire })
    return receipt
  }

  confirm(device: string, value: unknown, appliedAt?: unknown): void {
    const stamp = readStamp(value)
    const peer = this.peers.get(device)
    if (!stamp || peer?.stream !== stamp.stream) return
    const pending = peer.pending.get(stamp.sequence)
    if (!pending) return
    const applied = pending.reportAt !== undefined && pending.reportAt === appliedAt
    this.remove(peer, stamp.sequence, applied)
    // Once a newer report is current, older publications cannot help the reader catch up.
    if (applied) for (const [sequence, older] of peer.pending) {
      if (sequence < stamp.sequence && !older.mail) this.remove(peer, sequence)
    }
  }

  receive(device: string, value: unknown): { delivery: DeliveryStamp; first: boolean } | undefined {
    const stamp = readStamp(value)
    if (!stamp) return
    const { received } = this.peer(device)
    let window = received.get(stamp.stream)
    if (!window) {
      window = { latest: 0, sequences: [] }
      received.set(stamp.stream, window)
      if (received.size > RECEIVED_STREAMS) received.delete(received.keys().next().value!)
    }
    if (stamp.sequence <= window.latest - RECEIVED_WINDOW) return
    const slot = stamp.sequence % RECEIVED_WINDOW
    const first = window.sequences[slot] !== stamp.sequence
    window.sequences[slot] = stamp.sequence
    window.latest = Math.max(window.latest, stamp.sequence)
    return { delivery: stamp, first }
  }

  private remove(peer: Peer, sequence: number, applied = false): void {
    const pending = peer.pending.get(sequence)
    if (!pending) return
    clearTimeout(pending.retry)
    clearTimeout(pending.expire)
    peer.pending.delete(sequence)
    this.pending--
    pending.confirm(applied)
  }
}
