import type { DeviceKind } from './courier-protocol'

export interface TasksReadyTiming {
  kind: 'tasks-ready'
  device: DeviceKind
  elapsedMs: number
}

const now = () => (globalThis as { performance?: { now(): number } }).performance?.now() ?? Date.now()

/** Measures the first accepted remote task list following each connection or reconnect. */
export class TaskReadinessTiming {
  private startedAt?: number

  constructor(private readonly device: DeviceKind, private readonly report: (sample: TasksReadyTiming) => void) {}

  linkChanged(state: 'connecting' | 'off' | 'member' | 'guest' | 'refused'): void {
    if (state === 'connecting') this.startedAt ??= now()
    else if (state !== 'member') this.startedAt = undefined
  }

  taskReport(): void {
    const startedAt = this.startedAt
    if (startedAt === undefined) return
    this.startedAt = undefined
    this.report({ kind: 'tasks-ready', device: this.device, elapsedMs: Math.max(0, Math.round(now() - startedAt)) })
  }
}
