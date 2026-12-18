import { accountOf } from './account'
import { claudeLogin } from './claude-login'
import { cliVersion, upgradeChanged, type AgentUpgrade } from '@shared/agent-upgrade'
import { managedProgram } from './agent-programs'
// Claude Code on this computer. Togle runs each task as one of Claude Code's own background sessions (`claude --bg`) and
// opens its screen when someone looks at it (`claude attach`, in a terminal of Togle's own): the person has the program
// they know, with its keys, its commands and its questions, and the task goes on when the screen is closed and when Togle
// quits. It never touches Claude Code's sign-in: the program is the one the person installed and signed in. What each
// command does is in claude-job.ts, and how Togle hears what a session asks is in claude-hooks.ts.
//
// Opened by what the list says of it, never by guessing:
// - a session in the background, running or stopped: its screen is opened (`attach` brings a stopped one back);
// - one the person has open in a terminal of their own: Togle ends that program first (the hub does) and goes on with the
//   same conversation in the background, as the same session;
// - one only kept on disk: the same, with `--bg --resume`.
// A conversation has one program at a time: when Claude Code says it "started a copy", Togle ends the copy and fails the
// open in words, and never goes on with a second session under the same task.
import { execFile } from 'node:child_process'
import { createHash, randomUUID } from 'node:crypto'
import { promises as fs, readFileSync, realpathSync, statSync } from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { agentQueueWords, CLAUDE_FOLDER_TRUST_REQUIRED, type ModelInfo, type StepDetail, type TaskHistory, type TaskInfo } from '@shared/runner'
import type { SessionHandoff } from '@shared/reach'
import { claudeChange, claudeConversation, claudeLastSaid, claudeModel, claudePicture, claudeSessionCost, claudeSessionListing, claudeStep } from './claude-sessions'
import { claudeHasSession, claudeHomes, claudeWrittenAt } from './claude-transcripts'
import { HookServer, type HookTarget } from './claude-hooks'
import { ClaudeJob, claudeEnv, isJob, rowOf, screenEnv, stateOfJob, type AgentRow, type JobContext, type JobRow } from './claude-job'
import { readClaudeJob, withoutStoppedAliases, withShells } from './claude-registry'
import { claudeFormat, claudeHome } from './session-formats/claude'
import { compactLine } from './session-text'
import { list, rec, text } from './jsonrpc'
import type { RunnerUsage } from '@shared/runner-usage'
import { claudePlan, SessionCosts } from './usage'
import { claudeUsageFiles, TranscriptUsage } from './transcript-usage'
import { listProcesses } from './process-tree'
import { isFileKey } from './file-changes'
import { detailOf, diffOf } from './step-detail'
import { cleanWords, loadPty, openTerminal, TerminalTask, type TerminalChunk } from './terminal'
import type { Backend, Detected, ResumeOptions, StartOptions, TaskHandle, WrapRunnerCommand } from './types'

/** A session Claude Code kept on this computer. */
export interface StoredSession {
  id: string
  title: string
  /** What was asked first, when the title is something else (claude-sessions.ts). */
  asked?: string
  cwd: string
  updatedAt: number
}

export interface ClaudeOptions {
  /** What starts Claude Code, before its flags. Found on this computer when left out. */
  command?: string[]
  wrapCommand?: WrapRunnerCommand
  ownsProcess?: (pid: number) => Promise<boolean>
  jobsFolder?: string
  env?: NodeJS.ProcessEnv
  /** The sessions it lists: `claude agents --json --all` when left out. */
  live?: () => Promise<AgentRow[]>
  /** The sessions it kept, as files under ~/.claude/projects. Read from there when left out. */
  stored?: () => Promise<StoredSession[]>
  /** Where what its screens print goes, for the window. Required: a screen whose words are not told shows only what it had printed when it was opened. */
  told: (chunk: TerminalChunk) => void
  /**
   * A folder of Togle's own, where the address Claude Code posts to, each task's settings file and the list of tasks stay
   * between runs: tasks that went on while Togle was closed are heard again. Without one, nothing is kept.
   */
  keep?: string
  /** What a session said last: read from its file when left out. */
  said?: (session: string) => Promise<string>
  /** Accepted prompts, read from the session history by default. */
  input?: JobContext['input']
  /** A session's conversation, for the Chat view: read from its file when left out. */
  conversation?: (session: string, all: boolean, before?: string) => Promise<TaskHistory | null>
  /** How long a task that Togle runs may do nothing before it is put to rest, in milliseconds: a day when left out. */
  restMs?: number
  /** When a session was last written (its file's time): read from the file when left out. */
  written?: (session: string) => Promise<number | undefined>
  /** How often the sessions are looked at, in milliseconds: while one works, waits or is shown, and otherwise. */
  every?: { busy: number; idle: number }
}

const exec = (file: string, args: string[], options: { cwd?: string; env?: NodeJS.ProcessEnv; timeout?: number }): Promise<{ ok: boolean; text: string; out: string }> =>
  new Promise((resolve) => {
    execFile(file, args, { windowsHide: true, timeout: options.timeout ?? 15_000, maxBuffer: 16 * 1024 * 1024, ...(options.cwd ? { cwd: options.cwd } : {}), ...(options.env ? { env: options.env } : {}) }, (error, stdout, stderr) =>
      resolve({ ok: !error, text: `${stdout}${stderr}`.trim(), out: String(stdout) })
    )
  })

const exists = (file: string): Promise<boolean> => fs.access(file).then(() => true, () => false)

const firstLine = (text: string): string => text.split(/\r?\n/).map((line) => line.trim()).find(Boolean) ?? ''

function processIdentity(pid: number, folder: string, interactive: boolean): string[] | undefined {
  if (!Number.isSafeInteger(pid) || pid < 2) return
  const proc = `/proc/${pid}`
  try {
    if (statSync(proc).uid !== process.getuid?.()) return
    const argv0 = readFileSync(`${proc}/cmdline`, 'utf8').split('\0', 1)[0]
    const executable = realpathSync(`${proc}/exe`)
    const program = path.basename(argv0)
    const versions = path.dirname(executable)
    // Native Claude retitles a background worker; the argv title alone does not identify its executable.
    const nativeWorker = program === 'claude bg-spare' && path.basename(versions) === 'versions' &&
      path.basename(path.dirname(versions)) === 'claude' && /^\d+\.\d+\.\d+$/.test(path.basename(executable))
    if ((interactive ? program !== 'claude' : program !== path.basename(executable) && program !== 'claude' && !nativeWorker) ||
      realpathSync(`${proc}/cwd`) !== folder) return
    const status = readFileSync(`${proc}/stat`, 'utf8')
    const fields = status.slice(status.lastIndexOf(') ') + 2).split(' ')
    // Linux supplies the process start time in field 22, even if the PID has been reused.
    const started = fields[19]
    if (fields[0] === 'Z' || !/^\d+$/.test(started ?? '')) return
    return [started, executable]
  } catch {
    return
  }
}

