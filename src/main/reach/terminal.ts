import { MAX_TERMINAL_PANES } from '@shared/terminal-layout'
import { randomBytes } from 'node:crypto'
import { deflateRawSync, inflateRawSync } from 'node:zlib'
import { TERMINAL_CHUNK, TERMINAL_INPUT_WINDOW, TERMINAL_LEASE_MS, TERMINAL_SCREEN_BYTES, TERMINAL_SCREEN_CHUNK, TERMINAL_TIMED_OUT, type RemoteTerminalFrame, type RemoteTerminalRequest, type TerminalCursor, type TerminalSize } from '@shared/remote-terminal'
import { safeCut, TerminalModes } from '../runners/terminal-modes'
import type { TerminalSnapshot } from '../runners/types'
import { CourierError } from './link'

// Leave relay capacity for keystrokes, keepalives and other device traffic during a burst of output.
const TERMINAL_OUTPUT_INTERVAL_MS = 60
const TERMINAL_OUTPUT_BACKOFF_MS = 1_000
const TERMINAL_OUTPUT_WINDOW = 2
const TERMINAL_BACKLOG_LIMIT = 4 * TERMINAL_CHUNK

export interface HostedTerminal {
  firstReader?: boolean
  /** Someone only looks at it. They get the screen as it is, not what led to it, and each whole screen says how big it is. */
  watching?: true
  stream?: string
  active(): boolean
  read(): { text: string; end: number; start?: number }
  snapshot?(): Promise<TerminalSnapshot | undefined>
  onOutput?(listener: () => void): () => void
  size?(): TerminalSize
  write(text: string): void
  resize(cols: number, rows: number): void
  close(): void
}

type TerminalAccess = { terminal: HostedTerminal; allowed(): boolean; sized?: boolean }
type Sync = Extract<RemoteTerminalRequest, { op: 'sync' }>
type PendingSync = {
  request: Sync
  resolve: (frame: RemoteTerminalFrame) => void
  reject: (error: Error) => void
  timer: ReturnType<typeof setTimeout>
}
type PendingOutput = { next: number; sentAt: number; settle(): void }
type OutputReceipts = { applied: number; pending: PendingOutput[] }
type Output = {
  from: number
  sending: boolean
  awaitingKeep: boolean
  receipts?: OutputReceipts
  timer?: ReturnType<typeof setTimeout>
  send(frame: RemoteTerminalFrame): Promise<void>
  off(): void
}
type Lease = {
  device: string
  id: string
  access?: TerminalAccess
  sequence: number
  expires: number
  pending: Map<number, PendingSync>
  outputReceipts: boolean
  screenCompression: boolean
  output?: Output
  /** The size that a watcher was last told. */
  size?: TerminalSize
  timer?: ReturnType<typeof setTimeout>
}

function recentTerminalData(text: string): string {
  const tail = text.slice(-TERMINAL_CHUNK)
  // Start at a recent clear and cursor home when the program has redrawn its screen.
  const redraw = Math.max(0, tail.lastIndexOf('\x1b[2J\x1b[H'), tail.lastIndexOf('\x1b[H\x1b[2J'), tail.lastIndexOf('\x1bc'))
  let cut = safeCut(text, text.length - tail.length + redraw)
  const first = text.charCodeAt(cut)
  const previous = text.charCodeAt(cut - 1)
  if (first >= 0xdc00 && first <= 0xdfff && previous >= 0xd800 && previous <= 0xdbff) cut++
  const modes = new TerminalModes()
  modes.feed(text.slice(0, cut))
  return modes.restore() + text.slice(cut)
}

/** The phones that look at a terminal here, one terminal each. */
export class TerminalWatchers {
  private readonly watchers = new Map<string, TerminalHost>()

  of(device: string): TerminalHost | undefined {
    return this.watchers.get(device)
  }

  /** The phone looks at something else now, even when its last terminal was still opening. */
  start(device: string): TerminalHost {
    this.watchers.get(device)?.close()
    const watcher = new TerminalHost()
    this.watchers.set(device, watcher)
    return watcher
  }

