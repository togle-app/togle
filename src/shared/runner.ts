import { profileAgent, type AgentLogin } from './agent-account'
// Coding agents on this computer (Codex, Claude Code, Hermes) as the rest of Togle sees them: tasks, the state each is
// in, and what a waiting one asks. Each agent has one backend in src/main/runners that turns its own protocol into this.

import type { TodoRef } from './todo'

export const CLAUDE_FOLDER_TRUST_REQUIRED = 'Review this folder in Claude Code before starting the task.'
export const CODEX_THREAD_IN_USE = 'Another Codex session has this conversation open. Close it there, then try again.'

/** An agent, by its id in task keys: one Togle knows (`codex`, `claude`, `hermes`), or one the person added (`acp-…`). */
export type RunnerKind = string

/**
 * Whether a task started in Togle asks before every command and every change. Claude Code, Codex and Hermes tasks are the
 * agent's own screen and follow the person's own settings, as in their terminal; an agent the person added that speaks ACP is
 * shown as a conversation and asks every time; one that runs in a terminal of Togle's own asks as its own settings say.
 */
export const asksEveryTime = (runner: RunnerKind): boolean => !(profileAgent(runner) in KNOWN_AGENTS) && !runsInTerminal(runner)

/** The agents Togle knows by name, before any is added, in the order the design lists them everywhere. */
export const KNOWN_AGENTS: Readonly<Record<string, string>> = { claude: 'Claude Code', codex: 'Codex', hermes: 'Hermes' }

/**
 * How to get each agent Togle knows: the one line its maker gives to install it, for PowerShell on Windows and for a
 * terminal on a Mac or Linux, and the maker's page. Checked against each maker's instructions on Nov 12, 2026.
 */
export const AGENT_INSTALLS: readonly { runner: string; name: string; maker: string; windows: string; unix: string; page: string }[] = [
  { runner: 'claude', name: 'Claude Code', maker: 'Anthropic', windows: 'irm https://claude.ai/install.ps1 | iex', unix: 'curl -fsSL https://claude.ai/install.sh | bash', page: 'https://code.claude.com/docs/en/setup' },
  { runner: 'codex', name: 'Codex', maker: 'OpenAI', windows: 'powershell -ExecutionPolicy ByPass -c "irm https://chatgpt.com/codex/install.ps1 | iex"', unix: 'curl -fsSL https://chatgpt.com/codex/install.sh | sh', page: 'https://github.com/openai/codex' },
  { runner: 'hermes', name: 'Hermes', maker: 'Nous Research', windows: 'iex (irm https://hermes-agent.nousresearch.com/install.ps1)', unix: 'curl -fsSL https://hermes-agent.nousresearch.com/install.sh | bash', page: 'https://github.com/NousResearch/hermes-agent' }
]

/** The command that signs each agent Togle knows in again, as the agent's own help gives it. */
export const SIGN_IN_COMMANDS: Readonly<Record<string, string>> = { claude: 'claude auth login', codex: 'codex login', hermes: 'hermes model' }

/**
 * Whether the error a turn ended with means the agent is signed out: never signed in, a sign-in that expired, or one its
 * service turned away. Read only from errors, never from what an agent wrote in a task (a task can be about a login page).
 */
export function isSignedOut(error: string): boolean {
  return /\bnot logged in\b|please run \/login|\bunauthori[sz]ed\b|(?<!proxy )authentication (?:is )?(?:required|failed)|missing bearer|invalid (?:api key|x-api-key|bearer token)|(?:token|session|credentials?) (?:has |have )?expired|expired (?:token|session|credentials?)|(?:log|sign) ?in again|re-?authenticate/i.test(error)
}

/**
 * An agent the person added in Settings: one that speaks ACP, started by the command its docs give for that, or one that
 * runs in a terminal of Togle's own (any other agent). `id` is its id in task keys: "acp-gemini" for ACP, "term-aider"
 * for a terminal.
 */
export interface AddedAgent {
  id: string
  name: string
  command: string
}

/**
 * The id an added agent gets from its name: "acp-" (or "term-", for one that runs in a terminal) and the name's letters
 * and digits ("Gemini CLI" is acp-gemini-cli).
 */
export const agentIdOf = (name: string, terminal = false): string =>
  `${terminal ? 'term' : 'acp'}-${name.toLowerCase().normalize('NFKD').replace(/\p{M}+/gu, '').replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '').slice(0, 40) || 'agent'}`

/** Whether an added agent runs in a terminal of Togle's own (it does not speak ACP). */
export const runsInTerminal = (id: string): boolean => /^term-/.test(id)