/** Bind the confirmation to the shared Claude session and, where applicable, its running process. */
export function claudeHandoffOffer(info: TaskInfo): SessionHandoff | undefined {
  if (info.runner !== 'claude' || !path.isAbsolute(info.folder) ||
    !/^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/i.test(info.id)) return
  const pid = info.pid ?? info.jobPid
  // Only Linux can verify the identity of a running process for a remote handoff. Saved sessions have no process.
  if (pid && process.platform !== 'linux') return
  const kind = info.pid ? 'terminal' : info.jobPid ? 'background' : 'saved'
  const savedOptions = info.job ? { needsTerminal: true as const } : {}
  const interrupts = info.state === 'working'
  if (info.state === 'waiting' || info.waitingFor || info.shells?.length || info.monitors?.length ||
    (interrupts && kind === 'saved')) return { kind, ...savedOptions }
  if (info.state === 'failed' && kind !== 'saved' || info.pid && info.jobPid) return
  try {
    const folder = realpathSync(info.folder)
    const identity = pid && processIdentity(pid, folder, kind === 'terminal')
    if (pid && !identity) return
    const token = createHash('sha256').update(JSON.stringify([info.id, kind, info.job, pid, identity, folder, interrupts ? 'working' : info.updatedAt])).digest('base64url')
    return { kind, token, ...savedOptions, ...(interrupts ? { interrupts: true } : {}) }
  } catch {
    return
  }
}

/** The program that starts Claude Code, or null when it is not on this computer. `TOGLE_CLAUDE_PATH` names it by hand. */
export async function findClaude(wrapCommand?: WrapRunnerCommand): Promise<string | null> {
  const forced = process.env.TOGLE_CLAUDE_PATH
  if (forced && (await exists(forced))) return forced
  const words = [process.platform === 'win32' ? 'where' : 'which', 'claude']
  const [program, ...args] = wrapCommand?.(words) ?? words
  const found = (await exec(program, args, {})).out.split(/\r?\n/).map((line) => line.trim()).filter(Boolean)
  if (process.platform !== 'win32') return managedProgram('claude',found[0],wrapCommand)
  const exe = found.find((file) => /\.exe$/i.test(file))
  if (exe) return managedProgram('claude',exe)
  // npm's claude.cmd shim: Node cannot start it without a shell, so the program it starts is used.
  for (const file of found.filter((f) => /\.(cmd|bat)$/i.test(f))) {
    const native = path.join(path.dirname(file), 'node_modules', '@anthropic-ai', 'claude-code', 'bin', 'claude.exe')
    if (await exists(native)) return managedProgram('claude',native)
  }
  return managedProgram('claude')
}

/** A task Togle ran and that goes on without it: what is needed to hear it and to open it again. */
interface Known {
  /** The id its screen is opened with. */
  job: string
  /** The session it was first known by: the task's own id. */
  id: string
  /** Its hook address, when Togle gave it one. */
  key?: string
  folder: string
  title: string
  asks: boolean
}

const KNOWN = 'jobs.json'
async function readKnown(keep: string): Promise<Known[]> {
  try {
    const saved = rec(JSON.parse(await fs.readFile(path.join(keep, KNOWN), 'utf8')) as unknown)
    return list(saved.jobs).map(rec).flatMap(item => {
      const job = text(item.job), id = text(item.id)
      if (!/^[0-9a-f]{8}$/.test(job) || !id) return []
      const key = text(item.key)
      return [{ job, id, ...(/^[0-9a-f]{16}$/.test(key) ? { key } : {}), folder: text(item.folder), title: text(item.title), asks: item.asks === true }]
    })
  } catch {
    return []
  }
}
/** The most words a task is started with: a Windows command line holds about 32,000 characters. */
const MOST_WORDS = 20_000
/** How long a task Togle runs may do nothing before it is put to rest, and how often one that was looked at is looked at again. */
const REST_MS = 24 * 3600_000
const LOOK_AGAIN_MS = 60_000
const STILL_OPEN = 'It is still open in a terminal. End that Claude Code first: a conversation goes on in one program at a time.'
const BACKGROUNDED = /backgrounded\s+·\s+([0-9a-f]{8})/
const COPY = /started a copy as ([0-9a-f]{8})/

const alive = (pid: number): boolean => {
  try {
    process.kill(pid, 0)
    return true
  } catch (error) {
    return (error as NodeJS.ErrnoException).code === 'EPERM'
  }
}

/** The words for a start Claude Code refused, in the person's terms. */
function refusal(text: string): string {
  if (/workspace not trusted/i.test(text)) return CLAUDE_FOLDER_TRUST_REQUIRED
  const said = firstLine(text.replace(/^error:\s*/i, ''))
  return `Claude Code could not start the task in the background${said ? `: ${said.slice(0, 200)}` : '.'}`
}

export class ClaudeBackend implements Backend {
  get shellContext() { return { env: this.options.env, wrapCommand: this.options.wrapCommand } }

  private readonly costs: SessionCosts
  readonly runner = 'claude' as const
  readonly screens = true
  private readonly hooks: HookServer
  private readonly previousHooks = new Map<string, HookServer>()
  private readonly previousJobs = new Map<string, { hooks: HookServer; key: string }>()
  /** The tasks being run: by the id its screen is opened with. */
  private readonly jobs = new Map<string, ClaudeJob>()
  private readonly known = new Map<string, Known>()
  private adopt?: (task: TaskHandle) => void
  private rowsAt: { at: number; rows: AgentRow[] } | null = null
  private asking: Promise<AgentRow[]> | null = null
  private readonly usageSessionId = randomUUID()
  private timer: NodeJS.Timeout | null = null
  private soon: NodeJS.Timeout | null = null
  private closed = false
  private loaded?: Promise<void>
  private resolved?: Promise<JobContext>
  private background?: Promise<string | undefined>
  private folderNeedingReview?: string

  constructor(private readonly options: ClaudeOptions) {
    this.costs = new SessionCosts(options.keep && path.join(options.keep, 'api-usage.json'))
    this.hooks = new HookServer(options.keep)
  }

  private async command(): Promise<string[]> {
    if (this.options.command?.length) return this.options.wrapCommand?.(this.options.command) ?? this.options.command
    const found = await findClaude(this.options.wrapCommand)
    if (!found) throw new Error('Claude Code is not installed on this computer.')
    return this.options.wrapCommand?.([found]) ?? [found]
  }

  private context(): Promise<JobContext> {
    this.resolved ??= this.command().then((command) => ({
      command,
      env: this.options.env ?? process.env,
      told: this.options.told,
      run: (args, cwd) => this.run(command, args, cwd),
      look: () => this.look(),
      said: (session) => (this.options.said ?? claudeLastSaid)(session),
      input: this.options.input ?? (async session => {
        const history = await this.history(session, false)
        return { queued: agentQueueWords(history) ?? [], said: history?.entries.filter(entry => entry.kind === 'you').map(entry => entry.text) ?? [] }
      }),
      over: (job) => void this.finished(job),
      beforeAttach: (task, checkAccess) => this.prepareAttach(task, checkAccess),
      attachedElsewhere: (job) => this.attachedElsewhere(job)
    }))
    this.resolved.catch(() => { this.resolved = undefined })
    return this.resolved
  }

