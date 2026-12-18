import type { RemoteRequest, RemoteTask } from './reach'
import { validSignInRequest } from './connector-signin'
import { paneId } from './remote-terminal'
import { MAX_TERMINAL_PANES } from './terminal-layout'
import { CONNECTOR_TOOL_NAME } from './runner'
import type { BackgroundWait } from './session-status'

export const RECEIVED_TASK_LIMIT = 60

const record = (value: unknown): value is Record<string, unknown> =>
  value !== null && typeof value === 'object' && !Array.isArray(value)
const text = (value: unknown): value is string => typeof value === 'string'
export const taskKey = (value: unknown): value is string => text(value) && !!value.trim()
/** Saved sessions can use a transcript's fractional millisecond modification time. */
export const taskTimestamp = (value: unknown): value is number => typeof value === 'number' && value >= 0 && value <= 8.64e15
export const taskReportTime = (value: unknown): value is number => taskTimestamp(value) && Number.isSafeInteger(value)
const flag = (value: unknown): boolean => value === undefined || typeof value === 'boolean'
const token = (value: unknown): boolean => value === undefined || (text(value) && /^[A-Za-z0-9_-]{43}$/.test(value))

function taskState(value: unknown): boolean {
  return value === 'working' || value === 'waiting' || value === 'idle' || value === 'stopped' || value === 'failed'
}

const statusFields = {
  title: text,
  state: taskState,
  line: text,
  commandsRunning: (value: unknown) => typeof value === 'boolean',
  updatedAt: taskTimestamp
}
export type TaskStatusChange = Pick<RemoteTask, 'key'> & Partial<Pick<RemoteTask, keyof typeof statusFields>>

export function isTaskStatusChange(value: unknown): value is TaskStatusChange {
  if (!record(value) || !taskKey(value.key)) return false
  const fields = Object.entries(value).filter(([name]) => name !== 'key')
  return fields.length > 0 && fields.every(([name, field]) =>
    Object.prototype.hasOwnProperty.call(statusFields, name) && statusFields[name as keyof typeof statusFields](field))
}

export function isRemoteRequest(value: unknown): value is RemoteRequest {
  if (!record(value) || !taskKey(value.id)) return false
  const { kind, files, choices, connector, command } = value
  return (kind === 'command' || kind === 'edit' || kind === 'question') &&
    [command, value.folder, value.question, value.danger].every(field => field === undefined || text(field)) &&
    (connector === undefined || (kind === 'command' && text(connector) && connector.length <= 256 && CONNECTOR_TOOL_NAME.test(connector) &&
      (value.approval === undefined || (text(command) && command.startsWith(`${connector}\n`))))) &&
    (files === undefined || (Array.isArray(files) && files.length <= 20 && files.every(text))) &&
    (choices === undefined || (kind === 'question' && Array.isArray(choices) && choices.length > 0 && choices.length <= 10 &&
      choices.every(choice => text(choice) && choice.length <= 200 && !!choice.trim()))) &&
    token(value.approval) && validSignInRequest(value)
}

const background = (value: unknown): boolean =>
  value === undefined || (Array.isArray(value) && value.every(item => record(item) && text(item.label)))

export function readBackgroundWait(value: unknown): BackgroundWait | undefined {
  if (!record(value)) return
  const count = (n: unknown): n is number => typeof n === 'number' && Number.isSafeInteger(n) && n >= 0
  const { monitors, shells } = value
  if (count(monitors) && count(shells) && (monitors || shells)) return { monitors, shells }
}

function handoff(value: unknown): boolean {
  return value === undefined || (record(value) && (value.kind === 'terminal' || value.kind === 'background' || value.kind === 'saved') &&
    (value.interrupts === undefined || value.interrupts === true) && (value.needsTerminal === undefined || value.needsTerminal === true) &&
    (value.reviewClaudeFolder === undefined || (value.kind === 'saved' && value.reviewClaudeFolder === true && typeof value.token === 'string')) &&
    token(value.token))
}

export function validPanes(value: unknown): value is NonNullable<RemoteTask['panes']> {
  return record(value) && typeof value.token === 'string' && token(value.token) &&
    (value.mainShell === undefined || value.mainShell === true) &&
    Array.isArray(value.keys) && value.keys.length < MAX_TERMINAL_PANES && value.keys.every(paneId) &&
    new Set(value.keys).size === value.keys.length
}

function task(value: unknown): value is RemoteTask {
  if (!record(value) || !taskKey(value.key) || !taskState(value.state) || !taskTimestamp(value.updatedAt)) return false
  const { pending, setup, yolo } = value
  return [value.title, value.agent, value.folder, value.line].every(text) &&
    typeof value.mine === 'boolean' && typeof value.commandsRunning === 'boolean' &&
    (value.background === undefined || value.background === true) &&
    (value.panes === undefined || value.mine && value.terminalPanes === true && validPanes(value.panes)) &&
    (value.terminalPanes === undefined || value.terminalPanes === true && value.remoteTerminal === true) &&
    flag(value.accountChanged) && (value.origin === undefined || text(value.origin) && /^[a-f0-9]{32}$/.test(value.origin)) &&
    Array.isArray(pending) && pending.every(isRemoteRequest) && new Set(pending.map(item => item.id)).size === pending.length &&
    (setup === undefined || setup === 'model-provider' || setup === 'terminal-build') &&
    (value.waitingFor === undefined || text(value.waitingFor)) && background(value.monitors) && background(value.shells) &&
    (value.waitingOn === undefined || !!readBackgroundWait(value.waitingOn)) &&
    [value.turnOver, value.terminal, value.canRead, value.remoteTerminal, value.canSend, value.canStop].every(flag) &&
    (value.canRefuse === undefined || value.canRefuse === false) &&
    (value.canEndCommands === undefined || value.canEndCommands === false) &&
    handoff(value.handoff) && token(value.takeOverToken) &&
    (yolo === undefined || (record(yolo) && typeof yolo.enabled === 'boolean' && token(yolo.token)))
}

/** A snapshot or change is applied as a unit so one bad row cannot advance the receiver's version. */
export function isTaskList(value: unknown): value is RemoteTask[] {
  return Array.isArray(value) && value.length <= RECEIVED_TASK_LIMIT && value.every(task) &&
    new Set(value.map(item => item.key)).size === value.length
}