/** What, in an added terminal agent's command, stands for the task's words. */
export const TASK_WORDS = '{task}'

/** Why a name and a command cannot be an added agent, or undefined when they can. */
export function addedAgentProblem(name: unknown, command: unknown): string | undefined {
  if (typeof name !== 'string' || !name.trim()) return 'Give the agent a name.'
  if (name.trim().length > 40) return 'Keep the name under 40 characters.'
  if (typeof command !== 'string' || !command.trim()) return 'Give the command that starts it.'
  if (command.length > 500) return 'Keep the command under 500 characters.'
  if (/[\r\n\0]/.test(command)) return 'The command goes on one line.'
  return undefined
}

/** The agents the person took off Togle's lists that a settings file holds: only agents Togle knows by name, each once. */
export function hiddenAgentsFrom(value: unknown): string[] {
  if (!Array.isArray(value)) return []
  return [...new Set(value.filter((id): id is string => typeof id === 'string' && id in KNOWN_AGENTS))]
}

/** The added agents a settings file holds, each checked: what is not one is left out. */
export function addedAgentsFrom(value: unknown): AddedAgent[] {
  if (!Array.isArray(value)) return []
  const seen = new Set<string>()
  return value.flatMap((item) => {
    const agent = item as Partial<AddedAgent> | null
    if (!agent || typeof agent.id !== 'string' || !/^(?:acp|term)-[a-z0-9-]{1,40}$/.test(agent.id) || seen.has(agent.id) || addedAgentProblem(agent.name, agent.command)) return []
    seen.add(agent.id)
    return [{ id: agent.id, name: agent.name!.trim(), command: agent.command!.trim() }]
  })
}

/**
 * What a task is doing. `working`: a turn is running. `waiting`: the agent needs the person (a command to allow, a
 * question). `idle`: the turn ended, and a reply starts the next. `stopped`: the person pressed Stop. `failed`: the
 * agent or its program broke, or a turn ended with an error (the task says why, and a reply goes on).
 */
export type TaskState = 'working' | 'waiting' | 'idle' | 'stopped' | 'failed'

export type AgentSetupIssue = 'model-provider' | 'terminal-build'

/** A failed Claude background session can be reopened through its terminal. */
export function canOpenRemoteTaskScreen(runner: RunnerKind, state: TaskState, setup?: AgentSetupIssue): boolean {
  return state !== 'stopped' && (state !== 'failed' || profileAgent(runner) === 'claude' || setup === 'model-provider')
}

/**
 * A command a task started that still runs in the background (Claude Code calls it a shell): what it runs, and since when. A monitor
 * has the same shape: its description for `label`.
 */
export interface BackgroundShell {
  id: string
  /** Its command, in one line. */
  label: string
  /** When it started, in milliseconds. */
  since?: number
}

/** One task: an agent's session on this computer. */
export interface TaskInfo {
  /** Its own id in its agent: a Codex thread, a Claude Code session, a Hermes session. */
  id: string
  runner: RunnerKind
  /** What it is for: the name its agent gave it, else what was asked first. */
  title: string
  /**
   * The start of what was asked first in it, in one line, when its agent's list tells it and it says more than the name:
   * what Togle's sorting reads besides the name. Main keeps it: the window and other devices are not sent it.
   */
  asked?: string
  /** The folder it works in. */
  folder: string
  state: TaskState
  /** When it last changed, in milliseconds. */
  updatedAt: number
  /** The program running it on this computer, when one is, in a terminal of its own: what ends it, so Togle can take the task over. */
  pid?: number
  /** What a task running in another program waits for there ("permission prompt"). */
  waitingFor?: string
  /**
   * The commands the task started that still run in the background, when its agent tells (Claude Code): its turn can be over
   * while they run, and then it is Idle, with the commands said.
   */
  shells?: BackgroundShell[]
  /**
   * What the task watches in the background for its agent to go on with (Claude Code's monitors: the CI runs it waits on, a log, a
   * pull request), when its agent tells. A monitor says something to its agent when there is something, and the agent goes on by
   * itself: a task that waits on one is Working, with the monitors said, not Idle.
   */
  monitors?: BackgroundShell[]
  /**
   * Set on a Working task whose turn is over and that only waits on its monitors: there is no turn to stop, so the window offers no
   * Stop or Interrupt, and what is typed goes in as after any turn. The UI says what it is waiting on.
   */
  turnOver?: boolean
  /**
   * A task that runs in the background (Claude Code's own background sessions): the id its agent opens its screen with.
   * It goes on without any window, so there is no program to take over: its screen is opened.
   */
  job?: string
  /** A running background worker, used to match it to the confirmed session. */
  jobPid?: number
}