  check(): void {
    for (const watcher of this.watchers.values()) watcher.check()
  }

  close(): void {
    for (const watcher of this.watchers.values()) watcher.close()
    this.watchers.clear()
  }
}

export function expandTerminalFrame(frame: RemoteTerminalFrame): RemoteTerminalFrame | undefined {
  if (!frame.compressed) return frame
  try {
    const data = inflateRawSync(Buffer.from(frame.data, 'base64'), { maxOutputLength: TERMINAL_SCREEN_BYTES }).toString('utf8')
    const { compressed: _compressed, ...view } = frame
    return { ...view, data }
  } catch { return undefined }
}

/** Concurrent panes share one controlling desktop. Each pane still acquires and
 * rechecks an individual agent terminal, with its own output and keyboard. */
export class DesktopTerminals {
  private readonly slots = Array.from({ length: MAX_TERMINAL_PANES }, () => new TerminalHost())

  openFor(device: string, pane = 0): TerminalHost {
    this.check()
    if (!Number.isInteger(pane) || !this.slots[pane]) throw new Error('Invalid terminal pane.')
    if (this.slots.some(slot => slot.controller && slot.controller !== device))
      throw new Error('A desktop is already using this host’s terminal.')
    return this.slots[pane]
  }

  forLease(lease: string): TerminalHost {
    // The primary also gives the normal expired-lease response for unknown IDs.
    return this.slots.find(slot => slot.recognizes(lease)) ?? this.slots[0]
  }

  check(): void { for (const slot of this.slots) slot.check() }
  close(): void { for (const slot of this.slots) slot.close() }
}

/** One remote desktop holds the keyboard on a host. Output is paged from the same buffer as the local terminal. */
export class TerminalHost {
  private held?: Lease
  private expired?: { device: string; id: string; until: number }
  private nextOutputAt = 0

  get controller(): string | undefined { return this.held?.device }
  recognizes(lease: string): boolean { return this.held?.id === lease || this.expired?.id === lease }

  async open(device: string, acquire: () => Promise<TerminalAccess>, cursor?: TerminalCursor, resume?: string,
    outputReceipts = false, screenCompression = false): Promise<RemoteTerminalFrame> {
    this.check()
    // An automatic reopen may only replace a recently expired lease. It must never take over an active terminal.
    if (resume !== undefined && (this.held || !this.canResume(device, resume)))
      throw new Error('The terminal could not reconnect. Open it again.')
    if (this.held?.device === device && this.held.access) this.close()
    if (this.held) throw new Error('A desktop is already using this host’s terminal.')
    this.expired = undefined
    const lease: Lease = { device, id: randomBytes(16).toString('base64url'), sequence: 0, expires: 0, pending: new Map(),
      outputReceipts, screenCompression }
    this.held = lease
    this.refresh(lease, 20_000)
    try {
      const access = await acquire()
      if (this.held !== lease) { access.terminal.close(); throw new Error('The terminal opening expired.') }
      lease.access = access
      this.check()
      if (this.held !== lease) throw new Error('Terminal access ended on the host.')
      this.refresh(lease)
      const stream = access.terminal.stream
      const from = cursor && cursor.stream === stream ? cursor.from : undefined
      const returning = from !== undefined || access.terminal.firstReader === false
      const frame = await this.resumeFrame(lease, from, access.terminal.watching && from === undefined ? 0 : returning ? TERMINAL_CHUNK : undefined)
      this.leaseOf(device, lease.id)
      return {
        ...frame, read: true, pipelined: true,
        ...(access.terminal.onOutput ? { streaming: true, watchOnSync: true, ...(outputReceipts ? { outputReceipts: true } : {}) } : {}),
        ...(access.sized ? { sized: true } : {}),
        ...(stream ? { stream } : {})
      }
    } catch (error) {
      if (this.held === lease) this.close()
      throw error
    }
  }

  private leaseOf(device: string, id: string): Lease & { access: TerminalAccess } {
    this.check()
    const lease = this.held
    if (!lease || !lease.access || lease.device !== device || lease.id !== id)
      throw new Error(this.canResume(device, id) ? TERMINAL_TIMED_OUT : 'Terminal access ended on the host.')
    return lease as Lease & { access: TerminalAccess }
  }

