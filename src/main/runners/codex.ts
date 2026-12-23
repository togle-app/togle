import { connectorSignIn, declineRequest, signInChoices } from '@shared/connector-signin'
import { accountOf } from './account'
import { managedProgram } from './agent-programs'
import { CodexAccountLogin } from './codex-login'
// Desktop runs the --no-daemon TUI as the sole writer. Its isolated stdio client handles discovery, saved history and sign-in.
// The shared-server path below is used on hosts that run Codex as a daemon. It runs each task as a thread on the server and
// opens the thread's screen when someone looks at it: Codex's own terminal program, `codex --remote unix:// resume <thread>`, in
// a terminal of Togle's own. The person has the program they know, with its keys and commands, and the thread goes on when the
// screen is closed and when Togle quits: the server, not Togle, runs it. Togle is a second client of the server beside the
// screen. It hears what the thread does and what it asks, and an answer given in either place is enough: the other is told it
// was answered (`serverRequest/resolved`). Codex's sign-in and settings are the person's own; Togle touches neither.
//
// What trying Codex 0.169 (the server) with Codex 0.166 (its screen) on Windows showed, which this follows:
// - A client joins the server through `codex app-server proxy` and a WebSocket (codex-link.ts). `thread/start` subscribes the
//   client to its thread; `thread/resume` subscribes it to one that exists (it needs a first message: "no rollout found"
//   before). Status changes reach every client; a thread's items and what it asks reach the subscribed ones.
// - What a thread asks reaches the screen and every subscribed client at once. Whoever answers first wins. A request that is
//   still open when every client has gone stays open, and is sent again to the next client that joins the thread.
// - A command already running goes on when the screen or Togle is gone, and the turn goes on to its answer with nobody
//   connected. `turn/interrupt` ends the turn but not a command already running: Stop's second press ends that.
// - A thread started with no `approvalPolicy` and `sandbox` follows the person's own Codex settings, as in their terminal.
// - The server may report a thread `notLoaded` in the middle of a turn: that is not read as "not running" while a turn is.
import { execFile, spawn } from 'node:child_process'
import { createHash, randomUUID } from 'node:crypto'
import { promises as fs } from 'node:fs'
import { homedir } from 'node:os'
import path from 'node:path'
import { CODEX_THREAD_IN_USE, type AgentQuestion, type ModelInfo, type StepDetail, type TaskHistory, type TaskInfo } from '@shared/runner'
import type { TerminalSize } from '@shared/remote-terminal'
import { filePathsForTerminal } from '@shared/pasted-pictures'
import type { SessionHandoff } from '@shared/reach'
import { askedLine, compactLine } from './session-text'
import type { RunnerUsage } from '@shared/runner-usage'
import { codexPlan, codexThreadCost, codexThreadTokens, SessionCosts } from './usage'
import { codexUsageFiles, TranscriptUsage } from './transcript-usage'
import { cliVersion, newerVersion, upgradeBusy, upgradeChanged, upgradeProblem, type AgentUpgrade } from '@shared/agent-upgrade'
import { daemonPid, daemonState, restartDaemon, startDaemon } from './codex-daemon'
import { answerCodexQuestion, type CodexQuestion } from '@shared/codex-questions'
import { codexEntries, pendingCodexQuestions } from './codex-history'
import { codexFormat, codexItemReply, codexNotification, codexPage, codexReply, codexState as stateOf, codexThreadReply, codexTurnReply, codexWaitingFor as waitingOf } from './session-formats/codex'
import { codexPicturePosition, readCodexPicture } from './codex-pictures'
import { isFileKey } from './file-changes'
import { detailOf, diffOf } from './step-detail'
import { WsRpcPeer } from './codex-link'
import { type Id, JsonRpcPeer, NO_ANSWER, type PeerHandlers, RpcError, type RpcPeer, isRecord, list, rec, text } from './jsonrpc'
import { keepJson } from './keep'
import { endCommandsMatching, unwrapShell } from './process-tree'
import { type Answer, TaskBase } from './task-base'
import { cleanWords, loadPty, openTerminal, refuseCommand, TerminalTask, type TerminalChunk } from './terminal'
import { codexEditor } from './codex-editor'
import { CODEX_REPLY_UNCONFIRMED } from '@shared/chat-delivery'
import { HookServer, type HookVerdict } from './claude-hooks'
import { directPermission, directPermissionFlags } from './codex-permissions'
import type { Backend, Detected, ResumeOptions, ScreenSide, StartOptions, TaskHandle, TerminalSide, WrapRunnerCommand } from './types'

export interface CodexOptions {
  /** Additional profiles run on their own app server, never the default daemon. */
  isolated?: boolean
  directTerminal?: boolean
  /** What starts Codex, before the word `app-server`. Found on this computer when left out. */
  command?: string[]
  wrapCommand?: WrapRunnerCommand
  /** Notify Togle when the CLI signs in, switches accounts, or signs out. */
  accountChanged?: () => void
  env?: NodeJS.ProcessEnv
  /** Togle's version, told to Codex. */
  version?: string
  /** Request the input tool on a new private pilot thread, without changing Codex's saved settings. */
  pilotInputTool?: boolean
  /** Where what its screens print goes, for the window. Required: a screen whose words are not told shows only what it had printed when it was opened. */
  told: (chunk: TerminalChunk) => void
  /** A folder of Togle's own where the threads Togle runs are listed between runs: those that go on while Togle is closed are heard again. Without one, nothing is kept. */
  keep?: string
  /** The process Codex's shared server runs as, when one does: found by its command line when left out. */
  serverPid?: () => Promise<number | null>
  /** How often a lost connection to the shared server is tried again, in milliseconds. */
  retryMs?: number
}

const NATIVE: Record<string, { pkg: string; triple: string }> = {
  'win32-x64': { pkg: 'codex-win32-x64', triple: 'x86_64-pc-windows-msvc' },
  'win32-arm64': { pkg: 'codex-win32-arm64', triple: 'aarch64-pc-windows-msvc' }
}
const apiBilling = (type: string): boolean => ['apiKey', 'amazonBedrock', 'gcp'].includes(type)

// The newest turns shown with every step (as many as the other agents' first look); and how many pages of a hundred older ones
// "show earlier" brings.
const RECENT_TURNS = 12
// For how many threads what their steps hold is kept.
const DETAILS_KEPT = 4
const OLDER_PAGES = 3

const run = (file: string, args: string[]): Promise<string> =>
  new Promise((resolve, reject) => {
    execFile(file, args, { windowsHide: true, timeout: 15_000 }, (error, stdout) => (error ? reject(error) : resolve(stdout)))
  })

const firstLine = async (file: string, name: string): Promise<string | null> => {
  try {
    return (await run(file, [name])).split(/\r?\n/).map((line) => line.trim()).find(Boolean) ?? null
  } catch {
    return null
  }
}

const exists = (file: string): Promise<boolean> => fs.access(file).then(() => true, () => false)

/** The program that starts Codex, or null when it is not on this computer. `TOGLE_CODEX_PATH` names it by hand. */
export async function findCodex(wrapCommand?: WrapRunnerCommand): Promise<string | null> {
  const forced = process.env.TOGLE_CODEX_PATH
  if (forced && (await exists(forced))) return forced
  if (process.platform !== 'win32') {
    const [program, ...args] = wrapCommand?.(['which', 'codex']) ?? ['which', 'codex']
    const native = (await run(program, args).catch(() => '')).split(/\r?\n/).map(line => line.trim()).find(Boolean)
    return managedProgram('codex',native,wrapCommand)
  }
  // npm puts a codex.cmd shim by the real program, and the real program is what Node can start.
  const shim = await firstLine('where', 'codex.cmd')
  const native = NATIVE[`${process.platform}-${process.arch}`]
  if (shim && native) {
    const exe = path.join(path.dirname(shim), 'node_modules', '@openai', 'codex', 'node_modules', '@openai', native.pkg, 'vendor', native.triple, 'bin', 'codex.exe')
    if (await exists(exe)) return managedProgram('codex',exe)
  }
  return managedProgram('codex',await firstLine('where', 'codex.exe'))
}

const policy = (asks: boolean | undefined): Record<string, unknown> => (asks ? { approvalPolicy: 'untrusted', sandbox: 'workspace-write' } : {})

/** The folder a thread works in: older Codex tells it as `cwd`, newer as the first of its `environments`. */
const folderOf = (thread: Record<string, unknown>): string => text(thread.cwd) || text(codexFormat.read.environment(list(thread.environments)[0]).cwd)

const titleOf = (thread: Record<string, unknown>): string => text(thread.name).trim() || compactLine(text(thread.preview)) || 'Codex task'

/** A thread's id is a UUID: anything else could be read as a flag by the program it is handed to. */
const THREAD_ID = /^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/i

const infoOf = (thread: Record<string, unknown>, live: CodexTask | DirectCodex | undefined, shared: boolean): TaskInfo => {
  const loaded = codexFormat.read.threadStatus(thread.status).type !== 'notLoaded'
  const state = live ? live.state : stateOf(thread.status)
  const title = live?.title || titleOf(thread)
  // Codex's preview of a thread is the start of what was asked first in it.
  const asked = askedLine(text(thread.preview), title)
  return {
    id: text(thread.id),
    runner: 'codex',
    title,
    ...(asked ? { asked } : {}),
    folder: folderOf(thread) || live?.folder || '',
    state,
    updatedAt: (typeof thread.updatedAt === 'number' ? thread.updatedAt : 0) * 1000,
    // On the shared server a thread that is loaded there goes on without any window, and its screen is opened.
    ...(shared && (loaded || live) ? { job: text(thread.id) } : {}),
    ...(state === 'waiting' && !live?.pending.length ? { waitingFor: live?.waitingFor ?? waitingOf(thread.status) } : {})
  }
}

const decisionOf = (answer: Answer): 'accept' | 'decline' | 'cancel' => (answer.kind === 'cancelled' ? 'cancel' : answer.kind === 'decision' && answer.decision !== 'refuse' ? 'accept' : 'decline')
/**
 * A command's answer. Always: Codex keeps the rule it proposed (the words commands start with) and runs matching commands
 * from then on without asking, wherever they run; the button says so.
 */