/** The agents Togle can work with, and whether each is on this computer. */
export interface RunnerStatus {
  upgrade?: import('./agent-upgrade').AgentUpgrade
  login?: AgentLogin
  signingIn?: true
  signInFailed?: true
  profile?: string
  preferred?: boolean
  runner: RunnerKind
  name: string
  installed: boolean
  version?: string
  /** One the person added, which they can edit and remove. */
  added?: boolean
  /** The command that starts an added agent, so that its Edit form shows it. */
  command?: string
  /** An agent Togle knows that the person took off its lists: Settings lists it so that it can be added back. */
  removed?: boolean
}

/**
 * One way to sign in to an agent that asks for it before it starts a task (ACP `authMethods`): its id, and the words the agent gives it
 * ("Sign in with ChatGPT Subscription"). The agent does the signing in itself, in its own way (it opens its page in the browser).
 */
export interface SignInChoice {
  id: string
  name: string
}

/**
 * An agent Settings offers to add: what it is called, a line about it, and the command that starts it. The person types none
 * of it. `needs` is a program the command starts through that this computer does not have (`npx` or `uvx`): Add waits for it.
 */
export interface AgentChoice {
  id: string
  name: string
  description: string
  command: string
  needs?: 'npx' | 'uvx'
}

/**
 * What Add another agent lists. `found`: agents that are on this computer. `more`: agents that start through `npx` or `uvx`,
 * which fetch them the first time, from the ACP registry. `registry` is false when the registry could not be read (offline):
 * `more` is empty then, and `found` is what Togle knows by name.
 */
export interface AgentCatalog {
  found: AgentChoice[]
  more: AgentChoice[]
  registry: boolean
}

/**
 * What a `step` was, when it was neither a command nor a change of files: `read` files (in `paths`), `search` in the files,
 * `web` a page or a search of the web, `helper` another agent it gave work to, `plan` its own checklist, `think` its thinking,
 * `code` code it ran (its text, which can be many lines), `tool` any other tool, by its name.
 */
export type StepKind = 'read' | 'search' | 'web' | 'helper' | 'plan' | 'think' | 'code' | 'tool'

/** One thing on an agent's own checklist, as it stood. */
export interface PlanItem {
  text: string
  state: 'done' | 'doing' | 'todo'
}

/** One line of what happened in a task, for the window to show. */
export interface LogEntry {
  id: number
  at: number
  /** Cursor for the saved history strictly before this entry, when the agent supports paging. */
  historyBefore?: string
  /**
   * `you` said it, `agent` answered, `command` ran, `files` changed, `step` is anything else the agent did (see `step`), `asked`
   * is a request that waits, `note` is anything else worth saying.
   */
  kind: 'you' | 'agent' | 'command' | 'files' | 'step' | 'asked' | 'note'
  text: string
  /** Native transcript only. A provider may leave the last text undecided until the next tool or turn end. */
  phase?: 'progress' | 'pending'
  /** Live question this quoted answer was sent to, when the host knows the request. */
  replyTo?: string
  /** A live prompt is sent to this host first, then handed to its agent. */
  delivery?: 'sent' | 'delivered'
  /** The agent accepted this prompt into its input queue. */
  queued?: true
  /** Step state. Waiting for approval comes from a live request, and the outcome comes from the agent's record. */
  status?: 'running' | 'waiting-approval' | 'finished' | 'declined' | 'failed' | 'stopped'
  /** The files a `files` step changed, or a `read` step read. */
  paths?: string[]
  /** The pictures in what the person said (one pasted, a screenshot), by the key each is read with when it is shown. */
  images?: string[]
  attachments?: import('./remote-attachments').ChatAttachment[]
  /** What a `step` was. */
  step?: StepKind
  /** How long it took, in milliseconds, where the agent's record says so or its times tell. */
  took?: number
  /**
   * There is more to it that is asked for when it is opened (what a command printed, the words of its thinking, how a file
   * changed): the key to ask by. Of a change of files, each file's is this key, "#", and the file's place in `paths`. Left out
   * when there is nothing to open.
   */
  more?: string
  /** The checklist as it stood after a `plan` step. */
  plan?: PlanItem[]
}

