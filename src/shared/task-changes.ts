import { createHash, randomBytes } from 'node:crypto'
import { canonical } from './canonical-json'
import type { DeviceTasks, RemoteTask } from './reach'
import type { ReplyReceiptCheck, ReplyReceiptMatch } from './reply-receipts'
import { isTaskList, isTaskStatusChange, RECEIVED_TASK_LIMIT, taskKey, taskReportTime, type TaskStatusChange } from './task-summaries'

// A recent order sorts the existing tasks by their updated timestamps.
export type TaskChanges = { changed: RemoteTask[]; status?: TaskStatusChange[]; order?: string[] | 'recent' }
export type TaskChangeOptions = { status?: boolean; recentOrder?: boolean }
export type TaskSyncFeatures = { taskChanges?: true; taskStatusChanges?: true; taskRecentOrder?: true; taskResume?: true; chatFollow?: true }
export type TaskResume = { base: number; nonce: string }
export type TaskResumeRequest = TaskResume & { changes?: true; snapshotToken?: string }
export type TaskReport = Omit<DeviceTasks, 'device' | 'name' | 'role' | 'online' | 'at'>
type ReplyReceipts = { replyReceipts?: ReplyReceiptMatch[] }
export type TaskListRequest = { kind: 'want'; at: number; greeting?: true; base?: number; resume?: TaskResumeRequest; replyChecks?: ReplyReceiptCheck[] } & TaskSyncFeatures
export type TaskListCurrent = { kind: 'tasks-current'; at: number; resume: TaskResume } & ReplyReceipts
export type TaskListDelta = { kind: 'task-changes'; base: number; at: number; resume?: TaskResume } & TaskChanges & ReplyReceipts
export type TaskListReport = { kind: 'tasks'; at: number } & TaskReport & ReplyReceipts
export const TASK_SYNC_FEATURES = { taskChanges: true, taskStatusChanges: true, taskRecentOrder: true, taskResume: true, chatFollow: true } as const
// Give the first list and its relay acknowledgments the same window before recovery.
export const TASK_REPORT_WAIT_MS = 2_000
export const TASK_REPORT_RETRY_MS = 5_000
export const TASK_REPORT_MAX_RETRY_MS = 15_000

export function taskReportToken(report: TaskReport): string {
  return createHash('sha256').update('togle-task-report-v1\n').update(canonical(report)).digest().toString('base64url')
}

export function isTaskReportToken(value: unknown): value is string {
  return typeof value === 'string' && /^[A-Za-z0-9_-]{43}$/.test(value)
}

export function taskResumeRequest(cached: DeviceTasks): TaskResumeRequest | undefined {
  const { at: base, device: _device, name: _name, role: _role, online: _online, ...report } = cached
  if (!taskReportTime(base)) return
  const resume: TaskResumeRequest = { base, nonce: randomBytes(12).toString('base64url'), changes: true }
  try { resume.snapshotToken = taskReportToken(report) } catch { /* The host can still match the report version. */ }
  return resume
}

/** Give a reconnect with a cached list one more chance to receive a compact reply. */
export function waitForTaskReport(recover: () => void, resume: TaskResumeRequest | undefined, retry: () => Promise<void>) {
  const waiting = { resume, timer: setTimeout(() => {
    if (!resume) return recover()
    waiting.timer = setTimeout(recover, TASK_REPORT_WAIT_MS)
    waiting.timer.unref?.()
    void retry().catch(() => undefined)
  }, TASK_REPORT_WAIT_MS) }
  waiting.timer.unref?.()
  return waiting
}

export function isTaskResume(value: unknown): value is TaskResume {
  if (!value || typeof value !== 'object') return false
  const { base, nonce } = value as Partial<TaskResume>
  return taskReportTime(base) && typeof nonce === 'string' && /^[A-Za-z0-9_-]{16}$/.test(nonce)
}