  private async run(command: string[], args: string[], cwd: string): Promise<{ ok: boolean; text: string }> {
    const { ok, text } = await exec(command[0], [...command.slice(1), ...args], { cwd, env: claudeEnv(this.options.env ?? process.env), timeout: 60_000 })
    return { ok, text }
  }

  async account(cwd?: string) {
    const [file, ...args] = await this.command()
    const result = await exec(file, [...args, 'auth', 'status', '--json'], {
      env: claudeEnv(this.options.env ?? process.env), cwd, timeout: 6000
    })
    const row = rec(JSON.parse(result.out))
    return accountOf('claude', result.ok || row.loggedIn === false ? row : undefined)
  }

  async claudeLogin(signal: AbortSignal) {
    if (signal.aborted || (await this.account()).state !== 'signed-out') throw new Error('Check the selected Claude Code account.')
    return claudeLogin(await this.command(), claudeEnv(this.options.env ?? process.env), signal)
  }

  private async billing(cwd?: string): Promise<'subscription' | 'api' | 'signed-out' | 'unknown'> {
    const [file, ...args] = await this.command()
    const result = await exec(file, [...args, 'auth', 'status', '--json'], { env: claudeEnv(this.options.env ?? process.env), cwd, timeout: 6000 })
    const status = rec(JSON.parse(result.out))
    if (status.loggedIn === false) return 'signed-out'
    if (!result.ok || status.loggedIn !== true) return 'unknown'
    if (status.authMethod === 'claude.ai') return 'subscription'
    return /^(api[_-]?key|apiKeyHelper|console|bedrock|vertex|foundry|thirdParty)$/i.test(String(status.authMethod)) || /^(bedrock|vertex|foundry)$/i.test(String(status.apiProvider)) ? 'api' : 'unknown'
  }

  private readonly tokens = new TranscriptUsage('claude', async () => {
    const home = this.options.env?.[claudeFormat.storage.homeEnvironment]
    return claudeUsageFiles(home ? [home] : await claudeHomes())
  })

  async limits() {
    if (await this.billing() !== 'subscription') return []
    const [file, ...args] = await this.command()
    // This read-only control request never starts a model turn.
    const output = await new Promise<string>((resolve, reject) => {
      const child = execFile(file, [...args, '-p', '--input-format', 'stream-json', '--output-format', 'stream-json', '--verbose',
        '--session-id', this.usageSessionId, '--no-session-persistence', '--strict-mcp-config', '--tools', '', '--settings', '{"disableAllHooks":true}'],
        { cwd: os.tmpdir(), env: claudeEnv(this.options.env ?? process.env), windowsHide: true, timeout: 20_000, maxBuffer: 2 * 1024 * 1024 },
        (err, stdout) => err ? reject(err) : resolve(stdout))
      child.stdin?.on('error', () => undefined)
      child.stdin?.end(JSON.stringify({ type: 'control_request', request_id: 'usage', request: { subtype: 'get_usage', skip_behaviors: true } }) + '\n')
    })
    for (const line of output.split(/\r?\n/)) {
      let row
      try { row = rec(JSON.parse(line)) } catch { continue }
      const reply = rec(row.response)
      if (row.type === 'control_response' && reply.request_id === 'usage' && reply.subtype === 'success') return claudePlan(reply.response)
    }
    return []
  }

  async usage(id?: string): Promise<RunnerUsage> {
    if (await this.costs.has(id)) {
      const mode = await this.billing().catch(() => 'unknown')
      if (mode === 'subscription') await this.costs.closeTracked()
      if (mode === 'api') {
        await this.costs.refresh(await this.list(), claudeSessionCost, id)
        const cost = await this.costs.total('api-tasks', id)
        if (cost.amounts.length) return cost
      }
    }
    return this.costs.withTrackedApi(await this.tokens.read(id), id)
  }

  resetProgram() {
    this.resolved = undefined
    this.background = undefined
    this.rowsAt = null
  }

  async upgrade(plan: AgentUpgrade, program: string, check: () => void) {
    const command = [program,'--version']
    const [file,...args] = this.options.wrapCommand?.(command) ?? command
    const result = await exec(file,args,{env:claudeEnv(this.options.env ?? process.env)})
    check()
    if (!result.ok || cliVersion(firstLine(result.out)) !== plan.to) throw new Error(upgradeChanged)
  }

  async detect(): Promise<Detected> {
    const command = this.options.command?.length ? this.options.command : [await findClaude(this.options.wrapCommand)].filter((found): found is string => !!found)
    if (!command.length) return { installed: false }
    const words = [...command, '--version']
    const [program, ...args] = this.options.wrapCommand?.(words) ?? words
    const version = firstLine((await exec(program, args, { env: claudeEnv(this.options.env ?? process.env) })).out)
    return { installed: true, command: command[0], ...(version ? { version } : {}) }
  }

  /** Why Claude Code cannot run a task in the background here, in words, or nothing when it can. */
  private cannotRunInBackground(): Promise<string | undefined> {
    this.background ??= (async () => {
      const command = await this.command()
      const help = await exec(command[0], [...command.slice(1), '--help'], { env: claudeEnv(this.options.env ?? process.env) })
      return !help.ok || /--bg\b/.test(help.text) ? undefined : 'This version of Claude Code cannot run a task in the background. Update it, and Togle will use it.'
    })()
    return this.background
  }

  // ---- What Claude Code lists ----

  /**
   * The sessions as Claude Code lists them. Asked at most once at a time, and reused for `maxAge` milliseconds. A list that
   * must be fresh (what decides whether a conversation may be opened) is never one that was asked before the call.
   */
  private async rows(maxAge = 0, fresh = false): Promise<AgentRow[]> {
    if (!fresh && this.rowsAt && Date.now() - this.rowsAt.at <= maxAge) return this.rowsAt.rows
    if (fresh && this.asking) await this.asking.catch(() => undefined)
    this.asking ??= (async () => {
      try {
        let rows: AgentRow[]
        if (this.options.live) rows = await this.options.live()
        else {
          const command = await this.command()
          const out = await exec(command[0], [...command.slice(1), 'agents', '--json', '--all'], { env: claudeEnv(this.options.env ?? process.env) })
          if (!out.ok) throw new Error(firstLine(out.text) || 'Claude Code did not list its sessions.')
          // What the list calls busy while only a command in the background runs is told apart by the program's own record (claude-registry.ts).
          rows = await withShells(claudeHome(this.options.env), list(JSON.parse(out.out) as unknown).map(rec).map(rowOf), this.options.jobsFolder)
        }
        // Claude Code registers the usage process while it runs, even with session persistence off.
        rows = rows.filter(row => row.sessionId !== this.usageSessionId)
        const owns = this.options.ownsProcess
        if (owns) {
          const available = await Promise.all(rows.map(row => isJob(row) && row.pid ? owns(row.pid) : true))
          rows = rows.filter((_row, index) => available[index])
        }
        this.rowsAt = { at: Date.now(), rows }
        return rows
      } finally {
        this.asking = null
      }
    })()
    return this.asking
  }