/** What opening a step shows: what a command printed, the words of the agent's thinking, or how a file changed. */
export interface StepDetail {
  text: string
  /** Not all of it is kept: of what was printed only its end, of a change only its start. */
  cut: boolean
  /** It is how a file changed, a line for each: " " kept, "+" added, "-" taken out, "@@" where in the file. */
  diff?: boolean
}

/**
 * The model a task's agent works with now and how hard it was asked to think, as the agent's own record says it (an agent that tells
 * nothing of either has none: the window then says nothing). Each is as the agent writes it; `modelWords` (model-words.ts) puts it in
 * words for the window.
 */
export interface ModelInfo {
  /**
   * The model's id: "claude-opus-5-5", "gpt-6.2-sol". For a model the person just picked on Claude Code's screen it is the name Claude Code
   * gives it ("Fable 5.2"): its record has no id for it until its next answer.
   */
  model?: string
  /** The effort: "low", "medium", "high", "xhigh", "max" (Claude Code), "ultra" (Hermes). */
  effort?: string
  /** The agent reports this task is using Fast mode. */
  fast?: boolean
}

/** A request as the window shows it: with Togle's mark on a command that looks dangerous. */
export interface ViewRequest extends PendingRequest {
  /** Why the command looks dangerous, in plain words. Only a hint: the whole command is what runs. */
  danger?: string
}

export type SessionYolo = { enabled: boolean; version: string }

/** A task as the window shows it. */
export interface TaskView extends TaskInfo {
  /** Inbox checks and private background discussions have a separate entry point. */
  background?: true
  /** Separate the originating sign-in from the one currently available. */
  origin?: string
  accountChanged?: boolean
  /** The active native conversation when the same task continues in a different session. */
  sessionId?: string
  /** `runner:id`. */
  key: string
  /** Whether Togle runs it, so it can be answered, replied to and stopped here. */
  mine: boolean
  /** What it is doing or waiting for, in one line. */
  line: string
  pending: ViewRequest[]
  /** Automatic approval for this running session. Present when the agent supports it. */
  yolo?: SessionYolo
  /** Whether a command may still be running after Stop (Codex lets one finish), so the second press is offered. */
  commandsRunning: boolean
  /** Its agent's name, as the person reads it ("Codex", or the name given to an added agent). */
  agent?: string
  /** It stopped because its agent is signed out. */
  signedOut?: boolean
  /** The command that signs the agent in again, for an agent Togle knows. */
  fix?: string
  /** A requirement the agent reported while trying to run this task. */
  setup?: AgentSetupIssue
  /** It runs in a terminal of Togle's own: the person sees it and types into it there. */
  terminal?: boolean
  /** In such a task, the words it was given that its command had no place for: they wait to be typed in. */
  words?: string
  /**
   * It is a task whose screen is the agent's own, and Togle hears what the agent asks: a command that waits is shown above
   * the screen, to answer there or on the screen. The task runs in the background: with `terminal` too, its screen is open
   * in Togle; without, it is closed (or open in the person's own terminal) and the task goes on.
   */
  screen?: boolean
  /** This agent uses a chat protocol. Terminal opens a project shell alongside it. */
  folderTerminal?: true
  shellEnded?: true
  /** Opaque keys for extra shells belonging to this task alone. */
  paneKeys?: string[]
  /** Which screen is open: a new one starts the window's terminal afresh. */
  screenId?: string
  /** Why the screen is closed, when it closed by itself (it was opened in another window, or could not open). */
  screenClosed?: string
  /**
   * What it is about, in a few words, inside its project ("Pricing page"): given once, the first time Togle sees the task, and
   * never changed by Togle after. None until it is given, and none without an AI plan to give it.
   */
  subject?: string
  /** It finished (or stopped by an error) since the person last had it on screen: "done · new" until they open it. */
  fresh?: boolean
  /** It works in no project: it has no folder, or its folder is the person's home folder (an email check, a chat). */
  outsideProject?: boolean
  /** A scheduled job's schedule, as its agent says it ("every day at 8:00"): the row is the job, and how its last run went. */
  schedule?: string
  /** When a scheduled job runs next, in milliseconds. */
  nextRun?: number
  /**
   * What the person sent from Chat while the agent worked, and that waits to go in when its turn ends: an agent written to
   * on its own screen takes words only then. With why it did not go in yet, when it did not (`heldNote`), and whether it
   * waits for the person to send it (`heldPaused`: the task was stopped, or the words did not go in).
   */
  held?: string[]
  heldNote?: string
  heldPaused?: boolean
}

/** Only an inactive, ordinary local Codex conversation can be reviewed for
 * a different sign-in. Pending work must never follow an account switch. */
