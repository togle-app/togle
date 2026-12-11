import type { TaskState } from './runner'

export const SESSION_FILTERS = [['all', 'All'], ['waiting', 'Waiting'], ['working', 'Working'], ['recent', 'Recent']] as const
export type SessionFilter = typeof SESSION_FILTERS[number][0]
export const RECENT_SESSION_HINT = 'Updated in the last 24 hours'
const DAY_MS = 24 * 60 * 60_000

export function matchesSessionFilter(task: { state: TaskState; updatedAt?: number }, filter: SessionFilter, now: number): boolean {
  if (filter === 'all') return true
  if (filter !== 'recent') return task.state === filter
  const at = task.updatedAt ?? 0
  return Number.isFinite(at) && at > 0 && now - at < DAY_MS
}