  async list(): Promise<TaskInfo[]> {
    await this.ready()
    const reported = await this.rows(1_500).catch(() => [] as AgentRow[])
    const reportedIds = new Set(reported.flatMap(row => row.sessionId ? [row.sessionId] : []))
    const { saved, nonInteractive } = this.options.stored
      ? { saved: await this.options.stored().catch(() => []), nonInteractive: undefined }
      : await claudeSessionListing(100, reportedIds).catch(() => ({ saved: [], nonInteractive: undefined }))
    const savedIds = new Set([...saved.map(session => session.id), ...(nonInteractive ?? [])])
    const current = await withoutStoppedAliases(claudeHome(this.options.env), reported, savedIds, this.options.jobsFolder)
    const rows = current.filter(row => !row.sessionId || !nonInteractive?.has(row.sessionId))
    const found = new Map<string, TaskInfo>()
    for (const session of saved) found.set(session.id, { id: session.id, runner: 'claude', title: session.title, ...(session.asked ? { asked: session.asked } : {}), folder: session.cwd ?? '', state: 'idle', updatedAt: session.updatedAt })
    // One session can be listed twice: as a background session that was stopped, and as the program in a terminal that has
    // it open now. The program that runs is the one to take over, and the background session is the one that opens after.
    for (const row of [...rows.filter(isJob), ...rows.filter((candidate) => !isJob(candidate))]) {
      if (!row.sessionId) continue
      const before = found.get(row.sessionId)
      const job = isJob(row)
      // Claude Code names a session it resumed by its id, which is no name.
      const named = row.name && row.name !== row.id && !/^[0-9a-f]{8}$/.test(row.name) ? row.name : ''
      found.set(row.sessionId, {
        id: row.sessionId,
        runner: 'claude',
        title: before?.title || (job ? this.known.get(row.id)?.title : '') || named || path.basename(row.cwd ?? '') || 'Claude Code task',
        ...(before?.asked ? { asked: before.asked } : {}),
        folder: row.cwd ?? before?.folder ?? '',
        state: stateOfJob(row),
        updatedAt: before?.updatedAt ?? row.startedAt ?? 0,
        // A task in the background has no program of its own to take over: its screen is opened.
        ...(row.pid && !job ? { pid: row.pid } : {}),
        ...(job ? { job: row.id } : before?.job ? { job: before.job } : {}),
        ...(job && row.pid ? { jobPid: row.pid } : before?.jobPid ? { jobPid: before.jobPid } : {}),
        ...(row.status === 'waiting' && row.waitingFor ? { waitingFor: row.waitingFor } : {}),
        ...(row.shells?.length ? { shells: row.shells } : {}),
        ...(row.monitors?.length ? { monitors: row.monitors } : {}),
        ...(row.monitors?.length && row.turnOver ? { turnOver: true } : {})
      })
    }
    for (const task of this.jobs.values()) {
      if (!task.id) continue
      // After "/clear" Claude Code keeps the task in another session: that one is this task, and not a second row.
      if (task.session() !== task.id) found.delete(task.session())
      const before = found.get(task.id)
      found.set(task.id, { id: task.id, runner: 'claude', title: task.title || before?.title || 'Claude Code task', ...(before?.asked ? { asked: before.asked } : {}), folder: task.folder || before?.folder || '', state: task.state, updatedAt: before?.updatedAt ?? Date.now(), job: task.screen.job, ...(before?.pid ? { pid: before.pid } : {}), ...(task.waitingFor ? { waitingFor: task.waitingFor } : {}), ...(task.shells.length ? { shells: [...task.shells] } : {}), ...(task.monitors.length ? { monitors: [...task.monitors] } : {}), ...(task.turnOver ? { turnOver: true } : {}) })
    }
    return [...found.values()].sort((a, b) => b.updatedAt - a.updatedAt)
  }

  // ---- Starting and opening ----

  async start(options: StartOptions): Promise<TaskHandle> {
    if (options.review && (options.checkAccess || options.folder !== this.folderNeedingReview)) throw new Error('Start a Claude Code task in this folder first.')
    const problem = await this.cannotRunInBackground()
    if (problem) throw new Error(problem)
    // The words go in the command that starts it, and a command line is only so long.
    if (options.prompt.length > MOST_WORDS) throw new Error('That is too long to start a task with. Put the words in a file, and ask the task to read it.')
    await this.ready()
    const context = await this.context()
    const asks = options.asks ?? false
    const title = options.title ?? compactLine(options.prompt)
    const billing = this.billing(options.folder).catch(() => 'unknown')
    const hook = await this.hooks.attach(this.waiting(), asks)
    let job: string
    try {
      options.checkAccess?.()
      // Claude's supervisor assigns the session ID for --bg, including after a one-session folder approval.
      job = (await this.backgrounded(context, ['--bg', '--settings', hook.settings, ...(title ? [`--name=${title}`] : []),
        ...(options.prompt ? ['--', options.prompt] : [])], options.folder, options.review)).job
    } catch (error) {
      await this.hooks.forget(hook.key)
      if (!options.checkAccess && error instanceof Error && error.message === CLAUDE_FOLDER_TRUST_REQUIRED) {
        this.folderNeedingReview = options.folder
      }
      throw error
    }
    const row = await this.appears(job)
    if (this.folderNeedingReview === options.folder) this.folderNeedingReview = undefined
    const task = this.make(context, row, { key: hook.key, title, folder: options.folder })
    this.hooks.retarget(hook.key, task)
    await this.remember({ job, id: task.id as string, key: hook.key, folder: options.folder, title, asks })
    if (task.id && await billing === 'api') await this.costs.track(task.id)
    if (options.prompt) task.began()
    // A screen that cannot open does not undo the task: it goes on, and its screen says why it is closed.
    await task.show().catch(() => undefined)
    return task
  }

  async reviewFolder(folder: string, output?: (chunk: TerminalChunk) => void, checkAccess?: () => void): Promise<TaskHandle> {
    if (!checkAccess && folder !== this.folderNeedingReview) throw new Error('Start a Claude Code task in this folder first.')
    const [pty, context] = await Promise.all([loadPty(), this.context()])
    if (!pty) throw new Error('Togle cannot open the Claude Code terminal on this computer.')
    const [program, ...args] = context.command
    // Claude Code shows and records its own decision. The composer keeps the draft until a normal start succeeds.
    checkAccess?.()
    const terminal = openTerminal(pty, program, args, folder, screenEnv(context.env))
    return new TerminalTask('claude', randomUUID(), 'Review folder trust', folder, 'Claude Code', terminal, undefined,
      output ?? (() => undefined), () => undefined)
  }