export function codexSwitchProblem(task: TaskView): string | undefined {
  if (profileAgent(task.runner) !== 'codex' || !task.origin || !task.accountChanged ||
      task.background || task.setup || task.schedule || task.pid || task.sessionId && task.sessionId !== task.id)
    return 'Sign back in to the original account to continue this conversation.'
  if (task.held?.length) return 'Remove queued messages before changing accounts.'
  if (task.state === 'working' || task.state === 'waiting' || task.pending.length || task.waitingFor ||
      task.commandsRunning || task.shells?.length || task.monitors?.length)
    return 'Finish or stop the current work before changing accounts.'
}

/** Whether a handoff can reach this conversation through its chat, including by resuming a saved task. */
export function taskHandoffProblem(task: TaskView): string | undefined {
  if (task.accountChanged) return 'Check the original account sign-in'
  if (task.signedOut) return 'It is signed out'
  if (runsInTerminal(task.runner) || (task.terminal && !task.screen)) return 'It runs in a terminal of its own'
  if (!task.mine && task.pid) return 'It runs in your terminal'
  if (!task.mine && (task.state === 'working' || task.state === 'waiting')) return 'Open it in Tasks first'
  return undefined
}

/** A blocked agent reports waiting. Stopped and failed tasks retain their own states. */
export function needsYou(task: Pick<TaskView, 'state'>): boolean {
  return task.state === 'waiting'
}

/** A turn can still be active while waiting for a decision. Background monitoring alone is separate. */
export function hasActiveTurn(task: Pick<TaskInfo, 'state' | 'turnOver'>): boolean {
  return task.state === 'waiting' || (task.state === 'working' && task.turnOver !== true)
}

/** A completed, unread turn stays new until its task is opened. */
export function isFresh(task: Pick<TaskView, 'state' | 'fresh'>): boolean {
  return task.state === 'idle' && task.fresh === true
}

/** How many files a task changed, by what its log says (each file once). A change that failed changed nothing. */
export function changedFiles(log: readonly LogEntry[]): number {
  return new Set(log.filter((entry) => entry.kind === 'files' && entry.status !== 'failed').flatMap((entry) => entry.paths ?? [])).size
}

/** Label the current turn's matching command requests for display. Keep the original transcript and its row IDs. */
export function commandsWithApproval(log: LogEntry[], pending: readonly PendingRequest[] = []): LogEntry[] {
  const commands = pending.filter(request => request.kind === 'command')
  if (!commands.length) return log
  let marked: LogEntry[] | undefined
  for (let i = log.length - 1; i >= 0 && commands.length; i--) {
    const entry = log[i]
    if (entry.kind === 'you' && !entry.queued) break
    if (entry.kind !== 'command' || entry.status !== 'running') continue
    const command = entry.text.trim()
    if (!command) continue
    const match = commands.findIndex(request => command === request.raw?.trim() || command === request.command?.trim())
    if (match === -1) continue
    commands.splice(match, 1)
    marked ??= log.slice()
    marked[i] = { ...entry, status: 'waiting-approval' }
  }
  return marked ?? log
}

export const WAITING_FOR_APPROVAL = 'Waiting for approval'

/**
 * What a task did, in one line, for the fold that holds its log: "5 steps: edited 2 files, ran 3 commands, 1 refused".
 * Undefined while it has done nothing but talk.
 */
export function stepsLine(log: readonly LogEntry[]): string | undefined {
  const count = stepCounts(log)
  if (!count.steps) return undefined
  const plural = (many: number, one: string, more: string): string => `${many} ${many === 1 ? one : more}`
  const parts = [
    ...(count.files ? [`edited ${plural(count.files, 'file', 'files')}`] : []),
    ...(count.ran ? [`ran ${plural(count.ran, 'command', 'commands')}`] : []),
    ...(count.running ? ['command result pending'] : []),
    ...(count.waiting ? [WAITING_FOR_APPROVAL.toLowerCase()] : []),
    ...(count.refused ? [`${count.refused} refused`] : []),
    ...(count.read ? [`read ${plural(count.read, 'file', 'files')}`] : []),
    ...(count.searches ? [`searched ${plural(count.searches, 'time', 'times')}`] : []),
    ...(count.web ? [`looked on the web ${plural(count.web, 'time', 'times')}`] : []),
    ...(count.helpers ? [`asked ${plural(count.helpers, 'helper', 'helpers')}`] : []),
    ...(count.tools ? [`used ${plural(count.tools, 'other tool', 'other tools')}`] : [])
  ]
  return `${plural(count.steps, 'step', 'steps')}: ${parts.join(', ')}`
}

