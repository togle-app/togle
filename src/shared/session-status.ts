import type { TaskState } from './runner'

export type BackgroundWait = { monitors: number; shells: number }

export type SessionStatus = {
  state: TaskState
  signedOut?: boolean
  accountChanged?: boolean
  setup?: string
  turnOver?: boolean
  monitors?: readonly unknown[]
  shells?: readonly unknown[]
  waitingOn?: BackgroundWait
}

/** A finished turn can wait for background work before the agent has anything else to do. */
export function waitingOnBackground(task: SessionStatus): BackgroundWait | undefined {
  if (task.signedOut || (task.state !== 'idle' && task.state !== 'working')) return
  if (task.waitingOn) return task.waitingOn
  if (task.state === 'working' && !task.turnOver) return
  const monitors = task.monitors?.length ?? 0
  const shells = task.shells?.length ?? 0
  if (monitors || shells) return { monitors, shells }
}

export const backgroundCount = (count: number, noun: string): string =>
  count ? `${count} ${noun}${count === 1 ? '' : 's'}` : ''

export function backgroundWaitText({ monitors, shells }: BackgroundWait): string {
  return [backgroundCount(monitors, 'monitor'), backgroundCount(shells, 'shell')].filter(Boolean).join(' and ')
}

const labels: Record<TaskState, string> = {
  waiting: 'Waiting for you', working: 'Working', idle: 'Idle', stopped: 'Stopped', failed: 'Failed'
}

/** One meaning for each state in the list, Chat and Terminal. A stale host snapshot
 * cannot signal current work or ask the viewer to answer a question. */
export function sessionStatus(task: SessionStatus | undefined, online = true): {
  state: TaskState | 'watching'; label: string
} {
  if (!online || !task) return { state: 'stopped', label: 'Offline' }
  if (task.setup) return { state: 'failed', label: 'Setup needed' }
  if (task.signedOut) return { state: 'failed', label: task.accountChanged ? 'Check sign-in' : 'Signed out' }
  const background = waitingOnBackground(task)
  return background
    ? { state: 'watching', label: `Background · ${backgroundWaitText(background)}` }
    : { state: task.state, label: labels[task.state] }
}