  async resume(id: string, options: ResumeOptions = {}): Promise<TaskHandle> {
    await this.ready()
    const context = await this.context()
    const rows = await this.rows(0, true)
    // What the list says decides how it opens: a session in the background has its screen opened, whatever its state.
    const row = rows.filter(isJob).find((candidate) => (options.job ? candidate.id === options.job : candidate.sessionId === id))
    if (options.job && !row) throw new Error('That task is gone.')
    // A conversation goes on in one program at a time: one open in a terminal is ended first (by the hub, with the person's
    // yes), or this would split the saved conversation in two.
    const open = rows.find((candidate) => candidate.sessionId === (row?.sessionId ?? id) && candidate.kind !== 'background' && candidate.pid)
    if (open?.pid && alive(open.pid)) throw new Error(STILL_OPEN)
    let task = row ? this.jobs.get(row.id) : undefined
    if (row && !task) {
      await this.prepareHook(row.id)
      await this.reconnectApprovals(row)
      task = this.jobs.get(row.id) ?? this.take(context, row, options.folder)
    }
    task ??= await this.begin(context, id, options)
    await task.show()
    return task
  }

  /**
   * Why Claude Code's own screen cannot be opened for a session here, in words, or nothing when it can: asked before a
   * program the person is using is ended for it.
   */
  async screenProblem(id: string): Promise<string | undefined> {
    const problem = await this.cannotRunInBackground().catch(() => undefined)
    if (problem) return problem
    if (!(await loadPty())) return 'Togle cannot open a terminal on this computer, so the Claude Code in its terminal was left as it is.'
    // A session that has had no message has no conversation to open: it was left as it is, and can be used where it is.
    const kept = this.options.stored ? (await this.options.stored().catch(() => [])).some((session) => session.id === id) : await claudeHasSession(id)
    return kept ? undefined : 'This Claude Code has not had a message yet, so there is no conversation to open here. It was left as it is.'
  }

  async handoffOffer(info: TaskInfo, chatOnly: boolean): Promise<SessionHandoff | undefined> {
    const offer = claudeHandoffOffer(info)
    if (chatOnly && offer?.needsTerminal && offer.kind === 'saved' && offer.token && await this.safeChatJobKey(info)) {
      return { kind: 'saved', token: offer.token }
    }
    return offer
  }

  /** A stopped job is safe for Chat if it will reopen with the host's approval hook and standard permissions. */
  private async safeChatJobKey(info: TaskInfo): Promise<string | undefined> {
    const { keep, jobsFolder = path.join(claudeHome(this.options.env), claudeFormat.storage.jobDirectory) } = this.options
    const known = info.job ? this.known.get(info.job) : undefined
    if (!keep || info.state === 'failed' || !known?.key || !known.asks ||
        known.id !== info.id || known.folder !== info.folder) return
    const record = claudeFormat.read.job(await readClaudeJob(jobsFolder, known.job))
    if (record.sessionId !== info.id || record.cwd !== info.folder ||
        (record.resumeSessionId != null && record.resumeSessionId !== info.id)) return
    const [flag, settings, ...options] = list(record.respawnFlags)
    if (flag !== '--settings' || settings !== path.join(keep, 'hooks', known.key + '.json') || options.length % 2 !== 0) return
    let standardMode = false
    for (let i = 0; i < options.length; i += 2) {
      const option = options[i], value = options[i + 1]
      if (option === '--permission-mode' && value === 'default') standardMode = true
      else if ((option !== '--model' && option !== '--effort') || typeof value !== 'string' || !/^\w[\w.:[\]-]*$/.test(value)) return
    }
    if (standardMode) return known.key
  }

  /** A confirmed remote handoff or continuation of a shared Claude session. */
  async takeOverSession(info: TaskInfo, token: string, allowed: () => boolean, chatOnly = false): Promise<TaskHandle> {
    const changed = () => new Error('This Claude session changed. Check it and confirm the handoff again.')
    const offer = claudeHandoffOffer(info)
    if (offer?.token !== token || !allowed() || (chatOnly && (offer.kind !== 'saved' || offer.interrupts))) throw changed()
    const folder = await fs.realpath(info.folder)
    await this.ready()
    const context = await this.context()
    const problem = await this.screenProblem(info.id)
    if (problem) throw new Error(problem)
    const original = (rows: AgentRow[]): JobRow | undefined => info.job
      ? rows.filter(isJob).find(row => row.id === info.job && row.sessionId === info.id && row.cwd === info.folder)
      : undefined
    const current = await this.rows(0, true)
    const active = current.filter(row => row.sessionId === info.id && row.pid && alive(row.pid))
    const [row] = active
    const pid = info.pid ?? info.jobPid
    if (!pid ? active.length !== 0 : (active.length !== 1 || row.pid !== pid || row.status !== (offer.interrupts ? 'busy' : 'idle') || row.waitingFor ||
      row.shells?.length || row.monitors?.length || row.cwd !== info.folder ||
      (offer.kind === 'background' ? !isJob(row) || row.id !== info.job : row.kind === 'background'))) throw changed()
    if (info.job && !original(current)) throw changed()
    if (!offer.interrupts) {
      const written = await (this.options.written ?? claudeWrittenAt)(info.id)
      if (written !== undefined && written > info.updatedAt) throw changed()
    }
    if (!allowed() || claudeHandoffOffer(info)?.token !== token) throw changed()
    // Opening an idle background session can use its existing worker. A confirmed interrupt still stops the turn.
    const closed = !!pid && (offer.kind === 'terminal' || offer.interrupts === true)
    if (pid && closed) {
      if (offer.kind === 'background') {
        const stopped = await context.run(['stop', info.job!], folder)
        if (!stopped.ok) throw new Error('Claude could not pause this background session. Try again once it is idle.')
      } else {
        // Claude reports active commands and monitors. Signal Claude itself so it can close its connections normally.
        try { process.kill(pid, 'SIGTERM') }
        catch { throw changed() }
      }
      for (let waited = 0; alive(pid) && waited < 5_000; waited += 100) {
        await new Promise(resolve => setTimeout(resolve, 100))
      }
      if (alive(pid)) throw new Error('Claude did not exit. Check the session on the server before trying again.')
    }
    try {
      if (!allowed()) throw new Error('Remote control was turned off during the handoff.')
      const remaining = await this.rows(0, true)
      const expectedPid = closed ? undefined : pid
      if (remaining.some(item => item.sessionId === info.id && item.pid && item.pid !== expectedPid && alive(item.pid))) throw changed()
      const checkAccess = (): void => {
        if (!allowed() || realpathSync(info.folder) !== folder ||
          (expectedPid && claudeHandoffOffer(info)?.token !== token)) throw changed()
      }
      checkAccess()
      if (info.job) {
        const existing = original(remaining)
        if (!existing || (expectedPid && existing.pid !== expectedPid) ||
            (chatOnly && (existing.pid || existing.waitingFor || existing.state === 'failed'))) throw changed()
        await this.prepareHook(existing.id)
        if (chatOnly) {
          const key = await this.safeChatJobKey(info)
          if (!key || this.listeningKey(existing) !== key) throw changed()
        }
        checkAccess()
        const opened = this.jobs.get(existing.id)
        const task = opened ?? this.make(context, existing, { id: info.id, key: this.listeningKey(existing), title: info.title, folder })
        try {
          // Claude keeps the background job's launch settings. Passing new flags to --bg would fork the conversation.
          await task.show(checkAccess)
          return task
        } catch (error) {
          if (!opened && this.jobs.get(existing.id) === task) this.jobs.delete(existing.id)
          throw error
        }
      }
      const task = await this.begin(context, info.id, { folder, asks: true, flags: ['--permission-mode', 'default'], checkAccess })
      await task.show(checkAccess).catch(() => undefined)
      checkAccess()
      return task
    } catch (error) {
      if (!closed) throw error
      const command = info.job ? `claude attach ${info.job}` : `claude --resume ${info.id}`
      throw new Error(`${(error as Error).message} You can reopen the conversation on the server with ${command}.`, { cause: error })
    }
  }

