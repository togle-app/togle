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
  pending?: readonly { kind: string; appSignIn?: string }[]
  waitingFor?: string
}

/** A waiting state is actionable even when an older host has no reason, or a
 * CLI asks a question that only its own terminal can render. */
export function needsTerminalDecision(task: SessionStatus, hasDecision: boolean): boolean {
  return task.state === 'waiting' && !hasDecision && !task.signedOut && !task.accountChanged && !task.setup
}

/** Only render known reasons here. Never interpret a terminal line as a browser link or a command. */
export function terminalDecisionText(agent: string, reason?: string, yolo = false): string {
  const what = reason === 'approval' || reason === 'permission' ? 'approval'
    : reason === 'an answer' || reason === 'user input' || reason === 'a question' ? 'an answer'
    : reason === 'sign-in' ? 'sign-in' : 'your input'
  return `${agent} needs ${what} in Terminal.` + (yolo ? ' YOLO can’t answer this prompt.' : '')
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

/** Opening the CLI's own answer menu trades the Chat card for a terminal prompt. */
export function waitingOnQuestion(task: SessionStatus): boolean {
  return task.state === 'waiting' && (task.waitingFor === 'an answer' || task.waitingFor === 'a question' ||
    !!task.pending?.some(request => request.kind === 'question' && !request.appSignIn))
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
  if (task.accountChanged && task.state !== 'working' && task.state !== 'waiting') return { state: 'failed', label: 'Check sign-in' }
  if (task.signedOut) return { state: 'failed', label: 'Signed out' }
  if (waitingOnQuestion(task)) {
    return { state: 'waiting', label: 'Question for you' }
  }
  const background = waitingOnBackground(task)
  return background
    ? { state: 'watching', label: `Background · ${backgroundWaitText(background)}` }
    : { state: task.state, label: labels[task.state] }
}
