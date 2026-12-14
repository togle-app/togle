import type { PhoneChatAction, Request, Task } from '../src/device-client'
import { canReopenChat, chatContinueToken } from '../../src/shared/reach'
import { isTaskList, readBackgroundWait } from '../../src/shared/task-summaries'

type Summary = Task & { commandsRunning: boolean; updatedAt: number }

const record = (value: unknown): value is Record<string, unknown> =>
  !!value && typeof value === 'object' && !Array.isArray(value)
const text = (value: unknown, max: number): value is string =>
  typeof value === 'string' && value.length <= max
const id = (value: unknown): value is string => text(value, 200) && !!value.trim()
const state = (value: unknown): value is Task['state'] =>
  value === 'working' || value === 'waiting' || value === 'idle' || value === 'stopped' || value === 'failed'

function request(value: unknown): Request[] {
  if (!record(value) || !id(value.id)) return []
  const kind = value.kind
  if (kind === 'command' || kind === 'edit') {
    if (typeof value.approval !== 'string' || !/^[A-Za-z0-9_-]{43}$/.test(value.approval) ||
        !text(value.folder, 1000) || !value.folder.trim()) return [{ id: value.id, kind }]
    const details = kind === 'command' && text(value.command, 8000) && value.command.trim() ? { command: value.command }
      : kind === 'edit' && Array.isArray(value.files) && value.files.length > 0 && value.files.length <= 20 &&
        value.files.every(file => text(file, 400) && file.trim()) ? { files: value.files }
      : undefined
    if (!details) return [{ id: value.id, kind }]
    return [{ id: value.id, kind, ...details, folder: value.folder, approval: value.approval,
      ...(text(value.danger, 1000) ? { danger: value.danger } : {}) }]
  }
  if (kind !== 'question' || !text(value.question, 1000) || !value.question.trim() ||
    !Array.isArray(value.choices) || !value.choices.length || value.choices.length > 10 ||
    !value.choices.every(label => text(label, 200) && !!label.trim())) return []
  return [{ id: value.id, kind, question: value.question, choices: value.choices }]
}

/** Pairing authenticates the sender. Only known, bounded fields enter a phone screen or action. */
export function readTaskSummaries(values: unknown[]): Summary[] {
  const result = new Map<string, Summary | undefined>()
  for (const item of values.slice(0, 60)) {
    if (!record(item) || !id(item.key)) continue
    // Two rows with one target would make a press ambiguous.
    if (result.has(item.key)) {
      result.set(item.key, undefined)
      continue
    }
    if (!text(item.title, 1000) || !text(item.agent, 200) || !text(item.folder, 1000) ||
      !text(item.line, 2000) || !state(item.state) || typeof item.mine !== 'boolean' ||
      !Array.isArray(item.pending)) continue
    const pending = item.pending.slice(0, 12).flatMap(request)
    const updatedAt = typeof item.updatedAt === 'number' && Number.isSafeInteger(item.updatedAt) &&
      item.updatedAt > 0 && item.updatedAt <= 8.64e15 ? item.updatedAt : 0
    const waitingOn = readBackgroundWait(item.waitingOn)
    const commandsRunning = item.commandsRunning === true
    const continueToken = item.canRead === true && canReopenChat({ state: item.state, mine: item.mine, pending: item.pending, commandsRunning, waitingOn })
      ? chatContinueToken(item.handoff) : undefined
    result.set(item.key, {
      key: item.key, title: item.title, agent: item.agent, folder: item.folder, state: item.state,
      ...(item.setup === 'model-provider' || item.setup === 'terminal-build' ? { setup: item.setup } : {}),
      ...(waitingOn ? { waitingOn } : {}),
      line: item.line, mine: item.mine, updatedAt, commandsRunning,
      pending: pending.filter(entry => pending.filter(other => other.id === entry.id).length === 1),
      ...(item.canRead === true ? { canRead: true } : {}),
      ...(continueToken ? { handoff: { kind: 'saved', token: continueToken } } : {}),
      ...(item.canSend === true ? { canSend: true } : {}),
      ...(item.canSend === true && item.canStop === true ? { canStop: true } : {}),
    })
  }
  return [...result.values()].filter((item): item is Summary => !!item)
}

export function canUsePhoneChat(task: Task | undefined, action: PhoneChatAction): boolean {
  if (!task) return false
  if (action.what === 'take-over') return canReopenChat(task) && task.canRead === true && !!action.token && chatContinueToken(task.handoff) === action.token
  if (action.what === 'allow-once' || action.what === 'refuse-approval') {
    return task.mine && task.canSend === true && task.state === 'waiting' &&
      task.pending.some(request => request.id === action.request && request.approval === action.token)
  }
  return task.mine && task.canSend === true && (action.what !== 'stop' || task.canStop === true)
}

/** Keep the phone's bounded fields and check that it can reproduce the host's next timestamp sort. */
export function readTaskSnapshot(values: unknown[]): { tasks: Summary[]; deltaBase?: true } {
  const tasks = readTaskSummaries(values)
  const exact = isTaskList(values) && values.length === tasks.length && values.every((task, index) =>
    task.key === tasks[index].key && task.updatedAt === tasks[index].updatedAt)
  return { tasks, ...(exact ? { deltaBase: true } : {}) }
}
