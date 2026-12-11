import type { TaskState } from './runner'

export type BackgroundWait = { monitors: number; shells: number }

export type SessionStatus = {
  state: TaskState
  signedOut?: boolean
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