  read(device: string, request: Extract<RemoteTerminalRequest, { op: 'read' }>): RemoteTerminalFrame {
    const lease = this.leaseOf(device, request.lease)
    this.refresh(lease)
    return this.frame(lease, request.from)
  }

  watch(device: string, id: string, from: number, send: Output['send']): RemoteTerminalFrame {
    const lease = this.leaseOf(device, id)
    const terminal = lease.access.terminal
    if (!terminal.onOutput) throw new Error('Live terminal output is unavailable.')
    if (lease.output?.receipts && from < lease.output.receipts.applied) return { lease: id, next: from, end: from, data: '' }
    this.stopOutput(lease.output)
    const output: Output = {
      from, sending: false, awaitingKeep: false, send,
      ...(lease.outputReceipts ? { receipts: { applied: from, pending: [] } } : {}),
      off: terminal.onOutput(() => { void this.push(lease, output) })
    }
    lease.output = output
    this.refresh(lease)
    queueMicrotask(() => { void this.push(lease, output) })
    return { lease: id, next: from, end: from, data: '' }
  }

  keep(device: string, id: string, from: number, queued = false): RemoteTerminalFrame {
    const lease = this.leaseOf(device, id)
    const output = lease.output
    if (!output) throw new Error('Live terminal output ended on the host.')
    this.refresh(lease)
    const receipts = output.receipts
    if (receipts) {
      this.confirmOutput(output, from)
      const oldest = receipts.pending[0]
      // A keep can repair missing output or a lost receipt. Let a viewer with queued writes finish applying them.
      if (!queued && from === receipts.applied && oldest &&
          (output.awaitingKeep || performance.now() - oldest.sentAt >= TERMINAL_OUTPUT_BACKOFF_MS)) {
        // What was lost may have told a watcher the size. It gets the whole screen again.
        lease.size = undefined
        output.from = from
        output.awaitingKeep = false
        for (const pending of receipts.pending.splice(0)) pending.settle()
      }
      void this.push(lease, output)
    } else if (!output.sending && (output.awaitingKeep || from < output.from)) {
      output.from = from
      output.awaitingKeep = false
      void this.push(lease, output)
    }
    return { lease: id, next: from, end: from, data: '' }
  }

  receipt(device: string, id: string, from: number): void {
    this.check()
    const lease = this.held
    const output = lease?.output
    if (!lease || lease.device !== device || lease.id !== id || !output || !this.confirmOutput(output, from)) return
    this.refresh(lease)
    void this.push(lease, output)
  }

  private confirmOutput(output: Output, from: number): boolean {
    const receipts = output.receipts
    if (!receipts) return false
    const index = receipts.pending.findIndex(packet => packet.next === from)
    if (index < 0) return false
    receipts.applied = from
    for (const packet of receipts.pending.splice(0, index + 1)) packet.settle()
    if (!receipts.pending.length) output.awaitingKeep = false
    return true
  }

