import { TASK_READY_BUCKETS_MS, type DeviceKind, type TaskReadySample } from './courier-protocol'

export interface TasksReadyTiming {
  kind: 'tasks-ready'
  device: DeviceKind
  elapsedMs: number
}

const now = () => (globalThis as { performance?: { now(): number } }).performance?.now() ?? Date.now()

/** Measures the first accepted remote task list following each connection or reconnect. */
export class TaskReadinessTiming {
  private startedAt?: number
  private seenReport = false

  constructor(private readonly device: DeviceKind, private readonly report?: (sample: TasksReadyTiming) => void,
    private readonly link?: () => { state: string; welcome?: { taskReadiness?: true }; say(frame: TaskReadySample): void } | undefined) {}

  linkChanged(state: 'connecting' | 'off' | 'member' | 'guest' | 'refused'): void {
    if (state === 'connecting') this.startedAt ??= now()
    else if (state !== 'member') this.startedAt = undefined
    if (state === 'off') this.seenReport = false
  }

  taskReport(): void {
    const startedAt = this.startedAt
    if (startedAt === undefined) return
    this.startedAt = undefined
    const elapsedMs = Math.max(0, Math.round(now() - startedAt))
    this.report?.({ kind: 'tasks-ready', device: this.device, elapsedMs })
    const link = this.link?.()
    if (link?.state === 'member' && link.welcome?.taskReadiness) {
      const bucketMs = TASK_READY_BUCKETS_MS.find(bound => typeof bound === 'number' && elapsedMs <= bound) ?? 'over-60000'
      link.say({ t: 'tasks-ready', bucketMs, reconnect: this.seenReport })
    }
    this.seenReport = true
  }
}