const commandDecisionOf = (answer: Answer, amendment: string[]): unknown =>
  answer.kind === 'decision' && answer.decision === 'allow-always' && amendment.length ? { acceptWithExecpolicyAmendment: { execpolicy_amendment: amendment } } : decisionOf(answer)

/** Codex encodes a tool review as an empty MCP form. Only show the
 * canonical server, tool, and complete JSON input. An MCP server can also
 * send a form, so its metadata never gives it permission to run under YOLO. */
function connectorReview(params: Record<string, unknown>) {
  if (params.mode !== 'form' || params.url != null) return
  const meta = rec(params._meta)
  const schema = rec(params.requestedSchema)
  if (meta.codex_approval_kind !== 'mcp_tool_call' || !isRecord(meta.tool_params) ||
      schema.type !== 'object' || !isRecord(schema.properties) || Object.keys(schema.properties).length ||
      Object.keys(schema).some(key => key !== 'type' && key !== 'properties')) return
  const server = text(params.serverName)
  const tool = text(meta.tool_name)
  if (![server, tool].every(name => /^[\w.-]{1,120}$/.test(name) && !name.includes('__'))) return
  const connector = `mcp__${server}__${tool}`
  const raw = connector + '\n' + JSON.stringify(meta.tool_params)
  return { connector, raw, command: raw }
}

/** The environment of a screen: this computer's, as a terminal gives it. */
const screenEnv = (base: NodeJS.ProcessEnv): Record<string, string> => {
  const env: Record<string, string> = {}
  for (const [key, value] of Object.entries(base)) if (value !== undefined && key !== 'ELECTRON_RUN_AS_NODE') env[key] = value
  return { ...env, TERM: 'xterm-256color', COLORTERM: 'truecolor' }
}

// Only the attached TUI gets these key bindings. Avoid features.* overrides:
// they can request a restart of the shared server while other clients are busy.
// Togle owns session selection and split panes. Codex still owns editing, approvals and scrolling.
const attachedView = [
  '-c', 'tui.keymap.global.open_agents=[]',
  '-c', 'tui.keymap.global.leader=[]',
  '-c', 'tui.keymap.global.toggle_side_conversation=[]'
]

class CodexDraining extends Error {
  constructor() {
    super('Codex is finishing running work and cannot open a new connection yet. Your conversation is saved. Try again when the work finishes.')
  }
}

/** One screen: Codex's own program on a thread, in a terminal of Togle's own. It is over with its program, and the thread goes on. */
class CodexScreen extends TerminalTask {
  /** How its program ended: 0 or 130 (Ctrl+C) when the person left, anything else when Codex could not open it. */
  code: number | undefined

  constructor(id: string, title: string, folder: string, term: ConstructorParameters<typeof TerminalTask>[5], told: (chunk: TerminalChunk) => void, gone: () => void, readonly screenId: string) {
    super('codex', id, title, folder, 'Codex', term, undefined, told, gone)
  }

  protected override get tag(): string {
    return this.screenId
  }

  protected override exited(code: number, signal?: number): void {
    this.code = code
    super.exited(code, signal)
  }
}

// The --no-daemon TUI owns the live turn. A different app-server can read
// its saved messages, but cannot tell when it is working or accept its input.
export class DirectCodex extends CodexScreen implements ScreenSide {
  protected override releases = true
  readonly takesWordsWhileWorking = true
  private activity?: 'working' | 'idle'
  private workRevision = 0
  private editing = false
  private keys = 0
  private inspecting = false
  private leaving?: Promise<void>
  private readonly readQuestions?: (count: number) => Promise<CodexQuestion[]>
  private queued = 0
  private retained = false
  private queueRevision = 0
  private retryRead?: ReturnType<typeof setTimeout>
  private answering?: string

  protected override readonly supportsYolo: boolean

  constructor(...args: [...ConstructorParameters<typeof CodexScreen>, permissions?: boolean, readQuestions?: DirectCodex['readQuestions']]) {
    const [id, title, folder, term, told, gone, screenId, permissions = false, readQuestions] = args
    super(id, title, folder, term, told, gone, screenId)
    this.supportsYolo = permissions
    this.readQuestions = readQuestions
    this.screenBuffer.onTitle(title => {
      if (!this.open) return
      if (title === 'Ready') {
        this.activity = 'idle'
        if (this.retained) this.queueChanged(0)
      }
      else if (title === 'Working' || title === 'Starting' || title === 'Compacting') {
        this.activity = 'working'
        if (title !== 'Starting') this.workRevision++
      }
      else return
      if (!this.waitingFor) this.setBase(this.activity)
    })
    this.onOutput(() => { void this.observe() })
  }

  async permission(event: Record<string, unknown>, gone: AbortSignal): Promise<HookVerdict> {
    if (!this.supportsYolo || !this.open || this.leaving || gone.aborted) return null
    const request = directPermission(event, this.job, this.folder)
    if (!request) return null
    const cancel = () => this.dropRequest(request.id, 'cancelled')
    gone.addEventListener('abort', cancel, { once: true })
    try {
      const answer = await this.ask(request, { autoApprove: true, reviewRemotely: true })
      if (gone.aborted || !this.open || this.leaving || answer.kind !== 'decision') return null
      return answer.decision === 'allow-once' ? { behavior: 'allow' } :
        { behavior: 'deny', message: 'The user declined this request in Togle.' }
    } finally { gone.removeEventListener('abort', cancel) }
  }

  protected override exited(code: number, signal?: number) {
    this.queueChanged(0)
    this.cancelRequests()
    if (this.yolo?.enabled) this.setYolo()
    super.exited(code, signal)
  }

  // Follow-ups are separate from approval hooks. Read structured IDs and choices
  // only when the attached TUI advertises a live question. A late read cannot
  // reopen a question after a native answer, another turn or a terminal exit.
  private queueChanged(count: number, working = false) {
    // Sending from the main prompt hides the entire native queue, even
    // when just one question was answered. Keep verified siblings only for
    // this working turn and recheck their IDs before accepting an answer.
    if (!count && working && this.retained) {
      this.queued = 0
      return
    }
    if (count === this.queued && !(this.retained && !count)) return
    this.retained = false
    this.queued = count
    const revision = ++this.queueRevision
    clearTimeout(this.retryRead)
    for (const request of this.pending) {
      if (request.codexFollowup && request.id !== this.answering) this.dropRequest(request.id, 'cancelled')
    }
    if (count && this.readQuestions) void this.loadQuestions(count, revision, 0)
  }

  private async loadQuestions(count: number, revision: number, attempt: number) {
    const questions = await this.readQuestions!(count).catch(() => [])
    if (!this.open || this.leaving || revision !== this.queueRevision) return
    if (questions.length !== count) {
      // The PTY redraw can precede the saved turn. Leave the native prompt
      // available during a bounded retry, without reading history each frame.
      const delay = [200, 600, 1500, 4000][attempt]
      if (delay) this.retryRead = setTimeout(() => void this.loadQuestions(count, revision, attempt + 1), delay)
      return
    }
    this.waitingFor = undefined
    for (const question of questions) {
      const id = randomUUID()
      void this.ask({
        id, kind: 'question', offersAlways: false, codexInputId: id, codexFollowup: true,
        questions: [{ id: question.id, text: question.title, options: question.options, free: true, secret: false }]
      })
    }
    this.setBase(this.activity ?? 'working')
  }

  override async reply(requestId: string, text: string) {
    const request = this.pending.find(item => item.id === requestId && item.codexFollowup)
    const question = request?.questions?.[0]
    if (!question || (!this.queued && !this.retained)) throw new Error('That Codex question is no longer available.')
    if (!text.trim()) throw new Error('Enter an answer to Codex.')
    if (this.answering) throw new Error('Codex is still receiving your answer.')
    this.answering = requestId
    const revision = this.queueRevision
    try {
      if (!this.queued) {
        const count = this.pending.filter(item => item.codexFollowup).length
        const saved = await this.readQuestions!(count)
        if (!saved.some(item => item.id === question.id && item.title === question.text))
          throw new Error('Codex has not confirmed this question. Check the session before replying.')
      }
      const message = answerCodexQuestion({ id: question.id, title: question.text, options: question.options }, text.trim())
      await this.submitEditor(message, revision)
      super.reply(requestId, text)
    } finally {
      this.answering = undefined
      if (revision !== this.queueRevision) this.dropRequest(requestId, 'cancelled')
    }
  }

  private async observe() {
    if (this.inspecting) return
    this.inspecting = true
    try {
      while (this.open) {
        const at = this.printed
        const view = await this.screenBuffer.inspect(codexEditor)
        if (!view || !this.open) return
        if (at !== this.printed) continue
        if (view.locked || view.waiting) {
          this.queueChanged(0)
          this.waitingFor = view.locked ? CODEX_THREAD_IN_USE : view.waiting
          this.setBase('waiting')
        } else if (view.draft) {
          this.queueChanged(view.queued ?? 0, this.activity === 'working' || !!view.working)
          this.waitingFor = view.queued && !this.pending.some(request => request.codexFollowup) ? 'an answer' : undefined
          this.setBase(this.waitingFor ? 'waiting' : this.activity ?? (view.working ? 'working' : 'idle'))
        }
        return
      }
    } finally { this.inspecting = false }
  }

  readonly stopsOnQuit = true
  get screen(): ScreenSide { return this }
  get pid() { return this.program }
  get open() { return this.program !== null }
  get closed() { return undefined }
  get job() { return this.id! }
  get line() { return `codex --no-daemon resume ${this.job}` }
  session() { return this.job }
  async show(check?: () => void) { check?.() }
  hide() { return this.close() }
  override close() {
    return this.leaving ??= this.release()
  }
  private async release() {
    await super.close()
    // On Windows the PTY can report exit after the process tree has gone.
    // Do not let an immediate Continue reuse the closing terminal.
    const until = Date.now() + 5000
    while (this.open && Date.now() < until) await new Promise(resolve => setTimeout(resolve, 25))
    if (this.open) throw new Error('Codex is still closing. Try again in a moment.')
  }
  get closingScreen() { return this.leaving }
  override write(data: string) {
    this.keys++
    super.write(data)
  }

