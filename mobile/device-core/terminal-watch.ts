// The phone draws one screen at a time. The host owns its size. Only the
// current, separately authorized session may deliver keys to that screen.
import {
  TERMINAL_DISCONNECTED, TERMINAL_TIMED_OUT, TERMINAL_INPUT, terminalFrame,
  type RemoteTerminalFrame, type RemoteTerminalRequest, type TerminalSize
} from '../../src/shared/remote-terminal'

export type TerminalNote =
  | { kind: 'terminal-request'; id: string; at: number; request: RemoteTerminalRequest }
  | { kind: 'terminal-response'; id: string; frame?: RemoteTerminalFrame; error?: string }
  | { kind: 'terminal-output'; frame: RemoteTerminalFrame }

/** A whole screen (`reset`), or what was printed after it. `compressed` data is base64 of a raw deflate stream. */
export type TerminalPart = { data: string; compressed?: true; reset?: true; size?: TerminalSize }

/** Whoever shows the terminal. */
export type TerminalViewer = {
  /** The writer is scoped to one lease. It cannot follow a tab change or reconnect. */
  input?(write?: (text: string) => void): void
  /** Settles when the part is on screen. */
  draw(part: TerminalPart): Promise<void>
  /** The computer can't be reached for now. What was drawn stays. */
  waiting(): void
  ended(message: string): void
}

/** Whether the terminal can be asked for now, has to wait for the connection, or is gone. */
export type TerminalReach = 'ready' | 'waiting' | 'gone'

type View = { device: string; task: string; shell?: string; writable?: () => boolean; size: TerminalSize; viewer: TerminalViewer; reach: () => TerminalReach }
type Watching = View & {
  /** Each opening is another turn. What comes for an earlier one is dropped. */
  turn: number
  tries: number
  opening?: true
  lease?: string
  typing?: boolean
  /** How far the output has come, and how far it is on screen. */
  received: number
  drawn: number
  /** A part that overtook the one before it on its way. */
  early?: RemoteTerminalFrame
  drawing: Promise<void>
  queued: number
  /** The next keep while it is open, and the next try while it is not. */
  timer?: ReturnType<typeof setTimeout>
  receipt?: ReturnType<typeof setTimeout>
}

// The computer lets go of a terminal that says nothing for 24 seconds.
const KEEP_MS = 3_000
// It sends a lost part again to a keep that comes a second after the part.
const REPAIR_MS = 1_100
const RECEIPT_MS = 40
const OPEN_MS = 22_000
const ANSWER_MS = 6_000
const RETRY_MS = [0, 1_000, 3_000, 5_000]
const CLOSED = 'This terminal is closed.'

export class TerminalWatch {
  private current?: Watching
  private readonly asked = new Map<string, {
    device: string; resolve(frame: RemoteTerminalFrame): void; reject(error: Error): void; timer: ReturnType<typeof setTimeout>
  }>()

  constructor(private readonly send: (device: string, note: TerminalNote) => Promise<void>, private readonly now: () => number,
    private readonly newId: () => string) {}

  /** Shows this terminal until the returned function is called. A phone looks at one at a time. */
  open(view: View): () => void {
    this.close()
    const watching: Watching = { ...view, turn: 0, tries: 0, received: 0, drawn: 0, drawing: Promise.resolve(), queued: 0 }
    this.current = watching
    void this.start(watching)
    return () => { if (this.current === watching) this.close() }
  }

  close(): void {
    const watching = this.current
    this.current = undefined
    if (watching) this.leave(watching)
  }

  /** The connection, the device list or the tasks changed. */
  check(): void {
    const watching = this.current
    if (!watching) return
    const reach = watching.reach()
    const open = watching.lease !== undefined || watching.opening
    if (reach === 'gone') this.end(watching, CLOSED)
    else if (reach === 'ready' && watching.lease && watching.typing !== undefined &&
      watching.typing !== !!watching.writable?.()) {
      this.leave(watching)
      void this.start(watching)
    }
    else if (reach === 'ready' && !open) void this.start(watching)
    else if (reach === 'waiting' && open) {
      this.leave(watching)
      watching.viewer.waiting()
    }
  }

  receive(device: string, note: Exclude<TerminalNote, { kind: 'terminal-request' }>): void {
    if (note.kind === 'terminal-output') {
      if (terminalFrame(note.frame)) this.print(device, note.frame)
      return
    }
    const asked = this.asked.get(note.id)
    if (!asked || asked.device !== device) return
    this.forget(note.id)
    if (terminalFrame(note.frame)) asked.resolve(note.frame)
    else asked.reject(new Error(typeof note.error === 'string' && note.error ? note.error.slice(0, 240) : TERMINAL_DISCONNECTED))
  }

  private async start(watching: Watching): Promise<void> {
    clearTimeout(watching.timer)
    watching.timer = undefined
    const reach = watching.reach()
    if (reach === 'gone') return this.end(watching, CLOSED)
    if (reach === 'waiting') return watching.viewer.waiting()
    const turn = ++watching.turn
    const current = () => this.current === watching && watching.turn === turn
    watching.opening = true
    watching.early = undefined
    watching.drawing = Promise.resolve()
    watching.queued = 0
    try {
      const frame = await this.ask(watching.device, { op: 'open', task: watching.task, size: watching.size,
        ...(watching.shell ? { shell: watching.shell } : {}),
        outputReceipts: true, screenCompression: true }, OPEN_MS)
      if (!current()) return this.tell(watching.device, { op: 'close', lease: frame.lease })
      watching.opening = undefined
      watching.lease = frame.lease
      watching.received = watching.drawn = frame.next
      this.draw(watching, frame)
      await this.ask(watching.device, { op: 'watch', lease: frame.lease, from: frame.next })
      if (!current()) return
      watching.tries = 0
      watching.typing = !!watching.writable?.()
      if (watching.typing) this.enableInput(watching, frame.lease, current)
      this.keep(watching, KEEP_MS)
    } catch (error) {
      if (current()) this.lost(watching, (error as Error).message)
    }
  }