  private async push(lease: Lease, output: Output): Promise<void> {
    if (output.sending || output.awaitingKeep || output.timer || this.held !== lease || lease.output !== output) return
    const receipts = output.receipts
    if (receipts && receipts.pending.length >= TERMINAL_OUTPUT_WINDOW) return
    this.check()
    if (this.held !== lease) return
    const delay = Math.ceil(this.nextOutputAt - performance.now())
    if (delay > 0) {
      output.timer = setTimeout(() => {
        output.timer = undefined
        void this.push(lease, output)
      }, delay)
      output.timer.unref?.()
      return
    }
    output.sending = true
    const from = output.from
    let frame: RemoteTerminalFrame
    try {
      const size = lease.access?.terminal.watching && lease.access.terminal.size?.()
      // What was printed for another size does not fit on the watcher's screen. It starts again from the screen as it is now.
      const resized = size && (size.cols !== lease.size?.cols || size.rows !== lease.size.rows)
      const prepared = resized ? this.resumeFrame(lease, undefined, 0) : this.resumeFrame(lease, from, receipts ? TERMINAL_BACKLOG_LIMIT : undefined)
      frame = prepared instanceof Promise ? await prepared : prepared
    } catch {
      output.sending = false
      if (this.held === lease && lease.output === output) this.close()
      return
    }
    if (this.held !== lease || lease.output !== output || output.from !== from || (!frame.data && !frame.reset)) {
      output.sending = false
      if (output.from !== from) void this.push(lease, output)
      return
    }
    this.nextOutputAt = performance.now() + TERMINAL_OUTPUT_INTERVAL_MS
    const applied = receipts && new Promise<void>(resolve => {
      receipts.pending.push({ next: frame.next, sentAt: performance.now(), settle: resolve })
      output.from = frame.next
    })
    try {
      const sent = output.send(frame)
      if (applied) await Promise.race([sent, applied])
      else {
        await sent
        output.from = frame.next
      }
    } catch (error) {
      if (this.held !== lease || lease.output !== output) return
      if (frame.size) lease.size = undefined
      if (!receipts || receipts.pending.at(-1)?.next === frame.next) {
        if (error instanceof CourierError && error.fromRelay && error.code === 'too-many') {
          // The relay rejected the frame before forwarding it. Retry from the same offset after its rate window resets.
          this.nextOutputAt = Math.max(this.nextOutputAt, performance.now() + TERMINAL_OUTPUT_BACKOFF_MS)
          if (receipts) {
            receipts.pending.pop()?.settle()
            output.from = from
          }
        } else {
          output.awaitingKeep = true
          return
        }
      }
    } finally {
      output.sending = false
    }
    void this.push(lease, output)
  }

  private stopOutput(output?: Output): void {
    if (!output) return
    clearTimeout(output.timer)
    for (const packet of output.receipts?.pending.splice(0) ?? []) packet.settle()
    output.off()
  }

  async sync(device: string, request: Sync, send?: Output['send']): Promise<RemoteTerminalFrame> {
    const lease = this.leaseOf(device, request.lease)
    const ahead = request.sequence - lease.sequence
    if (ahead < 1 || ahead > TERMINAL_INPUT_WINDOW || lease.pending.has(request.sequence) || (request.watch && request.sequence !== 1))
      throw new Error('The terminal connection lost its place.')
    if (ahead > 1) return new Promise((resolve, reject) => {
      // The hosted relay can deliver concurrent messages out of order. Do not type later keys across a gap.
      const timer = setTimeout(() => { if (this.held === lease) this.close() }, 2_000)
      timer.unref?.()
      lease.pending.set(request.sequence, { request, resolve, reject, timer })
    })

    if (request.watch) {
      if (!send) throw new Error('Live terminal output is unavailable.')
      this.watch(device, lease.id, request.from, send)
    }
    const frame = this.apply(lease, request)
    while (this.held === lease) {
      const next = lease.pending.get(lease.sequence + 1)
      if (!next) break
      lease.pending.delete(next.request.sequence)
      clearTimeout(next.timer)
      void this.apply(lease, next.request).then(next.resolve, next.reject)
    }
    return frame
  }

  private async apply(lease: Lease, request: Sync): Promise<RemoteTerminalFrame> {
    const { terminal } = this.leaseOf(lease.device, lease.id).access
    lease.sequence = request.sequence
    try {
      if (request.size) terminal.resize(request.size.cols, request.size.rows)
      if (request.input) terminal.write(request.input)
      this.refresh(lease)
    } catch (error) {
      this.close()
      throw error
    }
    if (lease.output) return { lease: lease.id, next: request.from, end: request.from, data: '' }
    if (request.input) {
      // Give the PTY a chance to echo a key in the response that acknowledged it.
      await new Promise(resolve => setTimeout(resolve, 24))
      this.leaseOf(lease.device, lease.id)
    }
    return this.frame(lease, request.from)
  }

  release(device: string, id: string): void {
    if (this.held?.device === device && this.held.id === id) this.close()
    if (this.expired?.device === device && this.expired.id === id) this.expired = undefined
  }