  /** A session's conversation as its file keeps it: what the Chat view shows, also of what was said before Togle opened it. */
  history(id: string, all: boolean, before?: string): Promise<TaskHistory | null> {
    return (this.options.conversation ?? claudeConversation)(id, all, before)
  }

  /** The model and the effort of the session's last answer, from the end of its file. */
  modelOf(id: string): Promise<ModelInfo | null> {
    return claudeModel(id)
  }

  /** A picture the person put in that conversation (pasted, a screenshot), read again from the session's file. */
  picture(id: string, key: string): Promise<{ type: string; data: string } | null> {
    return claudePicture(id, key)
  }

  /** What a step of that conversation holds (what a command printed, a thought's words, how a file changed), read again from the session's file. */
  async step(id: string, more: string): Promise<StepDetail | null> {
    if (isFileKey(more)) return diffOf(await claudeChange(id, more).catch(() => null))
    return detailOf(await claudeStep(id, more).catch(() => null))
  }

  /** A session that is not in the background yet goes there, as the same session. */
  private async begin(context: JobContext, id: string, options: ResumeOptions): Promise<ClaudeJob> {
    const problem = await this.cannotRunInBackground()
    if (problem) throw new Error(problem)
    // A session id is a UUID: anything else could be read as a flag.
    if (!/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(id)) throw new Error('That is not a session Claude Code knows.')
    const info = (await this.list()).find((task) => task.id === id)
    if (info?.job) throw new Error('Claude has a background job for this conversation now. Refresh Agents and reopen the session.')
    const previousJobs = new Set((this.rowsAt?.rows ?? []).filter(isJob).map(row => row.id))
    const folder = options.folder ?? info?.folder ?? os.homedir()
    const asks = options.asks === true
    const hook = await this.hooks.attach(this.waiting(), asks)
    let started: { job: string; copy: boolean }
    try {
      options.checkAccess?.()
      started = await this.backgrounded(context, ['--bg', '--resume', id, '--settings', hook.settings, ...(options.flags ?? [])], folder)
    } catch (error) {
      await this.hooks.forget(hook.key)
      throw error
    }
    // A job that was already there may own the original conversation or a worktree.
    const copied = async (): Promise<never> => {
      if (started.job !== id.slice(0, 8) && !previousJobs.has(started.job)) await this.discard(context, started.job, folder)
      await this.hooks.forget(hook.key)
      throw new Error('Claude could not reopen the original conversation. Refresh Agents and try opening the session again.')
    }
    if (started.copy) return copied()
    const row = await this.appears(started.job)
    if (row.sessionId !== id) return copied()
    const title = info?.title ?? ''
    const task = this.make(context, row, { key: hook.key, title, folder })
    this.hooks.retarget(hook.key, task)
    await this.remember({ job: started.job, id, key: hook.key, folder, title, asks })
    return task
  }

  /** Runs `claude --bg ...` and says which session it made. Claude Code's refusal is told in words. */
  private async backgrounded(context: JobContext, args: string[], folder: string, review?: StartOptions['review']): Promise<{ job: string; copy: boolean }> {
    const out = await (review ? this.backgroundWithApproval(context, args, folder, review) : context.run(args, folder))
    const job = BACKGROUNDED.exec(out.text)?.[1]
    if (review && !job) throw new Error('Claude Code did not start this task. Your draft is saved.')
    if (!out.ok || !job) throw new Error(refusal(out.text))
    const copy = COPY.exec(out.text)?.[1]
    return { job: copy ?? job, copy: !!copy }
  }

  private async backgroundWithApproval(context: JobContext, args: string[], folder: string, review: NonNullable<StartOptions['review']>): Promise<{ ok: boolean; text: string }> {
    const pty = await loadPty()
    if (!pty) throw new Error('Togle cannot open the Claude Code terminal on this computer.')
    const [program, ...prefix] = context.command
    const terminal = openTerminal(pty, program, [...prefix, ...args], folder, screenEnv(context.env))
    const screen = new TerminalTask('claude', randomUUID(), 'Review folder trust', folder, 'Claude Code', terminal, undefined,
      review.output ?? (() => undefined), () => undefined)
    const finished = new Promise<{ ok: boolean; text: string }>(resolve => {
      terminal.onExit(({ exitCode, signal }) => resolve({ ok: exitCode === 0 && !signal, text: cleanWords(screen.read().text) }))
    })
    try { review.opened(screen) }
    catch (error) { await screen.close(); throw error }
    return finished
  }

  /** A session Claude Code started appears in its list a moment later. */
  private async appears(job: string): Promise<JobRow & { sessionId: string }> {
    for (let waited = 0; waited < 20_000; waited += 300) {
      const row = (await this.rows(0).catch(() => [] as AgentRow[])).filter(isJob).find((candidate) => candidate.id === job)
      if (row?.sessionId) return { ...row, sessionId: row.sessionId }
      await new Promise((resolve) => setTimeout(resolve, 300))
    }
    throw new Error('Claude Code started the task, but it did not show in its list. Open the Agents list again in a moment.')
  }

  private async discard(context: JobContext, job: string, folder: string): Promise<void> {
    await context.run(['stop', job], folder)
    await new Promise((resolve) => setTimeout(resolve, 1_500))
    await context.run(['rm', job], folder)
  }

  // ---- Tasks ----

  /** The task a hook key is for, found when something asks: a session that went on while Togle was closed, or was opened again. */
  private slot(job: string): HookTarget {
    return {
      permission: async (event, gone) => {
        const task = await this.hearing(job)
        return task?.permission(event, gone)
      }
    }
  }

  /** For a key made before its task is: nothing is decided until the task is there. */
  private waiting(): HookTarget {
    return { permission: () => Promise.resolve(undefined) }
  }

  private async hearing(job: string): Promise<ClaudeJob | undefined> {
    const have = this.jobs.get(job)
    if (have) return have
    const row = (await this.rows(0).catch(() => [] as AgentRow[])).filter(isJob).find((candidate) => candidate.id === job)
    if (!row) return undefined
    return this.adoptJob(await this.context(), row)
  }

  /** The job list and a hook callback can find the same worker during startup. Keep the handle Chat already uses. */
  private adoptJob(context: JobContext, row: JobRow): ClaudeJob {
    const existing = this.jobs.get(row.id)
    if (existing) return existing
    const task = this.take(context, row)
    this.adopt?.(task)
    return task
  }