  // A burst of raw characters followed by CR is interpreted as a multiline
  // paste by Codex, including when the text is short or ends in a path.
  // Wait for real editor transitions, and never retry Enter on a new screen.
  override send(message: string) {
    return this.submitEditor(filePathsForTerminal(message))
  }

  private async submitEditor(message: string, revision?: number) {
    const input = cleanWords(message).trim().replace(/\r\n?|\n/g, '\r').replace(/\t/g, ' ')
    if (!input) return
    refuseCommand(input)
    if (this.editing) throw new Error('Codex is still receiving your last message. Try again in a moment.')
    this.editing = true
    const keys = this.keys
    try {
      await this.waitForEditor('ready', keys, revision)
      super.write('\x1b[200~' + input + '\x1b[201~')
      await this.waitForEditor('pasted', keys, revision)
      const idle = this.activity === 'idle' ? this.workRevision : undefined
      this.retained = this.pending.some(request => request.codexFollowup && request.id !== this.answering)
      super.write('\r')
      await this.waitForEditor('submitted', keys, revision, idle)
    } finally { this.editing = false }
  }

  private async waitForEditor(step: 'ready' | 'pasted' | 'submitted', keys: number, revision?: number, idle?: number) {
    const until = Date.now() + 3000
    do {
      const view = await this.screenBuffer.inspect(codexEditor)
      if (!this.open) throw new Error('The Codex terminal closed. Check the conversation before sending again.')
      if (view?.locked || this.waitingFor === CODEX_THREAD_IN_USE) throw new Error(CODEX_THREAD_IN_USE)
      if (keys !== this.keys) throw new Error('The Codex prompt changed. Check Terminal before sending again.')
      if (revision !== undefined && step !== 'submitted' && (revision !== this.queueRevision || (view?.queued ?? 0) !== this.queued))
        throw new Error('The Codex question changed. Check Terminal before replying again.')
      if (this.pending.some(request => !request.codexFollowup)) {
        if (step === 'submitted') return
        throw new Error('Answer the pending request before sending another message.')
      }
      if (view?.waiting || this.waitingFor) {
        if (step === 'submitted' && view?.waiting) return
        throw new Error('Codex needs your answer in Terminal before it can take a message.')
      }
      if (step === 'ready' && view?.draft === 'filled')
        throw new Error('There is already a draft in Terminal. Send or clear it before replying in Chat.')
      if (this.bracketedPaste && view?.draft === (step === 'pasted' ? 'filled' : 'empty') &&
          (idle === undefined || idle !== this.workRevision || view.working)) return
      await new Promise(resolve => setTimeout(resolve, 40))
    } while (Date.now() < until)
    throw new Error(step === 'ready' ? 'Codex is not ready for a message. Check Terminal.'
      : CODEX_REPLY_UNCONFIRMED)
  }
}

const NOT_ANSWERED = 'The person did not answer.'

/** Keep replay protection local to one thread and bounded even for long sessions. */
function remember(seen: Set<string>, id: string): void {
  seen.add(id)
  if (seen.size > 128) seen.delete(seen.values().next().value!)
}

class CodexTask extends TaskBase implements ScreenSide {
  readonly runner = 'codex' as const
  protected override readonly supportsYolo = true
  private turnId: string | null = null
  /** A live turn can start or finish while an earlier read or start is in flight. */
  private turnRevision = 0
  private readonly endedTurns = new Set<string>()
  private readonly replies = new Set<string>()
  private stopped = false
  /** The turn that was running when Stop was pressed. */
  private stoppedTurn: string | null = null
  /** Closing: what waits is left open on the server, for the screen or the next client, and not answered. */
  private releasing = false
  /** Requests someone else answered: nothing is sent for them. */
  private readonly elsewhere = new Set<string>()
  /** Requests handled only by the CLI. These can arrive without a waiting
   * status flag, or while a separate tool is still running on this turn. */
  private readonly screenRequests = new Map<string, string>()
  /** Commands in progress: item id to the command as Codex sent it. */
  private readonly running = new Map<string, string>()
  /** The files each edit in progress changes: item id to paths. */
  private readonly edits = new Map<string, string[]>()
  private screenTask: CodexScreen | null = null
  private readonly phoneScreens = new Set<CodexScreen>()
  private screenGeneration = 0
  private screens = 0
  closed: string | undefined
  fast?: boolean

  constructor(private readonly server: CodexServer, thread: Record<string, unknown>) {
    super()
    this.id = text(thread.id)
    this.title = titleOf(thread)
    this.folder = folderOf(thread)
    this.waitingFor = waitingOf(thread.status)
    this.setBase(stateOf(thread.status))
  }

  private get thread(): string {
    return this.id ?? ''
  }

  serviceTier(tier: unknown): void {
    if (tier !== null && typeof tier !== 'string') return
    const fast = tier === 'priority'
    if (fast === this.fast) return
    this.fast = fast
    this.emit({ type: 'model' })
  }

  // ---- The screen (a thread on the shared server) ----

  get screen(): ScreenSide | undefined {
    return this.server.shared ? this : undefined
  }

  get terminal(): TerminalSide | undefined {
    return this.screenTask ?? undefined
  }

  get pid(): number | null {
    return null
  }

  get job(): string {
    return this.thread
  }

  get open(): boolean {
    return this.screenTask !== null
  }

  get screenId(): string | undefined {
    return this.screenTask?.screenId
  }

  get line(): string {
    return `codex resume ${this.thread}`
  }

  session(): string {
    return this.thread
  }

  async show(checkAccess?: () => void, size?: TerminalSize): Promise<void> {
    if (this.screenTask || !this.server.shared) return
    const task = await this.startScreen(false, checkAccess, size)
    this.closed = undefined
    this.screenTask = task
    this.emit({ type: 'screen', shown: true })
    this.server.context.look()
  }

  /** The same daemon thread, with a separate grid, draft and viewport for each phone. */
  async phoneScreen(checkAccess: () => void, size: TerminalSize): Promise<CodexScreen> {
    const task = await this.startScreen(true, checkAccess, size)
    this.phoneScreens.add(task)
    return task
  }

  private async startScreen(phone: boolean, checkAccess?: () => void, size?: TerminalSize): Promise<CodexScreen> {
    const generation = this.screenGeneration
    if (this.releasing || !this.server.shared) throw new Error('This session is closed.')
    if (!THREAD_ID.test(this.thread)) throw new Error('That is not a thread Codex knows.')
    const pty = await loadPty()
    if (!pty) {
      const reason = 'Togle cannot open a terminal on this computer.'
      if (!phone) this.closed = reason
      throw new Error(`${reason} The task goes on: ${this.line} opens it in your own terminal.`)
    }
    // A terminal opened just after /logout can beat the next task report.
    // Don't start the CLI's separate, unreachable localhost login on a VPS.
    if (checkAccess && this.server.context.accountChanged) {
      const status = rec(await this.server.peer.request('account/read', { refreshToken: false }, 5000))
      if (status.account === null && status.requiresOpenaiAuth === true) {
        this.server.context.accountChanged()
        throw new Error('Sign in with ChatGPT in Togle to open this terminal.')
      }
    }
    checkAccess?.()
    if (this.releasing || generation !== this.screenGeneration) throw new Error('This session is closed.')
    const { command, env, told } = this.server.context
    const task: CodexScreen = new CodexScreen(
      this.thread,
      this.title,
      this.folder,
      openTerminal(pty, command[0], [...command.slice(1), '--remote', 'unix://', 'resume', this.thread, ...attachedView],
        this.folder || process.cwd(), screenEnv(env), size),
      phone ? () => {} : told,
      () => phone ? this.phoneScreens.delete(task) : this.screenEnded(task),
      `${this.thread.slice(0, 8)}-${++this.screens}`
    )
    return task
  }

  /** The thread runs on Codex's own server, and any number of screens can show it. */
  async free(): Promise<boolean> {
    return true
  }

  async hide(): Promise<void> {
    this.screenGeneration++
    const phones = [...this.phoneScreens]
    this.phoneScreens.clear()
    const task = this.screenTask
    if (task) {
      this.screenTask = null
      this.emit({ type: 'screen', shown: false })
    }
    await Promise.all([...phones, ...(task ? [task] : [])].map(view => view.close()))
  }

  /** The program of a screen ended: the person left it, or it could not open (the server is not there). */
  private screenEnded(task: CodexScreen): void {
    if (this.screenTask !== task) return
    this.screenTask = null
    const said = cleanWords(task.read().text).split(/\r?\n/).map((line) => line.trim()).filter(Boolean)
    // A screen that could not open prints why and ends with an error; one the person left ends well.
    if (task.code !== 0 && task.code !== 130 && said.length > 0) this.closed = said.at(-1)?.slice(0, 200)
    this.emit({ type: 'screen', shown: false })
    this.server.context.look()
  }

  // ---- What the person does ----

  async send(message: string): Promise<void> {
    this.stopped = false
    const input = [{ type: 'text', text: message }]
    if (this.turnId && this.state !== 'idle') {
      // A turn is running: the words steer it.
      try {
        await this.server.peer.request('turn/steer', { threadId: this.id, expectedTurnId: this.turnId, input })
        return
      } catch (error) {
        if (!(error instanceof RpcError)) throw error
        // The turn had just ended: the words start the next.
      }
    }
    // Working from now on, and before the answer: a quick turn can end before the answer to this call is read, and
    // what the app server said about it since is the later word.
    this.setBase('working')
    const revision = this.turnRevision
    try {
      const started = codexTurnReply(await this.server.peer.request('turn/start', { threadId: this.id, input }))
      const turnId = text(started.id)
      if (revision === this.turnRevision && turnId && !this.endedTurns.has(turnId)) {
        this.turnId = turnId
        this.turnRevision++
      }
    } catch (error) {
      if (revision === this.turnRevision && !this.stopped) this.setBase('idle')
      throw error
    }
  }

