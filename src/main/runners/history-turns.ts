// The part of an agent's conversation the Chat view shows: its last turns, or all of them up to a limit. A turn starts with what the
// person asked. Used for the agents whose conversation is read in full (Claude Code's file, Hermes's export).
import type { LogEntry, TaskHistory } from '@shared/runner'
import { chatProgress } from '@shared/chat'

/** Project the native page once for all chat clients. Keep the reader's cached rows and
 * positions intact so an appended tool can still resolve an unfinished assistant message. */
export function chatHistory(history: TaskHistory, active: boolean): TaskHistory {
  const rows = history.entries
  if (!rows.some(row => row.kind === 'agent' && row.phase)) return history
  const boundary = active ? rows.findLastIndex(row => row.kind === 'you' || (row.kind === 'agent' && !row.phase)) : rows.length
  let latest = ''
  const entries: LogEntry[] = []
  rows.forEach((row, index) => {
    if (row.kind !== 'agent' || !row.phase) entries.push(row)
    else if (index > boundary) latest = row.text
    else if (row.phase === 'pending') {
      const answer = { ...row }
      delete answer.phase
      entries.push(answer)
    }
  })
  const progress = latest && chatProgress(latest)
  return { ...history, entries, ...(progress ? { progress } : {}) }
}

// The newest turns shown at first, and the most that "show earlier" brings.
const TURNS_SHOWN = 12
const TURNS_ALL = 400

/**
 * The last turns of a conversation (all of them, up to a limit, with `all`). `cut` says that what came before `entries` was left
 * out already, so that there is more than these even when all of them are shown. A command (or a helper) with no result, when
 * something was asked after it, was cut short (its session ended under it): it is not shown as running. Of the checklist steps only the
 * newest keeps its list: the window draws the checklist of the turn at hand from that one alone, and a step of days of work that each
 * held a long list would be most of what is sent every few seconds.
 */
export function lastTurns(entries: readonly LogEntry[], all: boolean, cut = false): TaskHistory {
  const turns = all ? TURNS_ALL : TURNS_SHOWN
  let start = 0
  for (let seen = 0, at = entries.length - 1; at >= 0; at--) {
    if (entries[at].kind === 'you' && ++seen === turns) {
      start = at
      break
    }
  }
  const shown = entries.slice(start)
  const lastAsked = shown.map((entry) => entry.kind).lastIndexOf('you')
  const lastPlan = shown.map((entry) => entry.kind === 'step' && entry.step === 'plan').lastIndexOf(true)
  return {
    entries: shown.map((entry, index) => {
      const copy: LogEntry = (entry.kind === 'command' || entry.kind === 'step') && entry.status === 'running' && index < lastAsked ? { ...entry, status: 'failed' as const } : { ...entry }
      if (copy.plan && index !== lastPlan) delete copy.plan
      return copy
    }),
    more: start > 0 || cut
  }
}
