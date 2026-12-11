import { waitingOnBackground, type SessionStatus } from './session-status'

export const SESSION_FILTERS = [['all', 'All'], ['waiting', 'Waiting'], ['working', 'Working'], ['recent', 'Recent']] as const
export type SessionFilter = typeof SESSION_FILTERS[number][0]
export const RECENT_SESSION_HINT = 'Updated in the last 24 hours'
const DAY_MS = 24 * 60 * 60_000

type FilterTask = SessionStatus & { updatedAt?: number }
const filterState = (task: FilterTask) => waitingOnBackground(task) ? 'watching' : task.state

export function matchesSessionFilter(task: FilterTask, filter: SessionFilter, now: number): boolean {
  if (filter === 'all') return true
  if (filter !== 'recent') return filterState(task) === filter
  const at = task.updatedAt ?? 0
  return Number.isFinite(at) && at > 0 && now - at < DAY_MS
}

export function sessionFilterCounts(tasks: FilterTask[], now: number) {
  const counts = { all: tasks.length, waiting: 0, working: 0, recent: 0 }
  for (const task of tasks) {
    const state = filterState(task)
    if (state === 'waiting' || state === 'working') counts[state]++
    if (matchesSessionFilter(task, 'recent', now)) counts.recent++
  }
  return counts
}