  async stop(): Promise<void> {
    this.stopped = true
    this.stoppedTurn = this.turnId
    this.screenRequests.clear()
    this.cancelRequests()
    if (this.turnId) await this.server.peer.request('turn/interrupt', { threadId: this.id, turnId: this.turnId }).catch(() => undefined)
    this.setBase('stopped')
  }

  async endCommands(): Promise<number> {
    const pid = await this.server.commandRoot()
    if (!pid) return 0
    let ended = 0
    for (const command of [...this.running.values()]) ended += await endCommandsMatching(pid, unwrapShell(command))
    return ended
  }

  /**
   * Lets go of the task. On the shared server the thread goes on, and what waits stays open for the screen or the next client to
   * answer; on a server of Togle's own the thread is let go of and the server ends with Togle.
   */
  async close(): Promise<void> {
    this.releasing = true
    this.screenRequests.clear()
    this.cancelRequests()
    await this.hide()
    if (!this.server.shared) await this.server.peer.request('thread/unsubscribe', { threadId: this.id }, 5_000).catch(() => undefined)
    this.server.tasks.delete(this.thread)
    this.emit({ type: 'ended', reason: 'closed' })
  }

  /** The connection ended under the task. On the shared server that says nothing of the thread, which goes on. */
  gone(): void {
    this.releasing = true
    this.screenRequests.clear()
    this.cancelRequests()
    void this.hide()
    if (this.server.shared) {
      this.setBase('idle')
      this.emit({ type: 'ended', reason: 'closed' })
      return
    }
    this.setBase('failed')
    this.emit({ type: 'ended', reason: 'crashed' })
  }

  // ---- What the server says ----

  status(status: unknown): void {
    const next = stateOf(status)
    if (next === 'idle' && this.stopped) return
    // `notLoaded` while a turn is known to run says the server let go of its copy of the thread, not that the work stopped.
    if (codexFormat.read.threadStatus(status).type === 'notLoaded' && this.turnId) return
    if (this.screenRequests.size && (next === 'working' || next === 'waiting')) {
      this.waitingFor = this.screenRequests.values().next().value
      this.setBase('waiting')
      return
    }
    this.waitingFor = waitingOf(status)
    this.setBase(next)
  }

  named(name: string): void {
    this.setTitle(name.trim())
  }

  turnStarted(turn: Record<string, unknown>): void {
    const id = text(turn.id)
    if (!id || this.endedTurns.has(id)) return
    this.turnRevision++
    this.turnId = id
    // A turn that is another one than the one Stop interrupted is new (the person typed on the screen again): the task works
    // again, and ends as any other. The turn Stop interrupted can still be told as started after Stop was pressed.
    if (this.stopped && id !== this.stoppedTurn) this.stopped = false
    if (!this.stopped) this.setBase(this.screenRequests.size ? 'waiting' : 'working')
  }

  turnCompleted(turn: Record<string, unknown>): void {
    const id = text(turn.id)
    if (!id || this.endedTurns.has(id)) return
    remember(this.endedTurns, id)
    if (this.turnId && this.turnId !== id) return
    this.turnRevision++
    const status = text(turn.status)
    const failure = codexFormat.read.turnError(turn.error)
    const reason = text(failure.message)
    const error = Object.keys(failure).length ? upgradeProblem('codex',reason) || reason || 'The turn failed.' : null
    this.turnId = null
    this.waitingFor = undefined
    this.screenRequests.clear()
    for (const request of this.pending) if (request.appSignIn) this.resolvedElsewhere(request.id)
    this.emit({ type: 'turn-ended', outcome: status === 'interrupted' ? 'interrupted' : status === 'failed' ? 'failed' : 'completed', error })
    if (error) this.emit({ type: 'error', message: error })
    this.setBase(this.stopped ? 'stopped' : 'idle')
  }

  itemStarted(item: Record<string, unknown>): void {
    const id = text(item.id)
    if (item.type === 'commandExecution') {
      this.running.set(id, text(item.command))
      this.emit({ type: 'command', command: unwrapShell(text(item.command)), status: 'started', exitCode: null })
    } else if (item.type === 'fileChange') {
      this.edits.set(id, list(item.changes).map(change => text(codexFormat.read.change(change).path)).filter(Boolean))
    }
  }

  itemCompleted(item: Record<string, unknown>, turnId?: string): void {
    const id = text(item.id)
    if (item.type === 'commandExecution') {
      const command = text(item.command) || this.running.get(id) || ''
      this.running.delete(id)
      const status = text(item.status)
      this.emit({
        type: 'command',
        command: unwrapShell(command),
        status: status === 'declined' ? 'declined' : status === 'failed' ? 'failed' : 'finished',
        exitCode: typeof item.exitCode === 'number' ? item.exitCode : null
      })
    } else if (item.type === 'agentMessage') {
      const message = codexReply(item)
      if (!message) return
      if (turnId && id) {
        const key = JSON.stringify([turnId, id])
        if (this.replies.has(key)) return
        remember(this.replies, key)
      }
      this.emit({ type: item.phase === 'progress' && !list(item.questions).length ? 'progress' : 'message', text: message })
    } else if (item.type === 'fileChange') {
      this.edits.delete(id)
      const paths = list(item.changes).map(change => text(codexFormat.read.change(change).path)).filter(Boolean)
      if (paths.length && text(item.status) === 'completed') this.emit({ type: 'files', paths })
    }
  }

  /**
   * A thread taken up in the middle of a turn (Togle was closed when it began): the turn and the commands it runs are read from
   * the thread, so that Stop can end the turn and the second press can end the commands.
   */
  async learn(): Promise<void> {
    if (this.turnId) return
    const revision = this.turnRevision
    const { thread } = codexThreadReply(await this.server.peer.request('thread/read', { threadId: this.id, includeTurns: true }).catch(() => ({})))
    if (revision !== this.turnRevision) return
    const open = list(thread.turns).map(codexFormat.read.turn).reverse().find(turn => turn.status === 'inProgress')
    const id = text(open?.id)
    if (!open || !id || this.endedTurns.has(id)) return
    this.turnId = id
    this.turnRevision++
    for (const item of list(open.items).map(codexFormat.read.item)) if (item.status === 'inProgress') this.itemStarted(item)
  }

  /** Answered on the screen, or by another client: the card goes, and nothing is sent for it. */
  resolvedElsewhere(requestId: Id): void {
    const id = String(requestId)
    this.elsewhere.add(id)
    if (this.screenRequests.delete(id)) {
      this.waitingFor = this.screenRequests.values().next().value
      if (!this.waitingFor && !this.stopped && this.state === 'waiting') this.setBase(this.turnId ? 'working' : 'idle')
    }
    this.dropRequest(id, 'cancelled')
    // A request that was not Togle's to answer (never asked here) leaves nothing behind.
    setTimeout(() => this.elsewhere.delete(id), 5_000).unref?.()
  }

  /** No answer for a request that was cancelled for a reason other than Stop: the server has its answer, or keeps the question open. */
  private unanswered(id: string, answer: Answer): boolean {
    return answer.kind === 'cancelled' && (this.releasing || this.elsewhere.delete(id))
  }

  /** Something the agent asks, which waits for the person. */
  async asked(method: string, params: Record<string, unknown>, rpcId: Id): Promise<unknown> {
    const id = String(rpcId)
    if (this.elsewhere.has(id) || this.endedTurns.has(text(params.turnId))) return NO_ANSWER
    if (method === 'item/commandExecution/requestApproval') {
      const raw = text(params.command)
      const amendment = list(params.proposedExecpolicyAmendment).map(text).filter(Boolean)
      const answer = await this.ask({
        id,
        kind: 'command',
        command: unwrapShell(raw),
        raw,
        folder: text(params.cwd) || this.folder,
        reason: text(params.reason) || undefined,
        offersAlways: amendment.length > 0,
        ...(amendment.length ? { always: `Always allow commands that start with ${amendment.join(' ')}` } : {})
      }, { autoApprove: true, reviewRemotely: true })
      if (this.unanswered(id, answer)) return NO_ANSWER
      return { decision: commandDecisionOf(answer, amendment) }
    }
    if (method === 'item/fileChange/requestApproval') {
      const files = this.edits.get(text(params.itemId)) ?? (text(params.grantRoot) ? [text(params.grantRoot)] : [])
      const answer = await this.ask({ id, kind: 'edit', folder: this.folder, reason: text(params.reason) || undefined, files, offersAlways: false }, { autoApprove: true, reviewRemotely: true })
      if (this.unanswered(id, answer)) return NO_ANSWER
      return { decision: decisionOf(answer) }
    }
    if (method === 'item/tool/requestUserInput') {
      const questions: AgentQuestion[] = list(params.questions).map((raw) => {
        const q = rec(raw)
        return {
          id: text(q.id),
          text: text(q.question) || text(q.header),
          options: list(q.options).map((option) => text(rec(option).label)).filter(Boolean),
          free: q.isOther === true || !list(q.options).length,
          secret: q.isSecret === true
        }
      })
      // isBlocking describes whether Codex can work while it waits. The outstanding RPC can take an answer in either case.
      const answer = await this.ask({ id, kind: 'question', questions, offersAlways: false, codexInputId: randomUUID() })
      if (this.unanswered(id, answer)) return NO_ANSWER
      if (answer.kind !== 'text') throw new RpcError(NOT_ANSWERED, -32000)
      return { answers: Object.fromEntries(questions.map((q, at) => [q.id, { answers: at === 0 ? [answer.text] : [] }])) }
    }
    if (method === 'mcpServer/elicitation/request' && params.mode === 'form') {
      const review = connectorReview(params)
      if (review) {
        const answer = await this.ask({
          id, kind: 'command', ...review, folder: this.folder, offersAlways: false
        }, { reviewRemotely: true })
        if (this.unanswered(id, answer)) return NO_ANSWER
        const action = decisionOf(answer)
        return { action, content: action === 'accept' ? {} : null, _meta: null }
      }
    }
    if (method === 'mcpServer/elicitation/request' && params.mode === 'url' && params.serverName === 'codex_apps') {
      const page = connectorSignIn(params.url)
      const auth = rec(rec(rec(params._meta)._codex_apps).connector_auth_failure)
      if (page && (text(params.elicitationId).startsWith('codex_apps_auth_') || auth.is_auth_failure === true)) {
        const input = randomUUID()
        const answer = await this.ask({
          id, kind: 'question', appSignIn: page.url, offersAlways: false, codexInputId: input,
          questions: [{ id: input, text: page.question, options: [...signInChoices], free: false, secret: false }]
        })
        if (this.unanswered(id, answer)) return NO_ANSWER
        const action = answer.kind !== 'text' ? 'cancel' : answer.text === signInChoices[0] ? 'accept' : 'decline'
        return { action, content: null, _meta: null }
      }
    }
    // Never turn arbitrary tool text into a link, send keys or fill a form.
    // Route the person to the real screen even if the server has no status flag.
    if (method === 'mcpServer/elicitation/request' || method === 'item/permissions/requestApproval') {
      // Isolated profiles have a project shell, but no attached Codex UI.
      // Declining is the only safe response here. Never put an unverified
      // URL, form contents or a permission grant into the question.
      if (!this.server.shared) {
        const permissions = method === 'item/permissions/requestApproval'
        const input = randomUUID()
        const kind = permissions ? 'permission request' : params.mode === 'url' ? 'browser request' : 'form'
        const question = `This Codex profile can’t display the ${kind}. Decline to continue without granting access.`
        const answer = await this.ask({
          id, kind: 'question', offersAlways: false, codexInputId: input,
          questions: [{ id: input, text: question, options: [declineRequest], free: false, secret: false }]
        })
        if (this.unanswered(id, answer)) return NO_ANSWER
        return permissions ? { permissions: {}, scope: 'turn' } :
          { action: answer.kind === 'text' ? 'decline' : 'cancel', content: null, _meta: null }
      }
      if (!this.stopped) {
        this.screenRequests.set(id, method === 'item/permissions/requestApproval' ? 'approval' : 'your input')
        this.waitingFor = this.screenRequests.values().next().value
        this.setBase('waiting')
      }
    } else {
      this.emit({ type: 'error', message: 'Codex needs your input. Open Terminal to continue.' })
    }
    return NO_ANSWER
  }
}