/**
 * Whether an entry is something the agent did: a command, a change of files, or another step. Its thinking is not (it did nothing
 * yet), nor is its checklist (what it means to do).
 */
export const isWork = (entry: LogEntry): boolean => entry.kind === 'command' || entry.kind === 'files' || (entry.kind === 'step' && entry.step !== 'think' && entry.step !== 'plan')

/**
 * What a stretch of a task's log holds, counted: the steps in all, the files changed and the commands run (the refused ones
 * and the failed ones apart), and each other kind of step. Files read are counted once each.
 */
export function stepCounts(log: readonly LogEntry[]): { steps: number; files: number; ran: number; running: number; waiting: number; refused: number; failed: number; read: number; searches: number; web: number; helpers: number; plans: number; tools: number; thought: number } {
  const commands = log.filter((entry) => entry.kind === 'command')
  const refused = commands.filter((entry) => entry.status === 'declined').length
  const of = (step: StepKind): LogEntry[] => log.filter((entry) => entry.kind === 'step' && entry.step === step)
  const runs = [...commands, ...of('code')]
  const running = runs.filter(entry => entry.status === 'running').length
  const waiting = commands.filter(entry => entry.status === 'waiting-approval').length
  return {
    steps: log.filter(isWork).length,
    files: changedFiles(log),
    ran: runs.length - refused - running - waiting,
    running,
    waiting,
    refused,
    failed: commands.filter((entry) => entry.status === 'failed').length,
    read: new Set(of('read').flatMap((entry) => entry.paths ?? [entry.text])).size,
    searches: of('search').length,
    web: of('web').length,
    helpers: of('helper').length,
    plans: of('plan').length,
    tools: of('tool').length,
    // How long it thought in all, in milliseconds.
    thought: of('think').reduce((sum, entry) => sum + (entry.took ?? 0), 0)
  }
}

export interface TaskDetail {
  /** Current live update. Never appended to the log or replayed as an answer. */
  progress?: string
  task: TaskView
  log: LogEntry[]
}

/**
 * A task's conversation as its agent keeps it, for the Chat view: the last turns of it, oldest first. It holds what was said
 * before Togle opened the task too, which the live `log` of a task does not.
 */
export interface TaskHistory {
  /** Latest update for an open turn, separate from the conversation and its cursors. */
  progress?: string
  entries: LogEntry[]
  /** Unanswered follow-up questions in the current Codex turn. The agent can keep working. */
  questions?: import('./codex-questions').CodexQuestion[]
  /** Whether turns before these were left out: the rest can be asked for. */
  more: boolean
  /** Cursor for the next older page and, on a page read, the cursor that selected this page. */
  earlier?: string
  before?: string
  /**
   * What the person typed that the agent has in its own queue and has not taken in yet (Claude Code's: typed on its screen or sent from
   * Chat, the same queue), oldest first. It is not in `entries` until the agent takes it in. Chat shows it as the queue the agent's screen shows.
   */
  queued?: AgentQueuedPrompt[]
}

export type AgentQueuedPrompt = Pick<LogEntry, 'id' | 'at' | 'text'>

export const agentQueueWords = (history?: TaskHistory | null): string[] | undefined =>
  history?.queued?.map(entry => entry.text)

/** A command an agent has for a task ("/model"), in the agent's own words: Togle only lists what the agent tells it. */
export interface AgentCommand {
  /** Without the slash: "model". */
  name: string
  description: string
  /** What may follow the name, as the agent hints it: "<model>". */
  hint?: string
}

/** A model an agent can switch a task to, as the agent names it. */
export interface AgentModel {
  /** What follows "/model". */
  id: string
  name: string
  description: string
}

/** What a task's agent offers in the reply box when the person types "/". */
export interface TaskOffers {
  commands: AgentCommand[]
  models: AgentModel[]
}

/** What the reply box lists for the words in it. */
export type SlashList = { kind: 'commands'; items: AgentCommand[] } | { kind: 'models'; items: AgentModel[] }

const sameStart = (value: string, typed: string): boolean => value.toLowerCase().startsWith(typed)
const byName = <T extends { name: string }>(a: T, b: T): number => a.name.localeCompare(b.name)

/**
 * What to list for the words in a task's reply box, or null when there is nothing to: the agent's commands while a
 * "/" and the start of a name are all that is typed, and its models once "/model " is. Commands whose name starts with
 * what is typed come first; when none does, the ones that hold it anywhere (a plugin's "supabase:…").
 */
