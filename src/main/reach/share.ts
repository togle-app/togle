import { profileAgent } from '@shared/agent-account'
// What a computer tells the person's other devices about its tasks: the least they need. A task's title, agent, folder
// name, state and one line. Commands with recognized credentials stay on the host.
// Text that looks like a key or a password is hidden in the rest. Long output and the conversation stay on the computer.
import path from 'node:path'
import { createHash } from 'node:crypto'
import { hasActiveTurn, taskHandoffProblem, type BackgroundShell, type PendingRequest, type SessionYolo, type TaskView, type ViewRequest } from '@shared/runner'
import type { RemoteTask, RemoteTaskGroup } from '@shared/reach'
import type { TaskReport } from '@shared/task-changes'
import { hideCommandSecrets, hideSecrets } from '@shared/secret-redaction'
import { REVIEW_ON_HOST, reviewableCommand, reviewableConnector, reviewDetails } from '@shared/remote-approval'
import { waitingOnBackground } from '@shared/session-status'

export { hideSecrets }

const clip = (text: string, max: number): string => (text.length > max ? `${text.slice(0, max - 1)}…` : text)
const shareBackground = (items: BackgroundShell[]) => items.map(({ label }) => ({ label: clip(hideCommandSecrets(label), 160) }))
const shownCommand = (command: string): string => reviewableCommand(command) ? command : REVIEW_ON_HOST

type DeviceScope = { device: string; revision: number }
type TerminalControls = DeviceScope & { approve: boolean; yolo: boolean }

/** Share an approval only when the whole command or file list can be reviewed. */
export function remoteApproval(request: ViewRequest, task: string, { device, revision }: DeviceScope) {
  const { remoteApprovalId, folder, raw, files, connector, kind, danger } = request
  if (!remoteApprovalId) return
  const details = reviewDetails({ kind, folder, command: raw, connector, files, danger })
  if (!details) return
  const approval = createHash('sha256').update(JSON.stringify([device, revision, task, request.id, remoteApprovalId, request.kind, folder, details])).digest('base64url')
  return { ...details, folder, approval }
}

/** The device can add or remove a shell only on the session and pane list it saw. */
export function remotePaneToken(task: TaskView, { device, revision }: DeviceScope): string {
  return createHash('sha256').update(JSON.stringify([device, revision, task.key, task.folder,
    task.sessionId, task.origin, task.paneKeys])).digest('base64url')
}

/** Bind a mode change to this session’s current setting and this desktop’s grant. */
export function remoteYoloToken(mode: SessionYolo, task: string, { device, revision }: DeviceScope): string {
  return createHash('sha256').update(JSON.stringify([device, revision, task, mode.version])).digest('base64url')
}

/** Only offer choices whose complete labels and question can be displayed as issued. */
export function phoneChoices(request: PendingRequest): string[] | undefined {
  if (!request.codexInputId || request.kind !== 'question' || request.questions?.length !== 1) return
  const [question] = request.questions
  if (question.secret || !question.id || !question.text.trim() || question.text.length > 1000 || hideSecrets(question.text) !== question.text) return
  const options = question.options
  if (!options.length || options.length > 10 || options.some(label => !label.trim() || label.length > 200 || hideSecrets(label) !== label)) return
  return options
}

/** The question a task waits on that another device can answer: one Codex question with choices that can be shown whole. */
export function answerableQuestion(task: TaskView): { id: string; kind: 'question'; question: string; choices: string[]; appSignIn?: string } | undefined {
  if (profileAgent(task.runner) !== 'codex' || !task.mine || task.state !== 'waiting' || (task.terminal && !task.screen)) return
  for (const request of task.pending) {
    const choices = phoneChoices(request)
    if (choices) return { id: request.codexInputId!, kind: 'question', question: request.questions![0].text, choices,
      ...(request.appSignIn ? { appSignIn: request.appSignIn } : {}) }
  }
}

