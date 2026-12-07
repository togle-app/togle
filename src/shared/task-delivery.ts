import { randomBytes } from 'node:crypto'
import { MAX_FRAME_BYTES, type Box } from './courier-protocol'
import { TASK_REPORT_WAIT_MS, type TaskListCurrent, type TaskListDelta, type TaskListReport } from './task-changes'

export type DeliveryStamp = { stream: string; sequence: number }
export type TaskDeliveryNote = (TaskListReport | TaskListDelta | TaskListCurrent) & { delivery?: DeliveryStamp }
export type TaskDeliveryAck = { kind: 'task-delivery-ack'; delivery: DeliveryStamp; appliedAt?: number }
export type TaskDeliveryFeatures = { taskDelivery?: 2; taskReportAck?: true }
export const TASK_DELIVERY_FEATURES = { taskDelivery: 2, taskReportAck: true } as const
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
  resend?: () => void
  confirm: (applied: boolean) => void
  reportAt?: number
  retry?: ReturnType<typeof setTimeout>
  expire: ReturnType<typeof setTimeout>
}
type Received = { latest: number; sequences: number[] }
type Peer = {
  enabled?: true
  confirmsReports?: true
  stream?: string
  sequence: number
  pending: Map<number, Pending>
  received: Map<string, Received>
}

/** A short buffer of sealed task reports. The relay's reply and the peer's receipt are independent. */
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
    const stream = peer.stream ??= randomBytes(12).toString('base64url')
    const sequence = ++peer.sequence
    const stamp = { stream, sequence }
    const box = seal(stamp)
    if (box.box.length >= MAX_FRAME_BYTES) return transmit(box)
    const expiresAt = Date.now() + KEEP_MS
    let settle!: () => void
    const receipt = new Promise<void>(resolve => { settle = resolve })
    const confirm = (applied: boolean) => {
      if (applied) report?.confirm()
      settle()
    }
    const resend = () => {
      if (!peer.enabled || !peer.pending.has(sequence)) return
      if (Date.now() >= expiresAt || !allowed()) return this.remove(peer, sequence)
      clearTimeout(retry)
      // Keep the delivery receipt id, but seal under the current session after a reconnect.
      try { void transmit(seal(stamp, box)).catch(() => undefined) } catch { /* resume when the peer is ready */ }
    }
    const retry = replay ? setTimeout(resend, RETRY_MS) : undefined
    const expire = setTimeout(() => this.remove(peer, sequence), replay ? KEEP_MS : TASK_REPORT_WAIT_MS)
    // A live packet can be replayed after reconnecting, even after the sender stops waiting for its receipt.
    const wait = report && replay ? setTimeout(settle, TASK_REPORT_WAIT_MS) : undefined
    retry?.unref?.()
    expire.unref?.()
    wait?.unref?.()
    this.pending++
    peer.pending.set(sequence, { resend: replay ? resend : undefined, confirm, reportAt: report?.at, retry, expire })
    const sent = transmit(box)
    return Promise.race([report ? sent.then(() => receipt) : sent, receipt]).finally(() => clearTimeout(wait))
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
    if (applied) for (const sequence of peer.pending.keys()) {
      if (sequence < stamp.sequence) this.remove(peer, sequence)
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