export function matchesTaskResume(value: unknown, request: TaskResume | undefined, base: number): boolean {
  return !!request && request.base === base && isTaskResume(value) && value.base === base && value.nonce === request.nonce
}

export function taskChangeOptions(note: TaskSyncFeatures): TaskChangeOptions | undefined {
  if (note.taskChanges === true) return { status: note.taskStatusChanges === true, recentOrder: note.taskRecentOrder === true }
}

function statusChange(before: RemoteTask, task: RemoteTask, encoded: string): TaskStatusChange | undefined {
  const { key, title, state, line, commandsRunning, updatedAt } = task
  const change: TaskStatusChange = {
    key,
    ...(title !== before.title ? { title } : {}),
    ...(state !== before.state ? { state } : {}),
    ...(line !== before.line ? { line } : {}),
    ...(commandsRunning !== before.commandsRunning ? { commandsRunning } : {}),
    ...(updatedAt !== before.updatedAt ? { updatedAt } : {})
  }
  // A change to any other field, including a removed permission, needs the whole row.
  if (JSON.stringify({ ...before, ...change }) === encoded) return change
}

export function taskChanges(previous: RemoteTask[], tasks: RemoteTask[], { status: allowStatus, recentOrder }: TaskChangeOptions = {}): TaskChanges | undefined {
  const known = new Map(previous.map(task => [task.key, task]))
  const order = tasks.map(task => task.key)
  if (known.size !== previous.length || new Set(order).size !== tasks.length) return
  const changed: RemoteTask[] = []
  const status: TaskStatusChange[] = []
  for (const task of tasks) {
    const before = known.get(task.key)
    const encoded = JSON.stringify(task)
    if (before && JSON.stringify(before) === encoded) continue
    const change = allowStatus && before ? statusChange(before, task, encoded) : undefined
    if (change) status.push(change)
    else changed.push(task)
  }
  const changes: TaskChanges = { changed, ...(status.length ? { status } : {}) }
  if (order.length === previous.length) {
    if (order.every((key, index) => key === previous[index].key)) return changes
    if (recentOrder) {
      const recent = applyTaskChanges(previous, { ...changes, order: 'recent' })
      if (recent?.every((task, index) => task.key === order[index])) return { ...changes, order: 'recent' }
    }
  }
  // An explicit order also identifies additions and removals.
  return { ...changes, order }
}

export function validTaskChanges({ changed, status, order }: TaskChanges): boolean {
  if (!isTaskList(changed)) return false
  const updated = new Set(changed.map(task => task.key))
  if (status !== undefined) {
    if (!Array.isArray(status) || changed.length + status.length > RECEIVED_TASK_LIMIT || !status.every(isTaskStatusChange)) return false
    for (const task of status) updated.add(task.key)
    if (updated.size !== changed.length + status.length) return false
  }
  if (order === undefined || order === 'recent') return true
  if (!Array.isArray(order) || order.length > RECEIVED_TASK_LIMIT || !order.every(taskKey)) return false
  const keys = new Set(order)
  return keys.size === order.length && [...updated].every(key => keys.has(key))
}

/** Apply validated changes to the exact list they were based on. */
export function applyTaskChanges(previous: RemoteTask[], { changed, status = [], order }: TaskChanges): RemoteTask[] | undefined {
  const orderKeys = Array.isArray(order) ? order : previous.map(task => task.key)
  const keys = new Set(orderKeys)
  const tasks = new Map(previous.map(task => [task.key, task]))
  for (const task of changed) {
    if (!keys.has(task.key)) return
    tasks.set(task.key, task)
  }
  for (const change of status) {
    const task = tasks.get(change.key)
    if (!task || !keys.has(change.key)) return
    tasks.set(change.key, { ...task, ...change })
  }
  const next: RemoteTask[] = []
  for (const key of orderKeys) {
    const task = tasks.get(key)
    if (!task) return
    next.push(task)
  }
  return order === 'recent' ? next.sort((a, b) => b.updatedAt - a.updatedAt) : next
}