/** A task as another device sees it. */
export function shareTask(task: TaskView, offerChoices = false, chat = false, controls?: TerminalControls): RemoteTask {
  const question = offerChoices ? answerableQuestion(task) : undefined
  const managed = task.mine && (!task.terminal || task.screen)
  const yolo = managed ? task.yolo : undefined
  const line = task.pending.some(request => request.kind === 'command') ? hideCommandSecrets(task.line) : hideSecrets(task.line)
  return {
    key: task.key,
    ...(task.background ? { background:true } : {}),
    ...(task.origin ? { origin: task.origin } : {}),
    ...(task.accountChanged ? { accountChanged: true } : {}),
    title: clip(hideSecrets(task.title || 'A task'), 160),
    agent: task.agent ?? task.runner,
    folder: hideSecrets(path.basename(task.folder.replace(/[\\/]+$/, '')) || task.folder),
    state: task.state,
    ...(task.monitors?.length ? { monitors: shareBackground(task.monitors) } : {}),
    ...(task.shells?.length ? { shells: shareBackground(task.shells) } : {}),
    ...(task.turnOver ? { turnOver: true } : {}),
    ...(task.setup ? { setup: task.setup } : {}),
    ...(managed && task.signedOut ? { signedOut: true as const } : {}),
    line: clip(line, 240),
    ...(managed && task.state === 'waiting' && task.waitingFor && !task.pending.length
      ? { waitingFor: clip(hideSecrets(task.waitingFor), 160) } : {}),
    pending: task.pending.map((request) => question && request.codexInputId === question.id ? question : ({
      id: request.id,
      kind: request.kind,
      ...(request.command !== undefined ? { command: shownCommand(request.connector ?? request.command) } : {}),
      ...(reviewableConnector(request.connector) ? { connector: request.connector } : {}),
      ...(request.files?.length ? { files: request.files.slice(0, 20).map((file) => hideSecrets(path.basename(file))) } : {}),
      ...(request.questions?.length && !request.questions.some(question => question.secret) ? { question: clip(hideSecrets(request.questions.map((question) => question.text).join('\n')), 1000) } : {}),
      ...(request.danger ? { danger: hideSecrets(request.danger) } : {}),
      ...(controls?.approve && managed ? remoteApproval(request, task.key, controls) : undefined)
    })),
    ...(yolo && (yolo.enabled || controls?.yolo) ? { yolo: {
      enabled: yolo.enabled,
      ...(controls?.yolo ? { token: remoteYoloToken(yolo, task.key, controls), timed: true as const } : {})
    } } : {}),
    mine: task.mine,
    // A task in the background (Claude Code) is refused and stopped from here like any other, whether its screen is open on
    // that computer or not: the mark is for a terminal Togle only watches.
    ...(task.terminal && !task.screen ? { terminal: true } : {}),
    ...(chat && canMessageFromPhone(task) ? { canSend: true } : {}),
    commandsRunning: task.commandsRunning,
    updatedAt: task.updatedAt
  }
}

/** Reserve space for decisions and active turns before filling the live list with recent sessions. */
export function recentTasks(tasks: TaskView[], now: number): TaskView[] {
  const recent = tasks.filter(task => task.state === 'waiting' || task.state === 'working' || now - task.updatedAt < 7 * 86_400_000)
  const newest = (a: TaskView, b: TaskView) => b.updatedAt - a.updatedAt
  const priority = (task: TaskView) => task.state === 'waiting' ? 2 : task.state === 'working' && !waitingOnBackground(task) ? 1 : 0
  if (recent.length > 40) {
    recent.sort((a, b) => priority(b) - priority(a) || newest(a, b))
    recent.length = 40
  }
  return recent.sort(newest)
}

export function shareTasks(tasks: TaskView[], now = Date.now(), offerChoices = false, chat = false, controls?: TerminalControls): RemoteTask[] {
  return recentTasks(tasks, now).map(task => shareTask(task, offerChoices, chat, controls))
}

/** A phone sees the session summary and the decisions it can make, with activity fetched separately. */
export function canMessageFromPhone(task: TaskView): boolean {
  return task.mine && !taskHandoffProblem(task)
}

