import { randomBytes } from 'node:crypto'
import { MAX_FRAME_BYTES, type Box } from './courier-protocol'
import type { TaskListDelta, TaskListReport } from './task-changes'

export type DeliveryStamp = { stream: string; sequence: number }
export type TaskDeliveryNote = (TaskListReport | TaskListDelta) & { delivery?: DeliveryStamp }
export type TaskDeliveryAck = { kind: 'task-delivery-ack'; delivery: DeliveryStamp }

export function isTaskDeliveryNote(note: { kind: string }): note is TaskDeliveryNote {
  return note.kind === 'tasks' || note.kind === 'task-changes'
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
  resend: () => void
  confirm: () => void
  retry: ReturnType<typeof setTimeout>
  expire: ReturnType<typeof setTimeout>
}
type Received = { latest: number; sequences: number[] }
type Peer = {
  enabled?: true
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

  advertise(device: string, capable: boolean): void {
    if (!capable) {
      const peer = this.peers.get(device)
      if (!peer) return
      peer.enabled = undefined
      for (const sequence of peer.pending.keys()) this.remove(peer, sequence)
      return
    }
    const peer = this.peer(device)
    if (peer.enabled) return
    peer.enabled = true
    for (const note of peer.pending.values()) note.resend()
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

  send(device: string, seal: (delivery?: DeliveryStamp) => Box, transmit: (box: Box) => Promise<void>, allowed: () => boolean): Promise<void> {
    const peer = this.peers.get(device)
    if (!peer?.enabled || peer.pending.size >= PENDING_PER_PEER || this.pending >= PENDING_TOTAL)
      return transmit(seal())
    const stream = peer.stream ??= randomBytes(12).toString('base64url')
    const sequence = ++peer.sequence
    const box = seal({ stream, sequence })
    if (box.box.length >= MAX_FRAME_BYTES) return transmit(box)
    const expiresAt = Date.now() + KEEP_MS
    let confirm!: () => void
    const confirmed = new Promise<void>(resolve => { confirm = resolve })
    const resend = () => {
      if (!peer.enabled || !peer.pending.has(sequence)) return
      if (Date.now() >= expiresAt || !allowed()) return this.remove(peer, sequence)
      clearTimeout(retry)
      void transmit(box).catch(() => undefined)
    }
    const retry = setTimeout(resend, RETRY_MS)
    const expire = setTimeout(() => this.remove(peer, sequence), KEEP_MS)
    retry.unref?.()
    expire.unref?.()
    this.pending++
    peer.pending.set(sequence, { resend, confirm, retry, expire })
    return Promise.race([transmit(box), confirmed])
  }

  confirm(device: string, value: unknown): void {
    const stamp = readStamp(value)
    const peer = this.peers.get(device)
    if (!stamp || peer?.stream !== stamp.stream) return
    const pending = peer.pending.get(stamp.sequence)
    if (!pending) return
    this.remove(peer, stamp.sequence)
    pending.confirm()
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

  private remove(peer: Peer, sequence: number): void {
    const pending = peer.pending.get(sequence)
    if (!pending) return
    clearTimeout(pending.retry)
    clearTimeout(pending.expire)
    peer.pending.delete(sequence)
    this.pending--
  }
}
