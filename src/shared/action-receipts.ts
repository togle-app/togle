const CONTROLS = new Set([
  'refuse', 'stop', 'end-commands', 'reply-choice', 'allow-once', 'refuse-approval', 'set-yolo', 'manage-queue', 'take-over', 'host-phone-access'
])
const MAX_RECEIPTS = 256
const RECEIPT_WAIT_MS = 1_500

export function canRecoverActionReceipt(what: string): boolean {
  return CONTROLS.has(what)
}

export function probeActionReceipt(what: string, ask: () => void): ActionReceiptProbe | undefined {
  if (!canRecoverActionReceipt(what)) return
  return new ActionReceiptProbe(ask)
}

export class ActionReceiptProbe {
  private readonly timer: ReturnType<typeof setTimeout>
  private relayed = false
  private waitingForConnection = false

  constructor(private readonly ask: () => void) {
    this.timer = setTimeout(ask, RECEIPT_WAIT_MS)
    this.timer.unref?.()
  }

  forwarded(): void { this.relayed = true }

  waitForReconnect(): boolean {
    if (!this.relayed) return false
    this.waitingForConnection = true
    this.close()
    return true
  }

  reconnect(): void {
    if (!this.waitingForConnection) return
    this.waitingForConnection = false
    this.ask()
  }

  close(): void { clearTimeout(this.timer) }
}

/** A recent affirmative receipt can be queried without asking the host to perform the action again. */
export class ActionReceipts {
  private readonly confirmed = new Map<string, number>()

  remember(device: string, id: string, expiresAt: number): void {
    this.confirmed.set(`${device}:${id}`, expiresAt)
    if (this.confirmed.size > MAX_RECEIPTS) {
      const oldest = this.confirmed.keys().next().value
      if (oldest !== undefined) this.confirmed.delete(oldest)
    }
  }

  has(device: string, id: unknown, now: number): id is string {
    if (typeof id !== 'string' || id.length > 40) return false
    const key = `${device}:${id}`
    const expiry = this.confirmed.get(key)
    if (expiry === undefined) return false
    if (expiry > now) return true
    this.confirmed.delete(key)
    return false
  }

  clear(): void { this.confirmed.clear() }
}