/** What a server asks of the backend that runs it. */
interface ServerContext {
  command: string[]
  env: NodeJS.ProcessEnv
  accountChanged?: () => void
  /** Where what a screen prints goes, for the window. */
  told: (chunk: TerminalChunk) => void
  /** The process the shared server runs as, when one does. */
  serverPid: () => Promise<number | null>
  /** Something changed: the window is told soon. */
  look: () => void
}

/** How long a request of a thread whose task is not made yet waits for it, in milliseconds. */
const EARLY_MS = 10_000

/** A screen that cannot open does not undo the task: it goes on, and the task says why its screen is closed. */
const openFailed =
  (task: CodexTask) =>
  (error: unknown): void => {
    task.closed ??= error instanceof Error ? error.message : String(error)
  }

class CodexServer {
  readonly tasks = new Map<string, CodexTask>()
  readonly peer: RpcPeer
  readonly login: CodexAccountLogin
  /** What the server asked of a thread that has no task yet. */
  private readonly early = new Map<string, { method: string; params: Record<string, unknown>; id: Id; settle: (answer: Promise<unknown>) => void }[]>()

  /** `shared`: Codex's shared server, joined through its proxy; else a server of our own on standard input and output. */
  constructor(
    readonly context: ServerContext,
    readonly shared: boolean,
    private readonly onClosed: () => void
  ) {
    const handlers: PeerHandlers = {
      request: (method, params, id) => this.route(method, rec(params), id),
      notification: (method, params) => this.notified(method, rec(params)),
      closed: () => this.closed()
    }
    this.peer = shared
      ? new WsRpcPeer([context.command[0], ...context.command.slice(1), 'app-server', 'proxy'], context.env, handlers)
      : new JsonRpcPeer(spawn(context.command[0], [...context.command.slice(1), 'app-server'], { stdio: ['pipe', 'pipe', 'pipe'], windowsHide: true, env: context.env }), handlers, false)
    this.login = new CodexAccountLogin(this.peer)
  }

  /** The process that runs the commands of the threads: Codex's server, or ours. */
  async commandRoot(): Promise<number | undefined> {
    return this.shared ? ((await this.context.serverPid()) ?? undefined) : this.peer.pid
  }

  async initialize(version: string): Promise<void> {
    try {
      if (this.peer instanceof WsRpcPeer) await this.peer.opened
      await this.peer.request('initialize', { clientInfo: { name: 'togle', title: 'Togle', version } }, 30_000)
    } catch (error) {
      const why = error instanceof RpcError && this.shared ? error.message : this.peer.errors.join('').trim().split('\n').pop()
      this.peer.close()
      throw new Error(`Codex did not start${why ? `: ${why}` : '.'}`, { cause: error })
    }
    this.peer.notify('initialized')
  }

  async resumeThread(threadId: string, asks?: boolean, fallback?: string) {
    // A saved thread can be idle in this daemon while a different daemon
    // still owns the writer. Only resume can tell. Never fork or steal it.
    try {
      return codexThreadReply(await this.peer.request('thread/resume', {
        threadId, excludeTurns: true, ...policy(asks)
      }))
    } catch (error) {
      if (error instanceof RpcError && /\balready has an active writer\b/i.test(error.message))
        throw new Error(CODEX_THREAD_IN_USE)
      if (error instanceof RpcError && /\bserver is draining\b/i.test(error.message)) throw new CodexDraining()
      if (fallback) throw new Error(fallback)
      throw error
    }
  }

  async threads(timeout?: number): Promise<Record<string, unknown>[]> {
    const { items } = codexPage(await this.peer.request('thread/list',
      { limit: 100, sortKey: 'updated_at', sourceKinds: codexFormat.listing.sources }, timeout))
    return items.map(codexFormat.read.thread)
  }

  async turns(threadId: string, limit: number, itemsView: 'full' | 'summary', cursor?: string) {
    return codexPage(await this.peer.request('thread/turns/list', { threadId, limit, itemsView, sortDirection: 'desc', cursor }, 15_000))
  }

  adopt({ thread, serviceTier }: ReturnType<typeof codexThreadReply>): CodexTask {
    const id = text(thread.id)
    const known = this.tasks.get(id)
    const task = known ?? new CodexTask(this, thread)
    task.serviceTier(serviceTier)
    if (known) return task
    this.tasks.set(id, task)
    for (const early of this.early.get(id) ?? []) early.settle(task.asked(early.method, early.params, early.id))
    this.early.delete(id)
    return task
  }

  private route(method: string, params: Record<string, unknown>, id: Id): Promise<unknown> {
    const thread = text(params.threadId)
    const task = this.tasks.get(thread)
    if (task) return task.asked(method, params, id)
    // A thread is joined a moment before its task is made, and the server sends what waits on it as it is joined: the request
    // waits for the task. When none comes it is left open, for the screen or the next client, and never refused.
    return new Promise((resolve, reject) => {
      const entry = { method, params, id, settle: (answer: Promise<unknown>) => void answer.then(resolve, reject) }
      this.early.set(thread, [...(this.early.get(thread) ?? []), entry])
      setTimeout(() => {
        const left = this.early.get(thread)
        if (!left?.includes(entry)) return
        if (left.length === 1) this.early.delete(thread)
        else this.early.set(thread, left.filter((other) => other !== entry))
        resolve(NO_ANSWER)
      }, EARLY_MS).unref?.()
    })
  }

  private notified(method: string, params: Record<string, unknown>): void {
    if (method === 'account/login/completed') {
      this.login.completed(params)
      // Another client (including the task's own Terminal) can finish a
      // login without changing the auth mode. Refresh even without an update.
      if (params.success === true) this.context.accountChanged?.()
      return
    }
    if (method === 'account/updated') return this.context.accountChanged?.()
    const event = codexNotification(method, params)
    if (!event) return
    const task = this.tasks.get(event.threadId)
    if (!task) {
      // Terminal may have answered while thread/resume is still in flight.
      // Never replay a settled request into Chat or a new YOLO session.
      const waiting = this.early.get(event.threadId)
      if (!waiting || (event.kind !== 'requestResolved' && event.kind !== 'turnCompleted')) return
      const left = waiting.filter(entry => {
        const resolved = event.kind === 'requestResolved'
          ? entry.id === event.requestId
          : !!event.turn.id && entry.params.turnId === event.turn.id
        if (resolved) entry.settle(Promise.resolve(NO_ANSWER))
        return !resolved
      })
      if (left.length) this.early.set(event.threadId, left)
      else this.early.delete(event.threadId)
      return
    }
    switch (event.kind) {
      case 'threadStatus': task.status(event.status); break
      case 'threadName': task.named(event.name); break
      case 'threadSettings': task.serviceTier(event.serviceTier); break
      case 'turnStarted': task.turnStarted(event.turn); break
      case 'turnCompleted': task.turnCompleted(event.turn); break
      case 'itemStarted': task.itemStarted(event.item); break
      case 'itemCompleted': task.itemCompleted(event.item, event.turnId); break
      case 'requestResolved': task.resolvedElsewhere(event.requestId); break
    }
    this.context.look()
  }

  private closed(): void {
    this.login.closed()
    for (const task of [...this.tasks.values()]) task.gone()
    this.tasks.clear()
    this.onClosed()
  }
}

/** A thread Togle runs on the shared server, and what is needed to hear it again if Togle is closed while it works. */
interface Known {
  id: string
  folder: string
  title: string
  /** When Togle last ran or opened the thread, in milliseconds. */
  at: number
}

const KNOWN = 'threads.json'
/** How long a thread the server calls `notLoaded` is still looked at again, in milliseconds. */
const NOT_LOADED_MS = 30 * 60_000
/** The most threads that are remembered. */
const KEEP_MOST = 60

export class CodexBackend implements Backend {
  get shellContext() { return { env: this.options.env, wrapCommand: this.options.wrapCommand } }

