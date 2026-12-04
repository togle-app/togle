import { randomBytes } from 'node:crypto'
import { TERMINAL_CHUNK, TERMINAL_INPUT_WINDOW, TERMINAL_LEASE_MS, TERMINAL_TIMED_OUT, type RemoteTerminalFrame, type RemoteTerminalRequest, type TerminalCursor } from '@shared/remote-terminal'
import { safeCut, TerminalModes } from '../runners/terminal-modes'
import { CourierError } from './link'

// Leave relay capacity for keystrokes, keepalives and other device traffic during a burst of output.
const TERMINAL_OUTPUT_INTERVAL_MS = 60
const TERMINAL_OUTPUT_BACKOFF_MS = 1_000

export interface HostedTerminal {
  firstReader?: boolean
  stream?: string
  active(): boolean
  read(): { text: string; end: number; start?: number }
  onOutput?(listener: () => void): () => void
  write(text: string): void
  resize(cols: number, rows: number): void
  close(): void
}

type TerminalAccess = { terminal: HostedTerminal; allowed(): boolean }
type Sync = Extract<RemoteTerminalRequest, { op: 'sync' }>
type PendingSync = {
  request: Sync
  resolve: (frame: RemoteTerminalFrame) => void
  reject: (error: Error) => void
  timer: ReturnType<typeof setTimeout>
}
type Output = {
  from: number
  sending: boolean
  awaitingKeep: boolean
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
  output?: Output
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

/** One remote desktop holds the keyboard on a host. Output is paged from the same buffer as the local terminal. */
export class TerminalHost {
  private held?: Lease
  private expired?: { device: string; id: string; until: number }
  private nextOutputAt = 0

  async open(device: string, acquire: () => Promise<TerminalAccess>, cursor?: TerminalCursor, resume?: string): Promise<RemoteTerminalFrame> {
    this.check()
    // An automatic reopen may only replace a recently expired lease. It must never take over an active terminal.
    if (resume !== undefined && (this.held || !this.canResume(device, resume)))
      throw new Error('The terminal could not reconnect. Open it again.')
    if (this.held?.device === device && this.held.access) this.close()
    if (this.held) throw new Error('A desktop is already using this host’s terminal.')
    this.expired = undefined
    const lease: Lease = { device, id: randomBytes(16).toString('base64url'), sequence: 0, expires: 0, pending: new Map() }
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
      return {
        ...this.frame(lease, from, returning), read: true, pipelined: true,
        ...(access.terminal.onOutput ? { streaming: true, watchOnSync: true } : {}),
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
    this.stopOutput(lease.output)
    const output: Output = {
      from, sending: false, awaitingKeep: false, send,
      off: terminal.onOutput(() => { void this.push(lease, output) })
    }
    lease.output = output
    this.refresh(lease)
    queueMicrotask(() => { void this.push(lease, output) })
    return { lease: id, next: from, end: from, data: '' }
  }

  keep(device: string, id: string, from: number): RemoteTerminalFrame {
    const lease = this.leaseOf(device, id)
    const output = lease.output
    if (!output) throw new Error('Live terminal output ended on the host.')
    this.refresh(lease)
    // Resume at the last position the viewer drew, including after a lost acknowledgment.
    if (!output.sending && (output.awaitingKeep || from < output.from)) {
      output.from = from
      output.awaitingKeep = false
      void this.push(lease, output)
    }
    return { lease: id, next: from, end: from, data: '' }
  }

  private async push(lease: Lease, output: Output): Promise<void> {
    if (output.sending || output.awaitingKeep || output.timer || this.held !== lease || lease.output !== output) return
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
    let frame: RemoteTerminalFrame
    try {
      frame = this.frame(lease, output.from)
    } catch {
      if (this.held === lease && lease.output === output) this.close()
      return
    }
    if (!frame.data && !frame.reset) return
    output.sending = true
    this.nextOutputAt = performance.now() + TERMINAL_OUTPUT_INTERVAL_MS
    try {
      await output.send(frame)
      output.from = frame.next
    } catch (error) {
      if (error instanceof CourierError && error.fromRelay && error.code === 'too-many') {
        // The relay rejected the frame before forwarding it. Retry from the same offset after its rate window resets.
        this.nextOutputAt = Math.max(this.nextOutputAt, performance.now() + TERMINAL_OUTPUT_BACKOFF_MS)
      } else {
        output.awaitingKeep = true
        return
      }
    } finally {
      output.sending = false
    }
    void this.push(lease, output)
  }

  private stopOutput(output?: Output): void {
    if (!output) return
    clearTimeout(output.timer)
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

  private frame(lease: Lease, from: number | undefined, returning = false): RemoteTerminalFrame {
    const { text, end, start = Math.max(0, end - text.length) } = lease.access!.terminal.read()
    const reset = from === undefined || from < start || from > end
    const at = reset ? start : from
    if (returning && end - at > TERMINAL_CHUNK) {
      return { lease: lease.id, data: recentTerminalData(text), next: end, end, reset: true }
    }
    const prefix = Math.max(0, text.length - (end - start))
    const offset = prefix + at - start
    let count = Math.min(TERMINAL_CHUNK, end - at)
    const last = text.charCodeAt(offset + count - 1)
    if (at + count < end && last >= 0xd800 && last <= 0xdbff) count--
    return {
      lease: lease.id, next: at + count, end, data: (reset ? text.slice(0, prefix) : '') + text.slice(offset, offset + count),
      ...(reset ? { reset: true } : {}),
      ...(from === undefined && lease.access?.terminal.firstReader ? { reply: true } : {})
    }
  }
}