  private canResume(device: string, id: string): boolean {
    return this.expired?.device === device && this.expired.id === id && this.expired.until > Date.now()
  }

  check(): void {
    const lease = this.held
    if (lease) this.checkLease(lease, lease.expires <= Date.now())
  }

  private checkLease(lease: Lease, expired: boolean): void {
    const access = lease.access
    if (access && (!access.allowed() || !access.terminal.active())) this.close()
    else if (expired) {
      this.close()
      if (access) this.expired = { device: lease.device, id: lease.id, until: Date.now() + TERMINAL_LEASE_MS }
    }
  }

  close(): void {
    const lease = this.held
    this.held = undefined
    this.expired = undefined
    if (lease) {
      clearTimeout(lease.timer)
      this.stopOutput(lease.output)
      for (const waiting of lease.pending.values()) {
        clearTimeout(waiting.timer)
        waiting.reject(new Error('Terminal access ended on the host.'))
      }
      lease.pending.clear()
      lease.access?.terminal.close()
    }
  }

  private refresh(lease: Lease, duration = TERMINAL_LEASE_MS): void {
    clearTimeout(lease.timer)
    lease.expires = Date.now() + duration
    lease.timer = setTimeout(() => { if (this.held === lease) this.checkLease(lease, true) }, duration)
    lease.timer.unref?.()
  }

  private resumeFrame(lease: Lease, from: number | undefined, limit?: number): RemoteTerminalFrame | Promise<RemoteTerminalFrame> {
    const terminal = lease.access!.terminal
    const printed = terminal.read()
    const start = printed.start ?? Math.max(0, printed.end - printed.text.length)
    const reset = from === undefined || from < start || from > printed.end
    const tooFar = limit !== undefined && printed.end - (reset ? start : from) > limit
    if (!terminal.snapshot || (!tooFar && (!reset || start === 0))) return this.frame(lease, from, limit, printed)
    return terminal.snapshot().then(snapshot => {
      this.leaseOf(lease.device, lease.id)
      if (snapshot && snapshot.end >= printed.end) {
        const screen = { lease: lease.id, next: snapshot.end, end: snapshot.end, reset: true, ...this.told(lease, snapshot.size) } as const
        if (snapshot.text.length <= TERMINAL_CHUNK) return { ...screen, data: snapshot.text }
        if (lease.screenCompression && Buffer.byteLength(snapshot.text) <= TERMINAL_SCREEN_BYTES) {
          const data = deflateRawSync(snapshot.text, { level: 3 }).toString('base64')
          if (data.length <= TERMINAL_SCREEN_CHUNK) return { ...screen, data, compressed: true }
        }
      }
      return this.frame(lease, from, limit)
    })
  }

  /** Someone who only looks is told the size with each whole screen. What follows is printed for that size. */
  private told(lease: Lease, size = lease.access!.terminal.size?.()): { size?: TerminalSize } {
    if (!lease.access!.terminal.watching || !size) return {}
    lease.size = size
    return { size }
  }

  private frame(lease: Lease, from: number | undefined, backlogLimit?: number, printed = lease.access!.terminal.read()): RemoteTerminalFrame {
    const { text, end, start = Math.max(0, end - text.length) } = printed
    const reset = from === undefined || from < start || from > end
    const at = reset ? start : from
    if (backlogLimit !== undefined && end - at > backlogLimit) {
      return { lease: lease.id, data: recentTerminalData(text), next: end, end, reset: true, ...this.told(lease) }
    }
    const prefix = Math.max(0, text.length - (end - start))
    const offset = prefix + at - start
    let count = Math.min(TERMINAL_CHUNK, end - at)
    const last = text.charCodeAt(offset + count - 1)
    if (at + count < end && last >= 0xd800 && last <= 0xdbff) count--
    return {
      lease: lease.id, next: at + count, end, data: (reset ? text.slice(0, prefix) : '') + text.slice(offset, offset + count),
      ...(reset ? { reset: true, ...this.told(lease) } : {}),
      ...(from === undefined && lease.access?.terminal.firstReader ? { reply: true } : {})
    }
  }
}