  // Coalesce keyboard events while awaiting a receipt. Never repeat a key if
  // its receipt was lost, and drop queued keys if the tab or grant changes.
  private enableInput(watching: Watching, lease: string, current: () => boolean) {
    let sequence = 0, writing = false
    let pending = ''
    const live = () => current() && watching.lease === lease && watching.writable?.()
    const send = async () => {
      if (writing) return
      writing = true
      try {
        while (live() && pending.length) {
          let count = Math.min(TERMINAL_INPUT, pending.length)
          if (count < pending.length && /[\ud800-\udbff]/.test(pending.charAt(count - 1))) count--
          const input = pending.slice(0, count)
          pending = pending.slice(count)
          const receipt = await this.ask(watching.device, { op: 'sync', lease, sequence: ++sequence, from: watching.drawn, input })
          if (receipt.lease !== lease) throw new Error(TERMINAL_DISCONNECTED)
        }
      } catch (error) {
        if (current()) this.end(watching, (error as Error).message || 'Check Terminal before typing again.')
      } finally { writing = false }
    }
    watching.viewer.input?.(text => {
      if (!live() || !text) return
      if (pending.length + text.length > 8 * TERMINAL_INPUT) return this.end(watching, 'Too much text. Check the terminal before continuing.')
      pending += text
      void send()
    })
  }

  /** The terminal went away. A broken connection is tried again. What the computer refuses is said. */
  private lost(watching: Watching, message: string): void {
    const broken = watching.lease !== undefined || message === TERMINAL_DISCONNECTED || message === TERMINAL_TIMED_OUT
    if (!broken) return this.end(watching, message)
    this.leave(watching)
    watching.viewer.waiting()
    watching.timer = setTimeout(() => { if (this.current === watching) void this.start(watching) },
      RETRY_MS[Math.min(watching.tries++, RETRY_MS.length - 1)])
  }

  private end(watching: Watching, message: string): void {
    if (this.current === watching) this.close()
    watching.viewer.ended(message)
  }

  private leave(watching: Watching): void {
    watching.turn++
    if (watching.typing) watching.viewer.input?.()
    watching.typing = undefined
    clearTimeout(watching.timer)
    clearTimeout(watching.receipt)
    // A terminal that is still opening is closed when its answer comes.
    if (!watching.opening) for (const id of [...this.asked.keys()]) this.forget(id)
    watching.timer = watching.receipt = watching.opening = undefined
    if (watching.lease) this.tell(watching.device, { op: 'close', lease: watching.lease })
    watching.lease = undefined
  }

  private keep(watching: Watching, delay: number): void {
    const { turn, lease } = watching
    const current = () => this.current === watching && watching.turn === turn
    clearTimeout(watching.timer)
    watching.timer = setTimeout(() => {
      if (!lease || !current()) return
      this.ask(watching.device, { op: 'keep', lease, from: watching.drawn, ...(watching.queued ? { queued: true } : {}) }).then(
        () => { if (current()) this.keep(watching, watching.early ? REPAIR_MS : KEEP_MS) },
        (error: Error) => { if (current()) this.lost(watching, error.message) })
    }, delay)
  }

  private print(device: string, frame: RemoteTerminalFrame): void {
    const watching = this.current
    if (!watching || watching.device !== device || watching.lease !== frame.lease) return
    if (!frame.reset) {
      const from = frame.next - frame.data.length
      if (frame.next <= watching.received) return
      if (from > watching.received) {
        watching.early = frame
        return this.keep(watching, REPAIR_MS)
      }
      frame = { ...frame, data: frame.data.slice(watching.received - from) }
    }
    watching.received = frame.next
    this.draw(watching, frame)
    const { early } = watching
    watching.early = undefined
    if (early) this.print(device, early)
  }

  private draw(watching: Watching, { data, compressed, reset, size, next }: RemoteTerminalFrame): void {
    const { device, turn } = watching
    const current = () => this.current === watching && watching.turn === turn
    watching.queued++
    watching.drawing = watching.drawing.then(async () => {
      if (!current()) return
      await watching.viewer.draw({ data, ...(compressed ? { compressed } : {}), ...(reset ? { reset } : {}), ...(size ? { size } : {}) })
      if (!current()) return
      watching.queued--
      watching.drawn = next
      watching.receipt ??= setTimeout(() => {
        watching.receipt = undefined
        if (current() && watching.lease) this.tell(device, { op: 'receipt', lease: watching.lease, from: watching.drawn })
      }, RECEIPT_MS)
    }).catch(() => { if (current()) this.lost(watching, TERMINAL_DISCONNECTED) })
  }

  private ask(device: string, request: RemoteTerminalRequest, wait = ANSWER_MS): Promise<RemoteTerminalFrame> {
    const id = this.newId()
    return new Promise((resolve, reject) => {
      const fail = () => { if (this.forget(id)) reject(new Error(TERMINAL_DISCONNECTED)) }
      this.asked.set(id, { device, resolve, reject, timer: setTimeout(fail, wait) })
      this.send(device, { kind: 'terminal-request', id, at: this.now(), request }).catch(fail)
    })
  }

  private tell(device: string, request: RemoteTerminalRequest): void {
    void this.send(device, { kind: 'terminal-request', id: this.newId(), at: this.now(), request }).catch(() => undefined)
  }

  private forget(id: string): boolean {
    clearTimeout(this.asked.get(id)?.timer)
    return this.asked.delete(id)
  }
}