  readonly runner = 'codex' as const
  private readonly terminals = new Map<string, DirectCodex>()
  private readonly directHooks = new HookServer()
  get screens(): boolean { return !!this.options.directTerminal || !this.options.isolated }
  /** The connection to Codex's shared server, while there is one (or while one is being made: the server may be starting). */
  private shared: Promise<CodexServer> | null = null
  /** The same connection, once it is made. */
  private joined: CodexServer | null = null
  private catching: Promise<boolean> | null = null
  /** A server of our own, only to list the threads while the shared one is not running. */
  private own: Promise<CodexServer> | null = null
  private lookedAt = 0
  private readonly known = new Map<string, Known>()
  /** What the steps of the threads read last hold to be opened, by thread. */
  private readonly details = new Map<string, Map<string, string>>()
  private readonly pictureMessages = new Map<string, Promise<Record<string, unknown> | undefined>>()
  private loaded?: Promise<void>
  private adopted?: (task: TaskHandle) => void
  private timer: NodeJS.Timeout | null = null
  private soon: NodeJS.Timeout | null = null
  private retries = 0
  private retryAdoption = false
  private closing = false
  private resolved?: Promise<ServerContext>

  private readonly costs: SessionCosts
  constructor(private readonly options: CodexOptions) {
    this.costs = new SessionCosts(options.keep && path.join(options.keep, 'api-usage.json'))
  }

  async codexLogin(signal: AbortSignal, method: 'browser' | 'device') {
    // Start and authenticate the very same app-server that accepts turns.
    const server = await this.join(true)
    return server.login.start(signal, method)
  }

  async account() {
    const server = await this.listing()
    const response = rec(await server.peer.request('account/read', { refreshToken: false }, 5000))
    if (response.account === null && response.requiresOpenaiAuth === false) return { state: 'unknown' as const }
    return accountOf('codex', response.account)
  }

  /** Identify the destination only in the local consent dialog. Join the
   * server that accepts turns before asking, even for a saved thread. */
  async codexAccountLabel(expected: string) {
    const { account } = rec(await this.join(true).then(server =>
      server.peer.request('account/read', { refreshToken: false }, 5000)
    ).catch(() => { throw new Error('Codex couldn’t confirm your ChatGPT account. Check your sign-in and try again.') }))
    if (accountOf('codex', account).tag !== expected) throw new Error('The ChatGPT account changed. Check the sign-in again.')
    const email = text(rec(account).email)
    return email.length <= 254 && /^[^\s@]+@[^\s@]+$/.test(email) && !/[\x00-\x1f\x7f\u202a-\u202e\u2066-\u2069]/.test(email)
      ? email : undefined
  }

  private async billing(server: CodexServer): Promise<string> {
    const account = rec(await server.peer.request('account/read', { refreshToken: false }, 5000)).account
    return text(rec(account).type)
  }

  private readonly tokens = new TranscriptUsage('codex', () => codexUsageFiles(this.options.env?.CODEX_HOME || process.env.CODEX_HOME || path.join(homedir(), '.codex')))

  async limits() {
    const server = await this.listing()
    if (await this.billing(server) !== 'chatgpt') return []
    return codexPlan(await server.peer.request('account/rateLimits/read', {}, 10_000))
  }

  async usage(id?: string): Promise<RunnerUsage> {
    if (await this.costs.has(id)) {
      const server = await this.listing().catch(() => undefined)
      const mode = server && await this.billing(server).catch(() => '')
      if (mode === 'chatgpt') await this.costs.closeTracked()
      if (server && mode && apiBilling(mode)) {
        await this.costs.refresh(await this.list(), async session => codexThreadCost(await server.peer.request('account/usage/read', { threadId: session }, 6000), session), id)
        const cost = await this.costs.total('api-tasks', id)
        if (cost.amounts.length) return cost
      }
    }
    const local = await this.tokens.read(id)
    if (local.kind === 'tokens' || id === undefined) return this.costs.withTrackedApi(local, id)
    const server = await this.listing()
    return this.costs.withTrackedApi(codexThreadTokens(await server.peer.request('account/usage/read', { threadId: id }, 6000), id), id)
  }

  async detect(): Promise<Detected> {
    const command = this.options.command?.[0] ?? (await findCodex(this.options.wrapCommand))
    if (!command) return { installed: false }
    const words = [command, ...(this.options.command?.slice(1) ?? []), '--version']
    const [program, ...args] = this.options.wrapCommand?.(words) ?? words
    const [version, daemon] = await Promise.all([
      run(program, args).then(s => s.trim(), () => ''),
      this.options.isolated || this.options.command ? undefined :
        daemonState(this.options.wrapCommand?.([command]) ?? [command],this.options.env)
    ])
    return { installed: true, command, ...(version ? { version } : {}),
      ...(daemon?.running ? { runningVersion:daemon.version || 'unknown', managedVersion:daemon.managed } : {}) }
  }

  resetProgram() {
    this.resolved = undefined
    this.dropOwn()
  }

  /** Check every loaded thread, including work started outside Togle. A
   * partial list or an unavailable status is never evidence of idleness. */
  async upgrade(plan: AgentUpgrade, program: string, check: () => void) {
    const words = [program, ...(this.options.command?.slice(1) ?? [])]
    const command = this.options.wrapCommand?.(words) ?? words
    const env = this.options.env
    const reported = await run(command[0],[...command.slice(1),'--version'])
    if (cliVersion(reported) !== plan.to) throw new Error(upgradeChanged)
    check()
    if (this.options.isolated) return
    const before = await daemonState(command,env)
    if (!before.running && plan.kind === 'install' && !this.joined) return
    if (!before.running || before.version !== plan.from) throw new Error(upgradeChanged)
    const server = await this.join(false)
    const context = await this.context()
    if (this.options.wrapCommand && !await context.serverPid()) throw new Error(upgradeBusy)
    try {
      const page = rec(await server.peer.request('thread/loaded/list',{limit:100},10_000))
      if (!Array.isArray(page.data) || page.nextCursor != null || page.data.length > 100) throw new Error()
      await Promise.all(page.data.map(async id => {
        if (typeof id !== 'string' || !id) throw new Error()
        const result = rec(await server.peer.request('thread/read',{threadId:id,includeTurns:false},10_000))
        const thread = rec(result.thread)
        if (thread.id !== id || !['idle','notLoaded','systemError'].includes(text(rec(thread.status).type))) throw new Error()
      }))
    } catch { throw new Error(upgradeBusy) }
    if (this.joined !== server || !server.peer.running) throw new Error(upgradeChanged)
    check()
    // A plain restart reuses the selected daemon package. Only change that
    // selection when the person explicitly approved this precise package.
    const latest = await daemonState(command,env)
    if (!latest.running || latest.version !== before.version || latest.managed !== before.managed ||
        !!plan.pin !== !!(latest.managed && newerVersion(plan.to,latest.managed))) throw new Error(upgradeChanged)
    check()
    await restartDaemon(command,env,plan.to,plan.pin)
    if (this.options.wrapCommand && !await context.serverPid()) throw new Error(upgradeChanged)
  }

  private context(): Promise<ServerContext> {
    this.resolved ??= (async (): Promise<ServerContext> => {
      const command = this.options.command ?? [await findCodex(this.options.wrapCommand)].filter((found): found is string => !!found)
      if (!command.length) throw new Error('Codex is not installed on this computer.')
      return {
        command: this.options.wrapCommand?.(command) ?? command,
        env: this.options.env ?? process.env,
        accountChanged: this.options.accountChanged,
        told: this.options.told,
        serverPid: this.options.serverPid ?? daemonPid,
        look: () => this.look()
      }
    })()
    this.resolved.catch(() => {
      this.resolved = undefined
    })
    return this.resolved
  }

  // ---- The servers ----

  /** The connection to Codex's shared server. `start`: the server is started when it is not running; otherwise this fails. */
  private async join(start: boolean): Promise<CodexServer> {
    if (this.options.isolated) return this.listing()
    const pending = this.shared
    if (pending) {
      try {
        return await pending
      } catch {
        // Several callers wait on one attempt: the first to see it fail clears it, and the others join the new one if it has begun.
        if (this.shared === pending) this.shared = null
        else if (this.shared) return this.join(start)
      }
    }
    const attempt = (async (): Promise<CodexServer> => {
      const context = await this.context()
      const state = start ? await startDaemon(context.command, context.env) : await daemonState(context.command, context.env)
      if (!state.running) throw new Error('Codex’s shared server is not running.')
      if (this.options.wrapCommand && !await context.serverPid()) throw new Error('Codex’s shared server is outside Togle’s Linux agent sandbox.')
      const server = new CodexServer(context, true, () => {
        if (this.shared === attempt) this.shared = null
        if (this.joined === server) this.joined = null
        // Whatever Togle ran there goes on; Togle looks again for it soon.
        this.look()
        this.ticking()
      })
      await server.initialize(this.options.version ?? '0.0.0')
      this.joined = server
      // A server of our own is only for when there is no shared one.
      this.dropOwn()
      return server
    })()
    this.shared = attempt
    attempt.then(
      // Whatever Togle ran before and still works is taken up again on each new connection, however it was made.
      () => void this.catchUp(),
      () => {
        if (this.shared === attempt) this.shared = null
      }
    )
    return attempt
  }

  /** Lets go of the server of our own, which is only for when there is no shared one. */
  private dropOwn(): void {
    const own = this.own
    this.own = null
    void own?.then((found) => found.peer.close(), () => undefined)
  }

  /**
   * The server to list the threads from: the shared one when it runs (asked every so often), else one of our own. The list does
   * not wait while the shared server is being started for a task: it is read from our own meanwhile.
   */
  private async listing(): Promise<CodexServer> {
    if (this.joined) return this.joined
    if (!this.options.isolated && !this.shared && Date.now() - this.lookedAt > 8_000) {
      this.lookedAt = Date.now()
      try {
        return await this.join(false)
      } catch {
        // Not running: the threads are read from a server of our own.
      }
    }
    this.own ??= (async (): Promise<CodexServer> => {
      const context = await this.context()
      const server = new CodexServer(context, false, () => {
        this.own = null
      })
      await server.initialize(this.options.version ?? '0.0.0')
      return server
    })().catch((error: unknown) => {
      this.own = null
      throw error
    })
    return this.own
  }