export function sharePhoneSummaries(tasks: TaskView[], choices: boolean, chat = false, scope?: DeviceScope): RemoteTask[] {
  return tasks.map(task => {
    const question = choices ? answerableQuestion(task) : undefined
    const waitingOn = waitingOnBackground(task)
    const approvals = scope && task.state === 'waiting' && canMessageFromPhone(task)
      ? task.pending.flatMap(request => {
        const review = remoteApproval(request, task.key, scope)
        return review ? [{ id: request.id, kind: request.kind, ...review }] : []
      }) : []
    return {
      key: task.key,
      ...(task.background ? { background:true } : {}),
      title: clip(hideSecrets(task.title || 'A task'), 160),
      agent: clip(hideSecrets(task.agent || task.runner), 80),
      folder: clip(hideSecrets(path.basename(task.folder.replace(/[\\/]+$/, ''))), 120),
      state: task.state,
      ...(task.setup ? { setup: task.setup } : {}),
      ...(waitingOn ? { waitingOn } : {}),
      line: '',
      pending: question ? [question, ...approvals] : approvals,
      mine: task.mine,
      // Seeing the active mode does not grant terminal input or the token
      // needed to change it. Some hosts only share conversations.
      ...(task.mine && task.yolo?.enabled ? { yolo:{enabled:true} } : {}),
      ...(chat && canMessageFromPhone(task) ? {
        canSend: true,
        ...(hasActiveTurn(task) ? { canStop: true } : {})
      } : {}),
      commandsRunning: false,
      updatedAt: task.updatedAt
    }
  })
}

// The relay limit is 256 KiB, including the JSON envelope, encryption tag and Base64 encoding.
const TASK_REPORT_BYTES = 160 * 1024
const jsonBytes = (value: unknown): number => Buffer.byteLength(JSON.stringify(value))

function compactTask(task: RemoteTask): RemoteTask {
  const { monitors: _monitors, shells: _shells, ...summary } = task
  // Even on a busy host, keep the small, validated sign-in question and its
  // two choices together. An ID alone would hide the only browser action.
  const signIn = task.pending.find(request => request.appSignIn)
  const request = task.pending[0]
  return {
    ...summary,
    agent: clip(summary.agent, 200),
    folder: clip(summary.folder, 255),
    pending: signIn ? [signIn] : request && request.id.length <= 200 ? [{ id: request.id, kind: request.kind,
      ...(request.kind === 'command' ? { command: REVIEW_ON_HOST } : {}) }] : []
  }
}

export function prepareTaskReport(report: TaskReport): { report: TaskReport; snapshot: string } {
  const snapshot = JSON.stringify(report)
  if (Buffer.byteLength(snapshot) <= TASK_REPORT_BYTES) return { report, snapshot }

  const { tasks, groups, ...settings } = report
  const visibleGroups: RemoteTaskGroup[] = []
  const fitted: TaskReport = { ...settings, tasks: [], ...(groups ? { groups: visibleGroups } : {}) }
  let remaining = TASK_REPORT_BYTES - jsonBytes(fitted)
  const included: { task: RemoteTask; compactBytes: number }[] = []
  // Reserve space for every task summary before spending it on groups or review details.
  for (const task of tasks) {
    const compact = compactTask(task)
    const compactBytes = jsonBytes(compact) + 1
    if (compactBytes > remaining) continue
    remaining -= compactBytes
    fitted.tasks.push(compact)
    included.push({ task, compactBytes })
  }
  for (const group of groups ?? []) {
    const size = jsonBytes(group) + 1
    if (size > remaining) continue
    remaining -= size
    visibleGroups.push(group)
  }
  for (const [index, { task, compactBytes }] of included.entries()) {
    // The command, files, and approval token travel together when the full review fits.
    const extra = jsonBytes(task) + 1 - compactBytes
    if (extra > remaining) continue
    remaining -= extra
    fitted.tasks[index] = task
  }
  return { report: fitted, snapshot: JSON.stringify(fitted) }
}