export function slashList(text: string, offers: TaskOffers): SlashList | null {
  const model = /^\/model\s+(\S*)$/i.exec(text)
  if (model && offers.models.length && offers.commands.some((command) => command.name === 'model')) {
    const typed = model[1].toLowerCase()
    const items = offers.models.filter((item) => item.id.toLowerCase().includes(typed) || item.name.toLowerCase().includes(typed))
    return items.length ? { kind: 'models', items } : null
  }
  const command = /^\/(\S*)$/.exec(text)
  if (!command) return null
  const typed = command[1].toLowerCase()
  const starts = offers.commands.filter((item) => sameStart(item.name, typed))
  const items = (starts.length ? starts : offers.commands.filter((item) => item.name.toLowerCase().includes(typed))).slice().sort(byName)
  return items.length ? { kind: 'commands', items } : null
}

/** What the person types to start a task. */
export interface StartRequest {
  /** The worker sign-in observed when the user reviewed the task. */
  expectedLogin?: string
  rememberProfile?: true
  /** Place a new local task in an explicit group. */
  group?: string
  runner: RunnerKind
  folder: string
  prompt: string
  title?: string
  /** The to-do item the task is for. Without one, the task goes on the to-do list as an item of its own. */
  todo?: TodoRef
  /** Internal only. The caller owns the guarded link to an existing item after delivery. */
  linkTodoAfterStart?: true
  /** A service review appears in Inbox and retains its own approval path. */
  background?: true
  /**
   * The task asks before every command and every change, whatever its agent's own settings say, as far as its agent lets Togle
   * make it ask (Claude Code and Codex do; Hermes keeps its own approvals). Only ever stricter: a task of an agent that
   * follows the person's own settings does so unless this is true.
   */
  asks?: boolean
}

/** The agent tasks connected to a call, and when each was last sent what was said. */
export interface CallAgents {
  /** The tasks, by key, in the order they were connected. */
  keys: string[]
  /** When what was said was last sent to each, in milliseconds. */
  sent: Record<string, number>
}

/** A call given to agents: running tasks that are told where it is saved, and perhaps a new task started with it. */
export interface GiveCall {
  /** The call, by its key (the one going on or about to start, or a saved one). */
  call: string
  /** Running tasks, by key. */
  tasks: string[]
  /** A new task to start with the call, besides. It needs words. */
  start?: { runner: RunnerKind; folder: string }
  /** What they are asked to do with it. A new task needs it; a running one may do without. */
  prompt: string
  /** The tasks given the call stay connected to it, so that Send finds them again. */
  connect?: boolean
}

/** What giving a call did for one task: it was sent, or why it was not. */
export interface GiveResult {
  key: string
  ok: boolean
  problem?: string
  /** For the new task the call started: its title, to say what was started. */
  title?: string
}

/**
 * What the task box opens with, besides what was typed in it before: a saved call to work from, the words to start with
 * and the to-do item they are, and the agent and folder to use.
 */
export interface TaskBoxOpen {
  /** A reviewed local assignment can request a title and stricter asking.
   * Neither setting can weaken the agent's own permission policy. */
  title?: string
  asks?: true
  newTask?: true
  attach?: { title: string; path: string }
  prompt?: string
  todo?: TodoRef
  runner?: RunnerKind
  folder?: string
  device?: string
  remoteCall?: string
  group?: string
}

/** One question an agent asks the person, with the answers it suggests. */
export interface AgentQuestion {
  id: string
  text: string
  options: string[]
  /** Whether an answer of their own words is welcome. */
  free: boolean
  /** Whether what they type is a secret (a password), so it is not shown or kept. */
  secret: boolean
}

/** What a task Togle runs needs from the person right now, for the small notice and the mark on the tray. */
export interface TaskAttention {
  key: string
  runner: RunnerKind
  /** Its agent's name, for an agent Togle does not know by name. */
  agent?: string
  title: string
  folder: string
  state: TaskState
  /** What waits to be allowed or answered, oldest first. */
  pending: ViewRequest[]
  /** What the task is doing or said last, in a line. */
  line: string
  /** Activity observed by Togle, used to count what happened during the turn. */
  log?: readonly LogEntry[]
  /** As in TaskView: it stopped because its agent is signed out, and what signs it in again. */
  signedOut?: boolean
  fix?: string
  /** As in TaskView: it runs in a terminal of Togle's own, and so does not wait for a reply once it ended. */
  terminal?: boolean
  /** As in TaskView: what a task waits for on its own screen, when Togle has no request of its own for it. */
  waitingFor?: string
  yolo?: SessionYolo
}