  // ---- What Codex lists ----

  async list(): Promise<TaskInfo[]> {
    const server = await this.listing()
    // A server that does not answer soon is left to the next look: one slow agent must not hold up the whole list.
    const rows = (await server.threads(15_000))
      .map((thread) => infoOf(thread, this.terminals.get(text(thread.id)) ?? server.tasks.get(text(thread.id)), server.shared))
    // A thread the server lists only once its first message is saved: one Togle runs is shown from the start.
    for (const task of [...server.tasks.values(), ...this.terminals.values()]) {
      if (!task.id || rows.some((row) => row.id === task.id)) continue
      rows.unshift({ id: task.id, runner: 'codex', title: task.title || 'Codex task', folder: task.folder, state: task.state, updatedAt: Date.now(), ...(server.shared ? { job: task.id } : {}) })
    }
    return rows
  }

  /**
   * What Codex kept of a thread's conversation: its newest turns with every step, and with `all` the older ones too, with what
   * was asked and answered (the whole thread in one call can be tens of megabytes). Null when the server has no such thread yet.
   */
  async history(id: string, all: boolean): Promise<TaskHistory | null> {
    const server = await this.listing()
    let recent: ReturnType<typeof codexPage>
    try {
      recent = await server.turns(id, RECENT_TURNS, 'full')
    } catch {
      return null
    }
    // What the steps of these turns hold to be opened, kept until the thread is read again (and for a few threads only).
    const details = new Map<string, string>()
    const liveQuestions = new Set(this.terminals.get(id)?.pending.flatMap(request =>
      request.codexFollowup ? request.questions?.map(question => question.id) ?? [] : []))
    let entries = codexEntries([...recent.items].reverse(), details, liveQuestions)
    this.details.delete(id)
    this.details.set(id, details)
    while (this.details.size > DETAILS_KEPT) this.details.delete(this.details.keys().next().value as string)
    let next = recent.next
    if (all) {
      const older: unknown[][] = []
      for (let pages = 0; next && pages < OLDER_PAGES; pages++) {
        const page = await server.turns(id, 100, 'summary', next).catch(() => codexPage(undefined))
        older.unshift([...page.items].reverse())
        next = page.next
        if (!page.items.length) break
      }
      entries = [...codexEntries(older.flat()), ...entries]
    }
    const questions = this.options.directTerminal ? [] : pendingCodexQuestions(recent.items)
    return { entries, more: !!next, ...(questions.length ? { questions } : {}) }
  }

  async picture(id: string, key: string): Promise<{ type: string; data: string } | null> {
    const position = codexPicturePosition(key)
    if (!position) return null
    const { turnId, itemId, index } = position
    const message = JSON.stringify([id, turnId, itemId])
    let pending = this.pictureMessages.get(message)
    if (!pending) {
      pending = this.pictureMessage(id, turnId, itemId).finally(() => this.pictureMessages.delete(message))
      this.pictureMessages.set(message, pending)
    }
    const item = await pending
    return readCodexPicture(list(item?.content)[index])
  }

  /** Read the recorded message once for all its thumbnails, releasing any embedded pixels after the read. */
  private async pictureMessage(id: string, turnId: string, itemId: string): Promise<Record<string, unknown> | undefined> {
    const server = await this.listing()
    const matches = (item: Record<string, unknown>): boolean => item.type === 'userMessage' && item.id === itemId
    let cursor: string | undefined
    try {
      const seen = new Set<string>()
      do {
        const page = codexPage(await server.peer.request('thread/items/list', { threadId: id, turnId, limit: 12, sortDirection: 'asc', cursor }, 15_000))
        const match = page.items.map(codexItemReply).find(row => row.turnId === turnId && matches(row.item))
        if (match) return match.item
        cursor = page.next ?? undefined
        if (!cursor || seen.has(cursor)) break
        seen.add(cursor)
      } while (cursor)
      return undefined
    } catch (error) {
      if (!(error instanceof RpcError && (error.code === -32601 || /unknown method|method not found|unsupported method/i.test(error.message)))) return undefined
    }
    // Older servers expose the same messages in the turn summaries used by Chat.
    cursor = undefined
    for (let pageIndex = 0; pageIndex <= OLDER_PAGES; pageIndex++) {
      const page = await server.turns(id, 100, 'summary', cursor)
      const turn = page.items.map(codexFormat.read.turn).find(row => row.id === turnId)
      if (turn) return list(turn.items).map(codexFormat.read.item).find(matches)
      if (!page.next || page.next === cursor) break
      cursor = page.next
    }
    return undefined
  }

  /** What a step of that conversation holds (what a command printed, a thought's words), as the thread's last reading gave it. */
  async step(id: string, more: string): Promise<StepDetail | null> {
    const raw = this.details.get(id)?.get(more)
    return isFileKey(more) ? diffOf(raw) : detailOf(raw)
  }

  /**
   * The model and the reasoning effort a thread runs on: the thread's own `model` and `reasoningEffort` (Codex 0.166 gives both on every
   * thread), read without its turns, which is cheap. Null when the server has no such thread or tells neither.
   */
  async modelOf(id: string): Promise<ModelInfo | null> {
    const server = await this.listing()
    const { thread } = codexThreadReply(await server.peer.request('thread/read', { threadId: id, includeTurns: false }, 15_000).catch(() => ({})))
    const model = text(thread.model)
    const effort = text(thread.reasoningEffort)
    const fast = server.tasks.get(id)?.fast
    return model || effort || fast !== undefined ? { ...(model ? { model } : {}), ...(effort ? { effort } : {}), ...(fast !== undefined ? { fast } : {}) } : null
  }

  // ---- Starting and opening ----

  /** Bind a saved session to its observed account and the requested mode.
   * The server checks the device's Chat and Terminal grants before offering it. */
  handoffOffer(info: TaskInfo, chatOnly: boolean, loginTag?: string): SessionHandoff | undefined {
    if (!this.screens || !loginTag || !THREAD_ID.test(info.id) || !path.isAbsolute(info.folder) ||
        info.pid || info.waitingFor || info.shells?.length || info.monitors?.length ||
        !['idle', 'failed', 'stopped'].includes(info.state) || this.joined?.tasks.has(info.id)) return
    const token = createHash('sha256').update(JSON.stringify([
      chatOnly ? 'togle.codex.continue.chat.v1' : 'togle.codex.continue.v1',
      info.runner, info.id, info.folder, info.updatedAt, info.state, loginTag
    ])).digest('base64url')
    return chatOnly ? { kind: 'saved', token } : { kind: 'saved', needsTerminal: true, token }
  }

  async takeOverSession(info: TaskInfo, token: string, allowed: () => boolean, chatOnly = false, loginTag?: string): Promise<TaskHandle> {
    if (!loginTag || this.handoffOffer(info, chatOnly, loginTag)?.token !== token || !allowed())
      throw new Error('This Codex session changed. Check its status and try again.')
    return this.resumeInactive(info, loginTag, allowed)
  }

  private async resumeInactive(info: Pick<TaskInfo, 'id' | 'folder' | 'updatedAt'>, loginTag: string, allowed: () => boolean) {
    const changed = () => new Error('This Codex session changed. Check its status and try again.')
    if (!loginTag || !THREAD_ID.test(info.id) || !path.isAbsolute(info.folder) || !allowed()) throw changed()
    const server = await this.join(true)
    const matches = (thread: Record<string, unknown>) => {
      const state = codexFormat.read.threadStatus(thread.status).type
      return thread.id === info.id && folderOf(thread) === info.folder &&
        (state === 'notLoaded' || state === 'idle' || state === 'systemError') &&
        !server.tasks.has(info.id) && (this.options.isolated || this.joined === server) && server.peer.running && allowed()
    }
    // A cached list can predate an active turn or a change of workspace. A
    // login can also have switched from the listing process to the daemon.
    if ((await this.account()).tag !== loginTag || !allowed()) throw changed()
    // Codex may take the list time from the session file and the read time
    // from its last recorded event. Compare like for like, without a tolerance.
    const listed = (await server.threads(15_000)).find(row => row.id === info.id)
    if (!listed || !matches(listed) || typeof listed.updatedAt !== 'number' || listed.updatedAt * 1000 !== info.updatedAt) throw changed()
    const { thread } = codexThreadReply(await server.peer.request('thread/read', {
      threadId: info.id, includeTurns: false
    }, 15_000).catch(() => { throw new Error('Codex could not find this saved conversation. Start a new task to continue.') }))
    if (!matches(thread) || (await this.account()).tag !== loginTag || !allowed()) throw changed()
    // Resume only. No turn/start, interruption, terminal keystrokes or replay.
    if (this.options.directTerminal) return this.direct(server.context, thread, true, () => { if (!allowed()) throw changed() })
    const resumed = await server.resumeThread(info.id, true, 'Codex could not reopen this conversation. Try again.')
    if (!matches(resumed.thread)) throw changed()
    const task = server.adopt(resumed)
    await this.remember(task)
    return task
  }

  private async direct(context: ServerContext, thread: Record<string, unknown>, asks?: boolean, check?: () => void) {
    const id = text(thread.id)
    if (!THREAD_ID.test(id)) throw new Error('Codex could not find this conversation.')
    const pty = await loadPty()
    if (!pty) throw new Error('Togle cannot open a terminal on this computer.')
    const { command, env, told } = context
    const folder = folderOf(thread) || process.cwd()
    const flags = await directPermissionFlags(command, env, folder).catch(() => undefined)
    if (this.closing) throw new Error('Codex is closing.')
    let task: DirectCodex | undefined
    const callback = flags && await this.directHooks.transient({
      permission: async (event, gone) => task?.permission(event, gone) ?? null
    }).catch(() => undefined)
    try {
      await this.terminals.get(id)?.closingScreen
      check?.()
      if (this.closing) throw new Error('Codex is closing.')
      const existing = this.terminals.get(id)
      if (existing) return existing
      const args = [...command.slice(1), '--no-daemon', ...(asks ? ['-a', 'on-request', '-s', 'read-only'] : []),
        'resume', id, ...attachedView, '-c', 'tui.terminal_title=["status"]',
        ...(callback && flags ? flags : []),
        ...(this.options.pilotInputTool ? ['-c', 'features.default_mode_request_user_input=true'] : [])]
      const terminalEnv = screenEnv(env)
      if (callback) terminalEnv.TOGLE_CODEX_CALLBACK = callback.url
      const term = openTerminal(pty, command[0], args, folder, terminalEnv)
      task = new DirectCodex(id, titleOf(thread), folder, term, told, () => {
        callback?.detach()
        if (this.terminals.get(id) === task) this.terminals.delete(id)
      }, randomUUID(), !!callback, async count => {
        const page = await (await this.listing()).turns(id, 1, 'full')
        return pendingCodexQuestions(page.items, count)
      })
      this.terminals.set(id, task)
      return task
    } finally { if (!task) callback?.detach() }
  }

