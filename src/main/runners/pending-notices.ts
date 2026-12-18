import type { TaskNotice } from '@shared/runner'

/** Agents can announce a waiting state just before Togle gets the approval
 * request. Give automatic approvals a moment to finish. Never silence a real
 * blocker because a session happens to have YOLO enabled. */
export class PendingNotices {
  private readonly since = new Map<string, number>()
  private timer?: ReturnType<typeof setTimeout>

  constructor(private readonly refresh: () => void, private readonly clock = Date.now) {}

  ready<T extends TaskNotice>(notices: readonly T[], automatic: ReadonlySet<string>): T[] {
    const now = this.clock()
    const seen = new Set<string>()
    let delay = Infinity
    const ready = notices.filter(item => {
      if (!automatic.has(item.key) || item.detailKind === 'question') return true
      const start = this.since.get(item.id) ?? now
      this.since.set(item.id, start)
      seen.add(item.id)
      const remaining = start + 900 - now
      if (remaining <= 0) return true
      delay = Math.min(delay, remaining)
      return false
    })
    for (const id of this.since.keys()) if (!seen.has(id)) this.since.delete(id)
    clearTimeout(this.timer)
    if (Number.isFinite(delay)) this.timer = setTimeout(this.refresh, delay)
    return ready
  }
}