  /** A session in the background that Togle takes up: one it ran before, or one the person started themselves (which has no hook to hear it by). */
  private take(context: JobContext, row: JobRow, folder?: string): ClaudeJob {
    const known = this.known.get(row.id)
    const named = row.name && row.name !== row.id && !/^[0-9a-f]{8}$/.test(row.name) ? row.name : ''
    return this.make(context, row, { key: this.listeningKey(row), title: known?.title || named || path.basename(row.cwd ?? folder ?? '') || 'Claude Code task', folder: row.cwd ?? known?.folder ?? folder ?? os.homedir(), id: known?.id })
  }

  private async prepareHook(job: string): Promise<void> {
    const known = this.known.get(job)
    if (known?.key && !this.hooks.hears(known.key)) {
      // The host may have missed its first look at agents. Reopening a known job restores its saved callback.
      await this.hooks.attach(this.slot(job), known.asks, known.key).catch(() => undefined)
    }
  }

  /** A job from another desktop profile can keep using its original approval callback. */
  private async reconnectApprovals(row: JobRow): Promise<void> {
    const { keep, ownsProcess, jobsFolder = path.join(claudeHome(this.options.env), claudeFormat.storage.jobDirectory) } = this.options
    if (!keep || ownsProcess || this.closed || !row.sessionId || !row.cwd || this.listeningKey(row)) return
    const state = claudeFormat.read.job(await readClaudeJob(jobsFolder, row.id))
    const [flag, settings, ...rest] = list(state.respawnFlags)
    if (state.sessionId !== row.sessionId || state.cwd !== row.cwd || flag !== '--settings' ||
        typeof settings !== 'string' || !path.isAbsolute(settings) || rest.some(value => typeof value === 'string' && /^--settings(?:=|$)/.test(value))) return

    const settingsPath = path.normalize(settings)
    if (process.platform === 'win32' && !/^[a-z]:\\/i.test(settingsPath)) return
    const hooksFolder = path.dirname(settingsPath)
    const previous = path.dirname(hooksFolder)
    if (path.basename(hooksFolder) !== 'hooks' || path.basename(previous) !== 'claude' || previous === path.resolve(keep)) return
    const original = (await readKnown(previous)).find(item => item.job === row.id && item.id === row.sessionId && item.folder === row.cwd)
    const key = original?.key
    if (!original || !key || path.basename(settingsPath) !== `${key}.json` || this.closed) return

    const hooks = this.previousHooks.get(previous) ?? new HookServer(previous)
    this.previousHooks.set(previous, hooks)
    if (!await hooks.reconnect(key, {
      permission: async (event, gone) => {
        if (typeof event.session_id !== 'string') return null
        const task = await this.hearing(row.id)
        return task && task.session() === event.session_id ? task.permission(event, gone) : null
      }
    })) return
    if (this.closed) { await hooks.close(); return }
    this.previousJobs.set(row.id, { hooks, key })
    if (!this.known.has(row.id)) {
      await this.remember({ job: original.job, id: original.id, folder: original.folder, title: original.title, asks: original.asks })
    }
  }

  private async prepareAttach(task: ClaudeJob, checkAccess?: () => void): Promise<boolean | undefined> {
    const rows = await this.rows(0, true).catch(() => [] as AgentRow[])
    const session = task.session()
    if (rows.some(row => row.sessionId === session && row.kind !== 'background' && row.pid && alive(row.pid))) throw new Error(STILL_OPEN)
    const row = rows.find((candidate): candidate is JobRow => isJob(candidate) && candidate.id === task.job)
    if (!row?.sessionId) return
    if (row.sessionId !== session) throw new Error('The Claude session changed. Open the conversation again.')
    if (!row.pid) await this.recoverSavedJob(task, row, checkAccess)
    await this.prepareHook(row.id)
    if (!checkAccess) await this.reconnectApprovals(row)
    return !!this.listeningKey(row)
  }

  /** Recover a stopped Togle job whose original settings were removed when an old host lost its registry entry. */
  private async recoverSavedJob(task: ClaudeJob, row: JobRow, checkAccess?: () => void): Promise<void> {
    const { jobsFolder, keep } = this.options
    if (!jobsFolder || !keep || !row.sessionId || !row.cwd) return
    const record = claudeFormat.read.job(await readClaudeJob(jobsFolder, row.id))
    if (record.sessionId !== row.sessionId || record.cwd !== row.cwd) return
    const [flag, settings, ...mode] = list(record.respawnFlags)
    if (flag !== '--settings' || typeof settings !== 'string' ||
        (mode.length !== 0 && (mode.length !== 2 || mode[0] !== '--permission-mode' || mode[1] !== 'default'))) return
    const key = /^([a-f0-9]{16})\.json$/.exec(path.basename(settings))?.[1]
    if (!key || settings !== path.join(keep, 'hooks', key + '.json')) return
    const known = this.known.get(row.id)
    if (known) {
      if (known.key !== key || known.id !== row.sessionId) return
      await this.prepareHook(row.id)
    } else {
      if (this.hooks.hears(key) || [...this.known.values()].some(item => item.key === key)) return
      checkAccess?.()
      // A lost settings file uses the standard approval rules. Keep any existing settings.
      try {
        await this.hooks.attach(this.slot(row.id), true, key, { createOnly: true })
      } catch (error) {
        if ((error as NodeJS.ErrnoException).code === 'EEXIST') return
        throw error
      }
      await this.remember({ job: row.id, id: row.sessionId, key, folder: task.folder, title: task.title, asks: true })
    }

    // Claude attaches to stopped workers, but a failed launch returns its old error until explicitly restarted.
    if (row.state !== 'failed' || record.state !== 'failed' || record.resumeSessionId !== row.sessionId || record.inFlight ||
        typeof record.detail !== 'string' || !record.detail.trimEnd().endsWith('Settings file not found: ' + settings) ||
        !this.hooks.hears(key) || !await exists(settings)) return
    const context = await this.context()
    const rows = await this.rows(0, true)
    const current = rows.find(candidate => isJob(candidate) && candidate.id === row.id)
    if (current?.sessionId !== row.sessionId || current.cwd !== row.cwd) throw new Error('The Claude session changed. Open the conversation again.')
    if (current.pid || current.state !== 'failed') return
    if (rows.some(candidate => candidate.sessionId === row.sessionId && candidate.pid)) throw new Error(STILL_OPEN)
    checkAccess?.()
    const result = await context.run(['respawn', row.id], row.cwd)
    if (!result.ok) throw new Error('Claude Code could not restart the saved conversation.')
  }

  private listeningKey(row: JobRow): string | undefined {
    const key = this.known.get(row.id)?.key
    // A worker already running still has the originally configured port.
    if (key && this.hooks.hears(key) && (!row.pid || !this.hooks.portMoved)) return key
    const previous = this.previousJobs.get(row.id)
    if (previous?.hooks.hears(previous.key)) return previous.key
  }

