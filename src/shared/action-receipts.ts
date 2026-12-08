const CONTROLS = new Set([
  'refuse', 'stop', 'end-commands', 'reply-choice', 'allow-once', 'set-yolo', 'manage-queue', 'take-over'
])
const MAX_RECEIPTS = 256
const RECEIPT_WAIT_MS = 1_500

export function canRecoverActionReceipt(what: string): boolean {
  return CONTROLS.has(what)
}

export function probeActionReceipt(what: string, ask: () => void): ReturnType<typeof setTimeout> | undefined {
  if (!canRecoverActionReceipt(what)) return
  const timer = setTimeout(ask, RECEIPT_WAIT_MS)
  timer.unref?.()
  return timer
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
