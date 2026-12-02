// What a computer tells the person's other devices about its tasks: the least they need. A task's title, agent, folder
// name, state and one line. Commands with recognized credentials stay on the host.
// Text that looks like a key or a password is hidden in the rest. Long output and the conversation stay on the computer.
import path from 'node:path'
import { createHash } from 'node:crypto'
import { hasActiveTurn, taskHandoffProblem, type BackgroundShell, type PendingRequest, type SessionYolo, type TaskView } from '@shared/runner'
import type { RemoteTask } from '@shared/reach'

const HIDDEN = '••••'

// Shapes of secrets: keys with a known prefix, tokens in the open, private key blocks, and values after words like
// password, secret, token or key.
const SECRETS: RegExp[] = [
  /-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?(-----END [A-Z ]*PRIVATE KEY-----|$)/g,
  /\b(sk|pk|rk)[-_](live|test|proj|ant|or)?[-_]?[A-Za-z0-9_-]{16,}/g,
  /\b(ghp|gho|ghu|ghs|ghr|github_pat|glpat|xox[abprs]|hf|npm|pypi|sk_live|rk_live|AIza)[-_A-Za-z0-9]{16,}/g,
  /\bAKIA[0-9A-Z]{16}\b/g,
  /\beyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}/g,
  /\b(bearer|basic)\s+[A-Za-z0-9._~+/=-]{16,}/gi,
  // "Pass" is also a verb. Treat the short alias as a credential only in an assignment or a flag.
  /\b(password|passwd|pass(?=\s*[:=])|(?<=--)pass|pwd|secret|token|api[-_]?key|access[-_]?key|private[-_]?key|client[-_]?secret)(\s*[:=]\s*|\s+)("[^"\s]{4,}"|'[^'\s]{4,}'|[^\s"',;]{4,})/gi,
  /\b[A-Za-z][A-Za-z0-9+.-]*:\/\/[^\s/:@]+:[^\s/@]+@/g
]