  private make(context: JobContext, row: JobRow, task: { key?: string; title: string; folder: string; id?: string }): ClaudeJob {
    const job = new ClaudeJob(context, row.id, task.id ?? row.sessionId ?? row.id, task.title, task.folder, task.key)
    this.jobs.set(row.id, job)
    job.seen(row)
    this.ticking()
    return job
  }

  /** Picks up the tasks Togle ran before and that went on without it, and listens for the ones that ask later. */
  async restore(adopt: (task: TaskHandle) => void): Promise<void> {
    this.adopt = adopt
    await this.ready()
    for (const known of this.known.values()) await this.prepareHook(known.job)
    let rows: AgentRow[]
    try {
      rows = await this.rows(0)
    } catch {
      // Claude Code could not list its sessions now: what Togle knows of them is kept.
      return
    }
    const context = await this.context().catch(() => undefined)
    if (!context) return
    for (const known of [...this.known.values()]) {
      const row = rows.filter(isJob).find((candidate) => candidate.id === known.job)
      if (!row) {
        // A job from before the sandbox may still be using its original hook settings.
        if (!this.options.ownsProcess) await this.dismiss(known)
        continue
      }
      if (row.pid) {
        await this.reconnectApprovals(row)
        this.adoptJob(context, row)
      }
    }
    this.ticking()
  }

  // ---- Looking at the sessions ----

  private ticking(): void {
    if (this.timer || this.closed) return
    const busy = [...this.jobs.values()].some((job) => job.state === 'working' || job.state === 'waiting' || job.open)
    const every = this.options.every ?? { busy: 1_500, idle: 5_000 }
    this.timer = setTimeout(() => {
      this.timer = null
      void this.tick()
    }, busy ? every.busy : every.idle)
    this.timer.unref?.()
  }

  /** Something changed: the sessions are looked at in a moment, and not once for each change. */
  private look(): void {
    if (this.soon || this.closed) return
    this.soon = setTimeout(() => {
      this.soon = null
      void this.tick()
    }, 150)
    this.soon.unref?.()
  }

  private async tick(): Promise<void> {
    if (this.timer) {
      clearTimeout(this.timer)
      this.timer = null
    }
    if (this.closed) return
    try {
      const rows = (await this.rows(0)).filter(isJob)
      for (const task of [...this.jobs.values()]) task.seen(rows.find((row) => row.id === task.job))
      await this.rest()
      // A task of Togle's that came back to life (the person opened it in their own terminal) is Togle's again.
      for (const known of this.known.values()) {
        const row = rows.find((candidate) => candidate.id === known.job)
        if (row?.pid && !this.jobs.has(known.job)) {
          await this.prepareHook(known.job)
          await this.reconnectApprovals(row)
          this.adoptJob(await this.context(), row)
        }
      }
    } catch {
      // The list could not be asked now: the next look tries again, and nothing is taken for gone.
    }
    if (this.jobs.size || this.known.size) this.ticking()
  }

  /**
   * A task Togle runs that has done nothing for a day is put to rest: its program ends and its conversation stays, the task is still
   * Done in the list, and opening it brings the same session back. Without this each task Togle ever started would keep a program
   * and its memory. Only a task that is idle, with no screen of Togle's open on it and no `claude attach` of the person's own in a
   * terminal: ending that would end their screen under them. Quiet is counted from the latest of what Togle saw the task do, when it
   * started, and when its file was last written, which a restart of Togle does not change.
   */
  private async rest(): Promise<void> {
    const limit = this.options.restMs ?? REST_MS
    const again = Math.min(LOOK_AGAIN_MS, limit)
    for (const task of [...this.jobs.values()]) {
      const now = Date.now()
      if (!task.restable || now - task.restTried < again) continue
      const seen = Math.max(task.lastActive, task.startedAt)
      if (now - seen < limit) continue
      task.restTried = now
      try {
        const written = await (this.options.written ?? claudeWrittenAt)(task.session()).catch(() => undefined)
        if (now - Math.max(seen, written ?? 0) < limit) continue
        if (await this.attachedElsewhere(task.job)) continue
        await task.rest()
      } catch {
        // Not put to rest this time: it is looked at again later, and nothing is lost.
      }
    }
  }

  /** Whether a terminal of the person's own has the session open (`claude attach <id>`). */
  private async attachedElsewhere(job: string): Promise<boolean> {
    const attach = new RegExp(`\\battach\\s+${job}\\b`)
    return (await listProcesses().catch(() => [])).some((program) => attach.test(program.command))
  }

  // ---- What is kept between runs ----

  private ready(): Promise<void> {
    this.loaded ??= (async () => {
      if (!this.options.keep) return
      for (const item of await readKnown(this.options.keep)) this.known.set(item.job, item)
    })()
    return this.loaded
  }

  private async remember(known: Known): Promise<void> {
    this.known.set(known.job, known)
    await this.save()
  }

  private async save(): Promise<void> {
    const keep = this.options.keep
    if (!keep) return
    const file = path.join(keep, KNOWN)
    const temp = `${file}.${process.pid}.tmp`
    try {
      await fs.mkdir(keep, { recursive: true })
      await fs.writeFile(temp, JSON.stringify({ jobs: [...this.known.values()] }), { mode: 0o600 })
      await fs.rename(temp, file)
    } catch {
      // Not kept this time: the task goes on, and is found again from Claude Code's own list.
      await fs.rm(temp, { force: true }).catch(() => undefined)
    }
  }

  /** The session is gone for good (removed with `claude rm`): nothing of it is kept. */
  private async dismiss(known: Known): Promise<void> {
    this.known.delete(known.job)
    if (known.key) await this.hooks.forget(known.key)
    await this.save()
  }

  private async finished(job: ClaudeJob): Promise<void> {
    if (this.jobs.get(job.job) !== job) return
    this.jobs.delete(job.job)
    const previous = this.previousJobs.get(job.job)
    previous?.hooks.detach(previous.key)
    this.previousJobs.delete(job.job)
    const known = this.known.get(job.job)
    if (!known) return
    const { jobsFolder } = this.options
    if (jobsFolder) {
      // Claude can omit a saved job while starting its process or while its PID cannot be verified.
      const exists = await fs.stat(path.join(jobsFolder, job.job, 'state.json')).then(() => true, error => error.code !== 'ENOENT')
      if (this.jobs.has(job.job) || this.known.get(job.job) !== known) return
      if (exists) {
        if (known.key) this.hooks.retarget(known.key, this.slot(job.job))
        return
      }
    }
    await this.dismiss(known)
  }

  /** Stops using Claude Code. The tasks go on in the background: only their screens close here, and what waits is left to their own screens. */
  async close(): Promise<void> {
    this.closed = true
    for (const timer of [this.timer, this.soon]) if (timer) clearTimeout(timer)
    this.timer = null
    this.soon = null
    await Promise.all([...this.jobs.values()].map((task) => task.close()))
    await Promise.all([this.hooks, ...this.previousHooks.values()].map(hooks => hooks.close()))
  }
}