  private async startDirect(options: StartOptions): Promise<TaskHandle> {
    // Acknowledging thread/unsubscribe does not release a new thread's
    // writer synchronously. Create the empty thread in a short-lived client,
    // and wait for it to exit before opening the TUI. Leave readers alone.
    const context = await this.context()
    let closed!: () => void
    const exited = new Promise<void>(resolve => { closed = resolve })
    const creator = new CodexServer(context, false, closed)
    let thread: Record<string, unknown>
    const name = options.title || compactLine(options.prompt).slice(0, 80) || 'Codex task'
    try {
      await creator.initialize(this.options.version ?? '0.0.0')
      options.checkAccess?.()
      thread = codexThreadReply(await creator.peer.request('thread/start', {
        cwd: options.folder, ephemeral: false,
        ...(options.asks ? { approvalPolicy: 'on-request', sandbox: 'read-only' } : {})
      })).thread
      await creator.peer.request('thread/name/set', { threadId: text(thread.id), name })
    } finally {
      creator.peer.close()
      await exited
    }
    const task = await this.direct(context, thread, options.asks, options.checkAccess)
    task.title = name
    try {
      if (options.prompt) {
        await task.drawn()
        options.checkAccess?.()
        await task.send(options.prompt)
      }
      return task
    } catch (error) {
      await task.close()
      throw error
    }
  }

  async start(options: StartOptions): Promise<TaskHandle> {
    if (this.options.directTerminal) return this.startDirect(options)
    const server = await this.join(true)
    options.checkAccess?.()
    const started = codexThreadReply(await server.peer.request('thread/start', {
      cwd: options.folder,
      ephemeral: false,
      ...policy(options.asks),
      ...(this.options.pilotInputTool ? { config: { features: { default_mode_request_user_input: true } } } : {})
    }))
    const task = server.adopt(started)
    const trackBilling = this.billing(server).then(mode => apiBilling(mode) && task.id ? this.costs.track(task.id) : undefined).catch(() => undefined)
    if (!task.folder) task.folder = options.folder
    if (options.title) {
      await server.peer.request('thread/name/set', { threadId: task.id, name: options.title })
      task.title = options.title
    }
    await task.send(options.prompt)
    await this.remember(task)
    await trackBilling
    // A screen that cannot open does not undo the task: it goes on, and its screen says why it is closed.
    await task.show().catch(openFailed(task))
    return task
  }

  async resume(id: string, options: ResumeOptions = {}): Promise<TaskHandle> {
    if (options.codexSwitch) {
      const { login, updatedAt } = options.codexSwitch
      return this.resumeInactive({ id, folder: options.folder ?? '', updatedAt }, login, () => {
        options.checkAccess?.()
        return true
      })
    }
    const server = await this.join(true)
    // A thread Togle runs already is opened, not joined again.
    if (this.options.directTerminal) {
      const { thread } = codexThreadReply(await server.peer.request('thread/read', { threadId: id, includeTurns: false }))
      if (thread.id !== id) throw new Error('Codex returned a different conversation.')
      return this.direct(server.context, thread, options.asks, options.checkAccess)
    }
    const running = server.tasks.get(id)
    if (running) {
      await running.show().catch(openFailed(running))
      return running
    }
    const resumed = await server.resumeThread(id, options.asks)
    const task = server.adopt(resumed)
    // The folder as the list told it, when the server does not say.
    if (!task.folder && options.folder) task.folder = options.folder
    // One that is at work now (a screen of the person's own started it): the turn is read, so that Stop can end it.
    if (stateOf(resumed.thread.status) !== 'idle') await task.learn()
    await this.remember(task)
    await task.show().catch(openFailed(task))
    return task
  }

  // ---- Threads that go on without Togle ----

  /** Picks up the threads Togle ran before that are at work or waiting now, with what they ask. */
  async restore(adopt: (task: TaskHandle) => void): Promise<void> {
    // An isolated server terminates with this desktop. Its saved threads
    // remain available from list/resume, but no daemon needs a watcher.
    if (this.options.isolated) return
    this.adopted = adopt
    await this.ready()
    if (!this.known.size) return
    await this.catchUp()
    this.ticking()
  }

  /** Joins the shared server if it runs, and takes up the threads Togle ran that are at work or waiting. One look at a time. */
  private catchUp(): Promise<boolean> {
    this.catching ??= this.takeUp().finally(() => {
      this.catching = null
    })
    return this.catching
  }

  private async takeUp(): Promise<boolean> {
    if (!this.known.size || !this.adopted) return false
    let server: CodexServer
    try {
      server = await this.join(false)
    } catch {
      return false
    }
    try {
      const rows = await server.threads()
      this.retryAdoption = false
      for (const known of [...this.known.values()]) {
        const row = rows.find((thread) => text(thread.id) === known.id)
        if (!row) continue
        // Idle: nothing waits for Togle, and the list shows it. Only what works or waits is taken up. `notLoaded` says only that
        // the server let go of its copy of the thread, which a turn may still be running: a thread Togle started lately is looked
        // at again, not forgotten.
        const status = codexFormat.read.threadStatus(row.status).type
        if (status === 'notLoaded' && Date.now() - known.at < NOT_LOADED_MS) continue
        if (status !== 'active') {
          await this.dismiss(known)
          continue
        }
        if (server.tasks.has(known.id)) continue
        try {
          const resumed = await server.resumeThread(known.id)
          const task = server.adopt(resumed)
          if (!task.folder) task.folder = known.folder
          if (known.title) task.title = known.title
          await task.learn()
          this.adopted(task)
        } catch (error) {
          // The proxy can keep running while the daemon stops accepting new
          // connections. Recheck saved active threads without restarting it.
          if (error instanceof CodexDraining) this.retryAdoption = true
          // The thread could not be taken up now: the list still shows it, and opening it tries again.
        }
      }
    } catch {
      return false
    }
    return true
  }

  // ---- Looking again ----

  /** While a thread of Togle's may be at work with no connection to its server, the server is looked for again. */
  private ticking(): void {
    if (this.timer || this.closing || !this.known.size || !this.adopted) return
    const every = this.options.retryMs ?? (this.retries < 8 ? 8_000 : 30_000)
    this.timer = setTimeout(() => {
      this.timer = null
      void this.tick()
    }, every)
    this.timer.unref?.()
  }

  private async tick(): Promise<void> {
    if (this.closing) return
    this.retries++
    try {
      if (this.retryAdoption || !this.shared || !(await this.shared.then((server) => server.peer.running, () => false))) {
        if (await this.catchUp() && !this.retryAdoption) this.retries = 0
      }
    } catch {
      // Tried again at the next look.
    }
    if (this.known.size) this.ticking()
  }

  /** Something changed: nothing to do but be ready for the window to ask again. */
  private look(): void {
    if (this.soon || this.closing) return
    this.soon = setTimeout(() => {
      this.soon = null
    }, 150)
    this.soon.unref?.()
  }

  // ---- What is kept between runs ----

  private ready(): Promise<void> {
    this.loaded ??= (async () => {
      if (!this.options.keep) return
      try {
        const saved = rec(JSON.parse(await fs.readFile(path.join(this.options.keep, KNOWN), 'utf8')) as unknown)
        for (const item of list(saved.threads).map(rec)) {
          const id = typeof item.id === 'string' ? item.id : ''
          if (!THREAD_ID.test(id)) continue
          this.known.set(id, { id, folder: typeof item.folder === 'string' ? item.folder : '', title: typeof item.title === 'string' ? item.title : '', at: typeof item.at === 'number' ? item.at : 0 })
        }
      } catch {
        // Nothing was kept yet, or what was kept cannot be read: Togle starts without it.
      }
    })()
    return this.loaded
  }

  private async remember(task: CodexTask): Promise<void> {
    if (this.options.isolated) return
    await this.ready()
    const id = task.id ?? ''
    if (!THREAD_ID.test(id)) return
    this.known.delete(id)
    this.known.set(id, { id, folder: task.folder, title: task.title, at: Date.now() })
    // The oldest are let go of when there are many.
    for (const old of [...this.known.keys()].slice(0, Math.max(0, this.known.size - KEEP_MOST))) this.known.delete(old)
    await this.save()
    this.ticking()
  }

  private async dismiss(known: Known): Promise<void> {
    this.known.delete(known.id)
    await this.save()
  }

  /** A write that fails is only not kept: the thread goes on, and the list shows it. */
  private async save(): Promise<void> {
    const keep = this.options.keep
    if (keep) await keepJson(path.join(keep, KNOWN), { threads: [...this.known.values()] })
  }

  /** Stops using Codex. The threads on the shared server go on: only the connection and the screens close here. */
  async close(): Promise<void> {
    this.closing = true
    await Promise.all([...this.terminals.values()].map(task => task.close()))
    await this.directHooks.close()
    for (const timer of [this.timer, this.soon]) if (timer) clearTimeout(timer)
    this.timer = null
    this.soon = null
    const servers = await Promise.all([this.shared, this.own].map((server) => server?.catch(() => null)))
    this.shared = null
    this.joined = null
    this.own = null
    for (const server of servers) server?.peer.close()
  }
}