/** A small notice: a task waits for the person, or it finished. */
export interface TaskNotice {
  /** What it is about, so the same thing is not shown twice: the task and its request, or the task and the turn that ended. */
  id: string
  kind: 'waiting' | 'done' | 'failed'
  /** The task, by its key. */
  key: string
  /** The agent's display name, separate from its project. */
  agent: string
  deviceName?: string
  title: string
  /** The agent and the folder: "Codex · api-server". */
  where: string
  /** Follows `where`: "wants to run", "wants to change", "asks", "waits on its screen", "finished", "stopped with an error", "is signed out". */
  says: string
  /** The command in full, the files, the question, or what the finished task said last. */
  detail: string
  /** An activity summary for system notifications, without conversation text or paths. */
  activity?: string
  /** A short excerpt of this turn's outcome, for notifications with previews enabled. */
  result?: string
  /** The reason supplied with an approval request. */
  reason?: string
  detailKind: 'command' | 'files' | 'question' | 'words'
  /** The request the buttons answer. */
  requestId?: string
  /** Refuse is offered: a command or a change can always be refused. */
  canRefuse: boolean
  /** Allow once is offered: only when all of what is asked is shown here and it does not look dangerous. */
  canAllow: boolean
  /** Why the command looks dangerous, in plain words. */
  danger?: string
  /** How many other tasks wait too. */
  others: number
}

export const CONNECTOR_TOOL_NAME = /^mcp__([\w.-]+?)__([\w.-]+)$/

/** What a waiting task asks. */
export interface PendingRequest {
  id: string
  kind: 'command' | 'edit' | 'question'
  /** A command as it should be read: the shell's wrapping taken off. */
  command?: string
  /** The command exactly as the agent sent it. */
  raw?: string
  /** A connector tool's name for previews. Its full arguments belong in the approval card. */
  connector?: string
  folder?: string
  reason?: string
  /** The files an edit changes, or the folder it asks to write in. */
  files?: string[]
  questions?: AgentQuestion[]
  /** Per-instance identifier issued by the Codex adapter for a live requestUserInput, distinct from its reusable RPC id. */
  codexInputId?: string
  /** A queued Codex question has its own answer box. Regular messages can still steer the turn. */
  codexFollowup?: true
  /** Public ChatGPT app page for a live Codex connector sign-in. */
  appSignIn?: string
  /** Per-instance ID for a permission request whose details can be reviewed on another device. */
  remoteApprovalId?: string
  /** The terminal is waiting on Togle and has no native decision controls. */
  terminalApproval?: true
  /** The agent also offers "always allow this". It is never passed on to another device. */
  offersAlways: boolean
  /**
   * For a command, when the agent offers it: what "always allow" would make the agent remember, in words that say how
   * far it reaches ("Always allow this command in api-server", "Always allow commands that start with npm run"). It is
   * the button's words. Never offered for a command that looks dangerous.
   */
  always?: string
}

/** The person's answer to a command or an edit. `allow-always` is only for a request that offers `always`. */
export type Decision = 'allow-once' | 'allow-always' | 'refuse'

export type TaskEvent =
  | { type: 'state'; state: TaskState }
  | { type: 'model' }
  | { type: 'title'; title: string }
  | { type: 'progress'; text: string }
  | { type: 'message'; text: string }
  | { type: 'request'; request: PendingRequest }
  | { type: 'request-ended'; id: string; outcome: 'allowed' | 'always' | 'refused' | 'answered' | 'cancelled'; automatic?: true }
  | { type: 'command'; command: string; status: 'started' | 'finished' | 'declined' | 'failed'; exitCode: number | null }
  | { type: 'files'; paths: string[] }
  // `error` is what to show of a failed turn, which can be the agent's own words; `fault`, when given, is what its program
  // said went wrong, apart from those words (the agent's words never decide that it is signed out).
  | { type: 'turn-ended'; outcome: 'completed' | 'interrupted' | 'failed'; error: string | null; fault?: string; setup?: AgentSetupIssue }
  | { type: 'first-message-delivered' }
  | { type: 'error'; message: string }
  // The agent emptied the conversation ("/clear"): what was said before is not part of the task any more.
  | { type: 'cleared' }
  // The screen of a task that runs in the background was opened or closed here.
  | { type: 'screen'; shown: boolean }
  // What the task runs in the background changed (a command began, or ended).
  | { type: 'shells' }
  | { type: 'ended'; reason: 'closed' | 'crashed' }
