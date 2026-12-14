import { sessionStatus, type SessionStatus } from './session-status'

export const SESSION_FILTERS = [['all', 'All'], ['waiting', 'Waiting'], ['working', 'Working'], ['recent', 'Recent']] as const
export type SessionFilter = typeof SESSION_FILTERS[number][0]
export const RECENT_SESSION_HINT = 'Updated in the last 24 hours'
const DAY_MS = 24 * 60 * 60_000

type FilterTask = SessionStatus & { updatedAt?: number }
type FilterHost = { online: boolean; tasks: readonly FilterTask[] }

/** All and Recent include readable snapshots. Working and Waiting describe live sessions only. */
export function matchesSessionFilter(task: FilterTask, filter: SessionFilter, now: number, online = true): boolean {
  if (filter === 'all') return true
  if (filter !== 'recent') return sessionStatus(task, online).state === filter
  const at = task.updatedAt ?? 0
  return Number.isFinite(at) && at > 0 && now - at < DAY_MS
}

export function sessionFilterCounts(hosts: readonly FilterHost[], now: number) {
  const counts = { all: 0, waiting: 0, working: 0, recent: 0 }
  for (const { tasks, online } of hosts) {
    counts.all += tasks.length
    for (const task of tasks) {
      const { state } = sessionStatus(task, online)
      if (state === 'waiting' || state === 'working') counts[state]++
      if (matchesSessionFilter(task, 'recent', now)) counts.recent++
    }
  }
  return counts
}