/** The text with whatever looks like a key or a password hidden. */
export function hideSecrets(text: string): string {
  let shown = text
  for (const pattern of SECRETS) {
    shown = shown.replace(pattern, (match, ...groups: unknown[]) => {
      // For "password: value" keep the word and hide the value; for a URL with a password, keep the scheme and the user.
      if (/^(pass|passwd|pwd|secret|token|api|access|private|client)/i.test(match)) {
        const word = String(groups[0] ?? '')
        const between = match.slice(word.length).match(/^(\s*[:=]\s*|\s+)/)?.[0] ?? ' '
        return `${match.slice(0, word.length)}${between}${HIDDEN}`
      }
      if (/^[A-Za-z][A-Za-z0-9+.-]*:\/\//.test(match)) return match.replace(/:[^:@/]+@$/, `:${HIDDEN}@`)
      return HIDDEN
    })
  }
  return shown
}

const clip = (text: string, max: number): string => (text.length > max ? `${text.slice(0, max - 1)}…` : text)
const shareBackground = (items: BackgroundShell[]) => items.map(({ label }) => ({ label: clip(hideSecrets(label), 160) }))

type TerminalScope = { device: string; revision: number }
type TerminalControls = TerminalScope & { approve: boolean; yolo: boolean }
const reviewable = (value: string | undefined, limit: number): value is string => !!value?.trim() && value.length <= limit &&
  !/[\x00-\x08\x0b-\x1f\x7f-\x9f\u202a-\u202e\u2066-\u2069]/.test(value) && hideSecrets(value) === value

/** Share an approval only when the whole command or file list can be reviewed. */
export function remoteApproval(request: PendingRequest, task: string, { device, revision }: TerminalScope) {
  const { remoteApprovalId, folder, raw, files } = request
  if (!remoteApprovalId || !reviewable(folder, 1_000)) return
  const details = request.kind === 'command' && reviewable(raw, 8_000) ? { command: raw }
    : request.kind === 'edit' && files?.length && files.length <= 20 && files.every(file => reviewable(file, 400)) ? { files }
      : undefined
  if (!details) return
  const approval = createHash('sha256').update(JSON.stringify([device, revision, task, request.id, remoteApprovalId, request.kind, folder, details])).digest('base64url')
  return { ...details, folder, approval }
}

/** Bind a mode change to this session’s current setting and this desktop’s grant. */
export function remoteYoloToken(mode: SessionYolo, task: string, { device, revision }: TerminalScope): string {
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

/** The live question a paired controller can answer in the pilot. */
export function pilotQuestion(task: TaskView): { id: string; kind: 'question'; question: string; choices: string[] } | undefined {
  if (task.runner !== 'codex' || !task.mine || task.state !== 'waiting' || (task.terminal && !task.screen)) return
  for (const request of task.pending) {
    const choices = phoneChoices(request)
    if (choices) return { id: request.codexInputId!, kind: 'question', question: request.questions![0].text, choices }
  }
}

/** A phone gets questions, with the existing task fields kept empty when they carry no phone information. */
export function sharePhoneTasks(tasks: TaskView[]): RemoteTask[] {
  return tasks
    .flatMap((task): RemoteTask[] => {
      const question = pilotQuestion(task)
      if (!question) return []
      return [{
        key: task.key, title: clip(hideSecrets(task.title || 'A task'), 160), agent: 'Codex',
        folder: '', state: 'waiting', line: '', pending: [question], mine: true, commandsRunning: false, updatedAt: 0
      }]
    })
    .slice(0, 40)
}

/** A task as another device sees it. */
export function shareTask(task: TaskView, offerChoices = false, chat = false, controls?: TerminalControls): RemoteTask {
  const question = offerChoices ? pilotQuestion(task) : undefined
  const managed = task.mine && (!task.terminal || task.screen)
  const yolo = managed ? task.yolo : undefined
  return {
    key: task.key,
    title: clip(hideSecrets(task.title || 'A task'), 160),
    agent: task.agent ?? task.runner,
    folder: hideSecrets(path.basename(task.folder.replace(/[\\/]+$/, '')) || task.folder),
    state: task.state,
    ...(task.monitors?.length ? { monitors: shareBackground(task.monitors) } : {}),
    ...(task.shells?.length ? { shells: shareBackground(task.shells) } : {}),
    ...(task.turnOver ? { turnOver: true } : {}),
    ...(task.setup ? { setup: task.setup } : {}),
    line: clip(hideSecrets(task.line), 240),
    ...(managed && task.state === 'waiting' && task.waitingFor && !task.pending.length
      ? { waitingFor: clip(hideSecrets(task.waitingFor), 160) } : {}),
    pending: task.pending.map((request) => question && request.codexInputId === question.id ? question : ({
      id: request.id,
      kind: request.kind,
      ...(request.command !== undefined ? { command: hideSecrets(request.command) === request.command ? request.command : 'Review this command on its computer' } : {}),
      ...(request.files?.length ? { files: request.files.slice(0, 20).map((file) => hideSecrets(path.basename(file))) } : {}),
      ...(request.questions?.length && !request.questions.some(question => question.secret) ? { question: clip(hideSecrets(request.questions.map((question) => question.text).join('\n')), 1000) } : {}),
      ...(request.danger ? { danger: hideSecrets(request.danger) } : {}),
      ...(controls?.approve && managed ? remoteApproval(request, task.key, controls) : undefined)
    })),
    ...(yolo && (yolo.enabled || controls?.yolo) ? { yolo: {
      enabled: yolo.enabled,
      ...(controls?.yolo ? { token: remoteYoloToken(yolo, task.key, controls) } : {})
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

/** The tasks a device shares: those of the last week, newest first, at most 40. */
export function recentTasks(tasks: TaskView[], now: number): TaskView[] {
  return tasks
    .filter((task) => task.state === 'waiting' || task.state === 'working' || now - task.updatedAt < 7 * 86_400_000)
    .sort((a, b) => b.updatedAt - a.updatedAt)
    .slice(0, 40)
}

export function shareTasks(tasks: TaskView[], now = Date.now(), offerChoices = false, chat = false, controls?: TerminalControls): RemoteTask[] {
  return recentTasks(tasks, now).map(task => shareTask(task, offerChoices, chat, controls))
}

/** A phone sees the session summary and an eligible choice, with activity fetched separately. */
export function canMessageFromPhone(task: TaskView): boolean {
  return task.mine && !taskHandoffProblem(task)
}

export function sharePhoneSummaries(tasks: TaskView[], choices: boolean, chat = false): RemoteTask[] {
  const shown: RemoteTask[] = []
  let bytes = 0
  for (const task of tasks) {
    const question = choices ? pilotQuestion(task) : undefined
    const summary: RemoteTask = {
      key: task.key,
      title: clip(hideSecrets(task.title || 'A task'), 160),
      agent: clip(hideSecrets(task.agent || task.runner), 80),
      folder: clip(hideSecrets(path.basename(task.folder.replace(/[\\/]+$/, ''))), 120),
      state: task.state,
      ...(task.setup ? { setup: task.setup } : {}),
      line: '',
      pending: question ? [question] : [],
      mine: task.mine,
      ...(chat && canMessageFromPhone(task) ? {
        canSend: true,
        ...(hasActiveTurn(task) ? { canStop: true } : {})
      } : {}),
      commandsRunning: false,
      updatedAt: task.updatedAt
    }
    bytes += Buffer.byteLength(JSON.stringify(summary)) + 1
    // Leave room for the encrypted envelope and Base64 encoding in a 256 KiB relay frame.
    if (bytes > 160 * 1024) break
    shown.push(summary)
  }
  return shown
}
