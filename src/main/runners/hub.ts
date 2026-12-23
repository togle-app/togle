import { RunnerSignins, type SessionAccounts } from './signins'
import { sameUpgrade, upgradeProblem, upgradeBusy, upgradeChanged, upgradeFailed, type AgentUpgrade } from '@shared/agent-upgrade'
import { setupAgent } from '@shared/agent-setup'
import { upgradeFor, type AgentPrograms } from './agent-programs'
import { isProfile, profileAgent, changedLogin } from '@shared/agent-account'
// Every coding agent's tasks as one list for the window, and what the person can do with them. The agents' own
// backends (codex.ts, claude.ts) know how to talk to their agent; this joins them: the tasks they keep on this computer,
// the ones Togle runs (with what happened in each, so the window can show it), and the actions on a task by its key.
import { promises as fs } from 'node:fs'
import { createHash, randomBytes } from 'node:crypto'
import { homedir } from 'node:os'
import { isAbsolute } from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { GENI_YOLO_MS } from '@shared/geni'
import { chatProgress, chatReply } from '@shared/chat'
import { chatHistory } from './history-turns'
import type { AgentSetupIssue } from '@shared/runner'
import { agentQueueWords, canOpenRemoteTaskScreen, codexSwitchProblem, hasActiveTurn, isSignedOut, KNOWN_AGENTS, SIGN_IN_COMMANDS, taskHandoffProblem, type Decision, type LogEntry, type ModelInfo, type RunnerKind, type RunnerStatus, type SignInChoice, type StartRequest, type StepDetail, type TaskAttention, type TaskDetail, type TaskEvent, type TaskHistory, type TaskInfo, type TaskOffers, type TaskState, type TaskView, type ViewRequest } from '@shared/runner'
import { dangerOf } from '@shared/runner-command'
import type { TerminalSize } from '@shared/remote-terminal'
import { canReopenChat } from '@shared/reach'
import type { PhoneDelivery, PhoneQueue } from '@shared/phone-report'
import { PhoneMessageNotDispatched, queueRevision, ReportSessionChanged } from '../reach/phone-report'
import type { HostedTerminal } from '../reach/terminal'
import { phoneChoices } from '../reach/share'
import type { RunnerUsage, UsageWindow } from '@shared/runner-usage'
import { codexQuestionReplies } from '@shared/codex-questions'
import { replyWords, withQuote } from '@shared/quote'
import { ownGroupOf, placeWords, projectFolderOf } from '@shared/task-groups'
import { carriedFlags } from './claude-job'
import { askedLine } from './session-text'
import { endTree, listProcesses } from './process-tree'
import type { SortTask } from './subjects'
import { refuseCommand, type TerminalChunk } from './terminal'
import { ShellPanes } from './shell-panes'
import type { Backend, Detected, StartOptions, TaskHandle, TerminalSide } from './types'

/** The agents Togle knows by name; an added agent is named by its backend. */
export const RUNNER_NAMES: Readonly<Record<RunnerKind, string>> = KNOWN_AGENTS

/** The names Togle gave tasks, kept between runs. */
export interface TitleStore {
  get(key: string): string | undefined
  set(key: string, title: string): void
}

/** A task Togle started or picked up, remembered: some agents cannot list their own sessions. */
export interface TaskRecord {
  background?: true
  runner: RunnerKind
  id: string
  title: string
  folder: string
  /** When it was started or picked up, in milliseconds. */
  at: number
}

export interface RecordStore {
  all(): TaskRecord[]
  add(record: TaskRecord): void
}

/** Which tasks finished since the person last had them on screen (titles.ts keeps it). */
export interface FreshStore {
  has(key: string): boolean
}

export interface HubOptions {
  backends: Backend[]
  shellOutput?: (chunk: TerminalChunk) => void
  requireShellIsolation?: boolean
  accounts?: SessionAccounts
  defaultName?(runner: string): string | undefined
  limitsChanged?: (runner: string, windows: UsageWindow[]) => void
  /** Something the window shows has changed. Called at most about every 100 ms. */
  changed: () => void
  titles?: TitleStore
  records?: RecordStore
  /** Which tasks finished since the person last looked: their rows say "done · new". */
  fresh?: FreshStore
  /** Togle's sorting (subjects.ts): each task's heading, and the tasks as listed, for the places a task joined. */
  subjects?: { of(key: string, place: string): string | undefined; notice(tasks: SortTask[]): void }
  /** The person's home folder: a task that works there, or in no folder, is in no project. A test gives its own. */
  home?: string
  /** How long the agents' lists are reused, in milliseconds. */
  cacheMs?: number
  /** How long the agents found count as found before they are looked for again (behind the last answer), in milliseconds. */
  statusMs?: number
  /** How long quitting waits for the commands of stopped tasks to end, in milliseconds. */
  quitWaitMs?: number
  /** A task was started here, from whichever place: told with what it was started from. */
  started?: (task: TaskView, request: StartRequest, remote: boolean, reviewed: boolean) => void
  /** Adds to where agents are looked for what the person's terminal would see; true when that added anything. */
  widenPath?: () => Promise<boolean>
}

interface Owned {
  key: string
  handle: TaskHandle
  log: LogEntry[]
  progress?: string
  initial?: LogEntry
  /** Commands in progress. */
  running: number
  updatedAt: number
  off: () => void
  /** Remote reads waiting for the current conversation's saved history. */
  reportHistoryWaiters?: Set<() => void>
  /** The error the last turn ended with, until the person replies: the task stopped by itself. */
  problem?: string
  /** What the agent's program said of that error, apart from the agent's own words: what tells that it is signed out. */
  fault?: string
  setup?: AgentSetupIssue
  /** An error the agent told just now: it explains the program stopping, when that comes right after. */
  justSaid?: string
  /** Why the agent's program stopped, when it stopped by itself. */
  crash?: string
  /** What the person sent from Chat while the agent could not take words, waiting for its turn to end (see `sendOrHold`). */
  held?: string[]
  /** Why what is held did not go in, when it did not. */
  heldNote?: string
  /** What is held waits for the person to send it: the task was stopped, or the words did not go in. */
  heldPaused?: boolean
  /** The moment after a turn ended, once more looked at, before what is held goes in. */
  heldTimer?: ReturnType<typeof setTimeout>
}

type Reading<T> = {
  latest?: { at: number; value: T }
  pending?: Promise<T>
  chat?: Promise<T>
}
type ModelReading = Reading<ModelInfo | null> & { session?: string }

/** The most messages that wait for one task. */
const HELD_MOST = 20
/** How long a task stays idle after its turn ends before what waits goes in (an agent can show idle for a moment between steps). */
const HELD_SETTLE_MS = 1_500
/** How long an interrupt waits for the agent to stop before it says it did not (Stop is asked, and an agent may take a moment to show it). */
const STOP_WAIT_MS = 8_000
/** How long a task's model and effort are taken as they were last read, in milliseconds. */
const MODEL_KEPT_MS = 3_000
const USAGE_FRESH_MS = 5_000
const CHAT_DETAILS_KEEP_MS = 120_000
const CHAT_DETAILS_WAIT_MS = 120
const TEMPORARY_USAGE: RunnerUsage = { kind: 'unavailable', reason: 'temporary' }

function waitForChatDetails<T>(reading: Promise<T>, fallback: T): Promise<T> {
  let timer: ReturnType<typeof setTimeout>
  const timeout = new Promise<T>(resolve => {
    timer = setTimeout(() => resolve(fallback), CHAT_DETAILS_WAIT_MS)
  })
  return Promise.race([reading, timeout]).finally(() => clearTimeout(timer))
}

const LOG_LIMIT = 400
const survivesQuit = ({ screen }: TaskHandle): boolean => !!screen && !screen.stopsOnQuit
const keyOf = (runner: RunnerKind, id: string): string => `${runner}:${id}`
const short = (value: string, longest = 90): string => {
  const line = value.replace(/\s+/g, ' ').trim()
  return line.length > longest ? `${line.slice(0, longest - 1)}…` : line
}
const firstSentence = (value: string): string => short(/^[^.!?\n]*[.!?]?/.exec(value.trim())?.[0] ?? value)
/** A task's name from the words it was given: their first line, cut short. */
const taskName = (words: string): string => short(words.split('\n').find((line) => line.trim()) ?? words, 80)
const baseName = (folder: string): string => folder.replace(/[\\/]+$/, '').split(/[\\/]/).pop() ?? ''

/** What a request asks, in one line. */
function requestLine(request: ViewRequest): string {
  if (request.kind === 'question') return `Asks: ${short(request.questions?.[0]?.text ?? '')}`
  if (request.kind === 'edit') return `Wants to change ${short(request.files?.join(', ') ?? 'a file', 70)}`
  return `Wants to run ${short(request.connector ?? request.command ?? '', 70)}`
}

/** Waiting for the person first, then what is working, then the rest, newest first. */
const rank = (task: TaskView): number => (task.state === 'waiting' ? 0 : task.state === 'working' ? 1 : 2)
const order = (a: TaskView, b: TaskView): number => rank(a) - rank(b) || b.updatedAt - a.updatedAt

export class RunnerHub {
  private readonly signins: RunnerSignins
  private draftTerminal?: { task?: TaskHandle; started?: Promise<TaskView> }
  private readonly usageReadings = new WeakMap<Backend, Map<string | undefined, Reading<RunnerUsage>>>()
  private readonly limitReadings = new WeakMap<Backend, UsageWindow[]>()
  private readonly measuredLimits = new WeakMap<Backend, number>()
  private readonly leases = new Map<string, { id: string; version: string; timer: NodeJS.Timeout }>()
  private readonly checkingLimits = new WeakSet<Backend>()
  private readonly limitTimer?: NodeJS.Timeout
  private readonly owned = new Map<string, Owned>()
  private readonly background = new Set<string>()
  private readonly resuming = new Map<string, Promise<TaskView>>()
  private readonly reviewingAccounts = new Set<string>()
  private readonly panes = new ShellPanes(key => {
    this.terminalLeases.delete(key)
    this.fresh()
  })
  private readonly terminalLeases = new Map<string, symbol>()
  private readonly terminalReaders = new WeakMap<TerminalSide, string>()
  private readonly historyReads = new WeakMap<Backend, Map<string, Promise<TaskHistory | null>>>()
  /** The model and effort each task was last read with, and when (see `model`). */
  private readonly models = new Map<string, ModelReading>()
  private cache: { at: number; infos: TaskInfo[] } | null = null
  private found: { at: number; status: RunnerStatus[] } | null = null
  private timer: NodeJS.Timeout | null = null
  private nextLog = 1
  private loginsInFlight = 0
  private starts = new Set<{agent:string}>()
  private preparingUpgrade = false
  private switching?: string
  private disposed = false
  private disposing: Promise<void> | null = null
  private readonly cacheMs: number
  /** The look for the agents under way, and the listing of their tasks under way, each with the generation it began in. */
  private looking: { generation: number; promise: Promise<RunnerStatus[]> } | null = null
  private listing: { generation: number; promise: Promise<TaskInfo[]> } | null = null
  private agentsGeneration = 0
  private listGeneration = 0

  constructor(private readonly options: HubOptions) {
    for (const record of options.records?.all() ?? [])
      if (record.background === true) this.background.add(keyOf(record.runner,record.id))
    this.signins = new RunnerSignins((backend, prior) => {
      const previous = this.limitReadings.has(backend)
      this.limitReadings.delete(backend)
      this.measuredLimits.delete(backend)
      this.usageReadings.delete(backend)
      if (previous) this.options.limitsChanged?.(backend.runner, [])
      const login = this.signins.login(backend)
      for (const owned of this.owned.values()) {
        if (owned.handle.runner !== backend.runner) continue
        if (this.signins.status(owned.key, backend).accountChanged) {
          this.endLease(owned.key)
          if (profileAgent(backend.runner) === 'codex') {
            this.terminalLeases.delete(owned.key)
            if (owned.handle.yolo?.enabled) owned.handle.setYolo?.()
            if (owned.held?.length) {
              owned.heldPaused = true
              owned.heldNote = 'The sign-in changed. Review the queue before sending.'
            }
          }
          continue
        }
        // An agent can also finish sign-in in its own terminal. Only release an
        // idle failed turn after observing the original account or a first
        // sign-in on that profile. Never replay the message.
        if ((!backend.codexLogin && !backend.claudeLogin) || !login?.tag || this.disposed || !this.options.backends.includes(backend) ||
            (prior?.state !== 'signed-out' && !this.signins.origin(owned.key)) ||
            owned.handle.state !== 'idle' || owned.crash || !owned.fault || !isSignedOut(owned.fault)) continue
        this.signins.bind(owned.key, login)
        owned.fault = owned.problem = undefined
        this.log(owned, 'note', `Signed in to ${this.nameOf(backend.runner)}. Review your last message before sending it again.`)
      }
      this.fresh()
    }, options.accounts)
    this.cacheMs = options.cacheMs ?? 4_000
    if (options.limitsChanged) {
      void this.refreshLimits()
      this.limitTimer = setInterval(() => void this.refreshLimits(), 3 * 60_000)
      this.limitTimer.unref()
    }
  }

  /**
   * Which agents are on this computer. Looking runs each agent's program (`hermes --version` alone takes a second), so once
   * Togle has looked, the last answer is given at once, and one older than 20 seconds is looked for again behind it: the
   * window is told when that changes anything.
   */
  async status(): Promise<RunnerStatus[]> {
    const found = this.found
    const rows = found?.status ?? await this.lookForAgents()
    if (found && Date.now() - found.at >= (this.options.statusMs ?? 20_000)) void this.lookForAgents().catch(() => undefined)
    return rows.map(row => {
      const backend = this.options.backends.find(b => b.runner === row.runner)
      const login = backend && this.signins.login(backend)
      return login ? { ...row, login } : row
    })
  }

  currentLogin(runner: string) {
    const backend = this.options.backends.find(b => b.runner === runner)
    return backend && this.signins.login(backend)
  }

  async readAccount(runner: string, fresh = false) {
    return this.signins.read(this.backend(runner), fresh)
  }

  // A provider may acknowledge approval just before its account becomes
  // visible. Keep the confirmation tied to the same registered backend.
  private async confirmLogin(backend: Backend, signal: AbortSignal): Promise<boolean> {
    const active = () => !signal.aborted && !this.disposed && this.options.backends.includes(backend)
    for (const wait of [0, 250, 750, 1500]) {
      if (wait) await delay(wait, undefined, { signal }).catch(() => undefined)
      if (!active()) return false
      if ((await this.signins.read(backend, true)).tag) return active()
    }
    return false
  }

  async claudeLogin(runner: string, signal: AbortSignal) {
    this.availableDuringUpgrade(runner)
    const backend = this.backend(runner)
    const active = () => !signal.aborted && !this.disposed && this.options.backends.includes(backend)
    if (!active() || profileAgent(runner) !== 'claude' || !backend.claudeLogin || !backend.account)
      throw new Error('Claude Code sign-in is unavailable for this profile.')
    this.loginsInFlight++
    try {
      const login = await backend.claudeLogin(signal)
      return {
        ...login,
        completed: login.completed.then(ok => ok && this.confirmLogin(backend, signal))
          .finally(() => { this.loginsInFlight-- })
      }
    } catch {
      this.loginsInFlight--
      if (active()) await this.signins.read(backend, true)
      throw new Error('Could not open Claude Code sign-in.')
    }
  }

  private availableDuringUpgrade(runner: string) {
    if (this.switching && this.switching === profileAgent(runner)) throw new Error('This agent is updating. Try again in a moment.')
  }

  async upgradeAgent(plan: AgentUpgrade, programs: AgentPrograms, signal?: AbortSignal, allowed: () => boolean = () => true) {
    const {agent} = plan
    const backend = this.backend(agent)
    if (!backend.upgrade || !setupAgent(agent) || this.preparingUpgrade) throw new Error(upgradeBusy)
    const affected = (runner:string) => runner === agent || plan.kind === 'install' && profileAgent(runner) === agent
    const check = () => {
      if (this.disposed || signal?.aborted || !allowed() || !this.options.backends.includes(backend)) throw new Error(upgradeChanged)
      if (this.loginsInFlight || [...this.starts].some(s=>affected(s.agent)) ||
        this.options.backends.some(b=>affected(b.runner) && !this.canRemoveProfile(b.runner)))
        throw new Error(upgradeBusy)
    }
    const current = async () => {
      check()
      const found = await backend.detect()
      check()
      if (!found.command || !sameUpgrade(plan,upgradeFor(agent,found))) throw new Error(upgradeChanged)
      return found.command
    }
    this.preparingUpgrade = true
    let stage: Awaited<ReturnType<AgentPrograms['stage']>> | undefined
    let activated = false
    try {
      let program = await current()
      // Leave the agent usable during a large download. Revalidate both
      // the grant and all active turns immediately before switching.
      if (plan.kind === 'install') {
        stage = await programs.stage(plan,signal)
        await current()
        program = stage.file
      }
      check()
      this.switching = agent
      await backend.upgrade(plan,program,check)
      check()
      if (stage) await stage.publish(check)
      activated = true
      if (stage && agent === 'codex') {
        // An isolated profile owns its stdio process. Let go of idle handles
        // so the next reply reopens the saved thread on the updated binary.
        for (const {key,handle} of [...this.owned.values()])
          if (isProfile(handle.runner) && affected(handle.runner)) await this.close(key)
      }
      for (const item of this.options.backends) if (affected(item.runner)) item.resetProgram?.()
    } catch (error) {
      if (error instanceof Error && [upgradeBusy,upgradeChanged].includes(error.message)) throw error
      throw new Error(upgradeFailed)
    } finally {
      this.switching = undefined
      this.preparingUpgrade = false
      if (stage && !activated) await stage.discard().catch(() => undefined)
      if (!this.disposed) await this.rescanAgents().catch(() => undefined)
    }
  }

  async rescanAgents(): Promise<RunnerStatus[]> {
    this.agentsChanged()
    const rows = await this.status()
    this.fresh()
    return rows
  }

  async codexLogin(runner: string, signal: AbortSignal, method: 'browser' | 'device' = 'device') {
    this.availableDuringUpgrade(runner)
    const backend = this.backend(runner)
    if (this.disposed || profileAgent(runner) !== 'codex' || !backend.codexLogin || !backend.account || signal.aborted)
      throw new Error('Codex sign-in is unavailable for this profile.')
    this.loginsInFlight++
    const login = await Promise.resolve().then(() => backend.codexLogin!(signal, method)).catch(async error => {
      this.loginsInFlight--
      // A terminal login may have finished since the last offer was sent.
      if (!signal.aborted && !this.disposed) await this.signins.read(backend, true)
      throw error
    })
    return {
      ...login,
      completed: login.completed.then(ok => ok && this.confirmLogin(backend, signal))
        .finally(() => { this.loginsInFlight-- })
    }
  }

  async checkSessionAccount(key: string, expected?: string): Promise<void> {
    const owned = this.owned.get(key)
    const backend = this.backend(owned?.handle.runner ?? key.split(':')[0])
    const origin = this.signins.origin(key)
    if (expected && origin && expected !== origin) throw new Error(changedLogin)
    if (expected || origin) await this.signins.check(backend, origin ?? expected, owned?.handle.folder)
  }

  /** Only the host's own window can ask to share one inactive conversation
   * with a different ChatGPT sign-in. Never start a turn or replay a draft. */
  async continueCodexSession(key: string, expected: string, confirm: (title: string, account: string) => Promise<boolean>): Promise<boolean> {
    const runner = key.split(':')[0]
    this.availableDuringUpgrade(runner)
    const backend = this.backend(runner)
    const previous = this.signins.origin(key)
    if (this.disposed || profileAgent(runner) !== 'codex' || !backend.codexAccountLabel ||
        !previous || !expected || previous === expected || this.reviewingAccounts.has(key) || this.resuming.has(key))
      throw new Error(changedLogin)
    this.reviewingAccounts.add(key)
    try {
      await this.signins.check(backend, expected)
      const account = await backend.codexAccountLabel(expected)
      const original = this.owned.get(key)
      const task = this.managedView(key) ?? (await this.detail(key, 'report')).task
      const problem = codexSwitchProblem(task)
      if (problem) throw new Error(problem)
      const check = (owned = original) => {
        const current = this.managedView(key)
        if (this.disposed || !this.options.backends.includes(backend) || this.signins.origin(key) !== previous ||
            this.signins.login(backend)?.tag !== expected || this.owned.get(key) !== owned || this.terminalLeases.has(key) ||
            current && (codexSwitchProblem(current) || current.folder !== task.folder || current.id !== task.id ||
              original && current.updatedAt !== task.updatedAt)) throw new Error(changedLogin)
      }
      check()
      const title = short(task.title, 120).replace(/[\x00-\x1f\x7f\u202a-\u202e\u2066-\u2069]/g, '')
      if (!await confirm(title, account || 'the current ChatGPT account in ' + this.nameOf(runner))) return false
      await this.signins.check(backend, expected, task.folder)
      check()
      let owned = original
      if (!owned) {
        // Codex revalidates the saved thread's folder, revision and inactivity
        // on the actual turn server before resuming it without terminal input.
        const handle = await backend.resume(task.id, { folder: task.folder, asks: true,
          codexSwitch: { login: expected, updatedAt: task.updatedAt }, checkAccess: check })
        if (!handle.id || keyOf(handle.runner, handle.id) !== key) throw new Error(changedLogin)
        owned = await this.adopt(handle)
        await this.signins.check(backend, expected, task.folder)
        check(owned)
      }
      await this.signins.replace(key, previous, expected)
      if (owned.handle.yolo?.enabled) owned.handle.setYolo?.()
      if (owned.fault && isSignedOut(owned.fault) && !owned.crash) owned.fault = owned.problem = undefined
      this.log(owned, 'note', 'You switched the ChatGPT account for this conversation. No message was sent.')
      return true
    } finally {
      this.reviewingAccounts.delete(key)
      this.fresh()
    }
  }

  private accountStatus(key: string, runner: string) {
    return this.signins.status(key, this.options.backends.find(b => b.runner === runner))
  }

  /** Stop an existing terminal or approval from bypassing the account
   * decision. The signed-out local Codex screen still needs to accept /login. */
  private codexLocked(key: string, localTerminal = false): boolean {
    const runner = key.split(':')[0]
    if (profileAgent(runner) !== 'codex') return false
    if (this.reviewingAccounts.has(key)) return true
    const origin = this.signins.origin(key)
    if (!origin) return false
    const login = this.currentLogin(runner)
    return !(localTerminal && login?.state === 'signed-out') && login?.tag !== origin
  }

  /** One look at a time. A look begun before the agents Togle works with changed does not keep what it found. */
  private lookForAgents(): Promise<RunnerStatus[]> {
    if (this.looking?.generation === this.agentsGeneration) return this.looking.promise
    const generation = this.agentsGeneration
    const detect = (): Promise<RunnerStatus[]> =>
      Promise.all(
        this.options.backends.map(async (backend): Promise<RunnerStatus> => {
          const detected: Detected = await backend.detect().catch(() => ({ installed: false }))
          const upgrade = backend.upgrade && setupAgent(backend.runner) ? upgradeFor(backend.runner,detected) : undefined
          return { runner: backend.runner, name: this.nameOf(backend.runner), installed: detected.installed, ...(upgrade ? {upgrade} : {}), ...(detected.version ? { version: detected.version } : {}), ...(isProfile(backend.runner) ? { profile: backend.profile } : backend.runner in KNOWN_AGENTS ? {} : { added: true }) }
        })
      )
    const promise = (async (): Promise<RunnerStatus[]> => {
      let status = await detect()
      // One not found may have been installed after Togle started, or where only a terminal looks: look again once more is known.
      if (status.some((item) => !item.installed) && (await this.options.widenPath?.().catch(() => false))) status = await detect()
      if (generation === this.agentsGeneration && !this.disposed) {
        const before = this.found?.status
        this.found = { at: Date.now(), status }
        if (before && JSON.stringify(before) !== JSON.stringify(status)) this.fresh()
      }
      return status
    })()
    const look = { generation, promise }
    this.looking = look
    void promise.finally(() => { if (this.looking === look) this.looking = null }).catch(() => undefined)
    return promise
  }

  /** The agents Togle works with changed: what was found of them is looked for again, and a look under way is not kept. */
  private agentsChanged(): void {
    this.found = null
    this.agentsGeneration++
  }

  async usage(runner: string, sessionId?: string, view?: 'chat'): Promise<RunnerUsage> {
    const backend = this.options.backends.find(agent => agent.runner === runner)
    if (!backend?.usage) return { kind: 'unavailable', reason: 'unsupported' }
    let readings = this.usageReadings.get(backend)
    if (!readings) this.usageReadings.set(backend, readings = new Map())
    const now = Date.now()
    for (const [key, entry] of readings)
      if (!entry.pending && entry.latest && now - entry.latest.at >= CHAT_DETAILS_KEEP_MS) readings.delete(key)
    const entry: Reading<RunnerUsage> = readings.get(sessionId) ?? {}
    const latest = entry.latest
    if (latest && now - latest.at < USAGE_FRESH_MS) return latest.value
    if (!entry.pending) {
      entry.pending = backend.usage(sessionId).catch(() => TEMPORARY_USAGE).then(value => {
        entry.latest = { at: Date.now(), value }
        entry.pending = undefined
        entry.chat = undefined
        return value
      })
      readings.set(sessionId, entry)
    }
    if (view !== 'chat' || sessionId === undefined) return entry.pending
    // Share the reading with the usage panels and let Chat load while a slow measurement finishes.
    if (latest && now - latest.at < CHAT_DETAILS_KEEP_MS) return latest.value
    return entry.chat ??= waitForChatDetails(entry.pending, TEMPORARY_USAGE)
  }

  limits(runner: string): UsageWindow[] {
    const backend = this.options.backends.find(agent => agent.runner === runner)
    return backend && this.limitReadings.get(backend) || []
  }

  limitsAt(runner: string): number | undefined {
    const backend = this.options.backends.find(agent => agent.runner === runner)
    return backend && this.measuredLimits.get(backend)
  }

  private async refreshLimits(): Promise<void> {
    if (this.disposed || !this.options.backends.some(agent => agent.limits)) return
    const installed = await this.lookForAgents().catch(() => [])
    if (this.disposed) return
    await Promise.all(installed.filter(agent => agent.installed).map(async agent => {
      const backend = this.options.backends.find(item => item.runner === agent.runner)
      if (!backend?.limits || this.checkingLimits.has(backend)) return
      this.checkingLimits.add(backend)
      try {
        const identity = backend.account && await this.signins.read(backend)
        const windows = await backend.limits()
        if (identity && this.signins.login(backend)?.tag !== identity.tag) return
        if (this.disposed || !this.options.backends.includes(backend)) return
        if (windows.length) this.measuredLimits.set(backend, Date.now())
        if (JSON.stringify(windows) === JSON.stringify(this.limitReadings.get(backend))) return
        this.limitReadings.set(backend, windows)
        this.options.limitsChanged?.(agent.runner, windows)
      } catch { /* Keep the previous limits if the provider cannot be reached. */ }
      finally { this.checkingLimits.delete(backend) }
    }))
  }

  async list(view?: 'managed' | 'geni'): Promise<TaskView[]> {
    if (view === 'managed') {
      const managed = [...this.owned.values()]
      // The host already knows where these sessions run. Only a missing folder needs the agent's saved listing.
      if (managed.every(task => task.handle.folder)) return managed.map(task => this.viewOfOwned(task, undefined)).sort(order)
    }
    const tasks = this.viewsOf(await this.infos(), view === 'geni')
    return view === 'managed' ? tasks.filter(task => task.mine) : tasks
  }

  /** The tasks as the window shows them: what the agents list, with the tasks Togle runs over them. */
  private viewsOf(infos: TaskInfo[], passive = false): TaskView[] {
    const views = new Map<string, TaskView>()
    for (const info of infos) views.set(keyOf(info.runner, info.id), this.viewOfInfo(info))
    for (const owned of this.owned.values()) views.set(owned.key, this.viewOfOwned(owned, views.get(owned.key)))
    const listed: TaskView[] = [...views.values()].map((view) => ({ ...view, agent: this.nameOf(view.runner), ...(this.options.fresh?.has(view.key) ? { fresh: true } : {}), ...(this.outsideProject(view.folder) ? { outsideProject: true } : {}) }))
    const subjects = this.options.subjects
    if (subjects) {
      // What was asked first in each task, as its agent's list tells it, or as Togle's own log of a task it runs has it.
      const asked = new Map<string, string>()
      for (const info of infos) if (info.asked) asked.set(keyOf(info.runner, info.id), info.asked)
      for (const owned of this.owned.values()) {
        const first = owned.log.find((entry) => entry.kind === 'you')?.text
        const line = first ? askedLine(first, this.titleOf(owned.key, owned.handle.title)) : undefined
        if (line) asked.set(owned.key, line)
      }
      // A scheduled job is its own row in Scheduled: it is not sorted.
      const sorting: SortTask[] = []
      for (const view of listed) {
        if (view.schedule) continue
        const place = ownGroupOf(view, process.platform)
        const words = asked.get(view.key)
        sorting.push({ key: view.key, name: view.title, ...(words ? { asked: words } : {}), place, where: placeWords(place, projectFolderOf(view.folder)) })
        const subject = subjects.of(view.key, place)
        if (subject) view.subject = subject
      }
      if (!passive) subjects.notice(sorting)
    }
    return listed.sort(order)
  }

  /** Whether a folder is no project: none at all, or the person's home folder, where an agent works that is not on any project. */
  private outsideProject(folder: string): boolean {
    const clean = (place: string): string => {
      const trimmed = place.trim().replace(/[\\/]+$/, '')
      return process.platform === 'win32' ? trimmed.toLowerCase() : trimmed
    }
    return !folder.trim() || clean(folder) === clean(this.options.home ?? homedir())
  }

  /** An agent's name as the person reads it. */
  nameOf(runner: RunnerKind): string {
    const name = this.options.backends.find((backend) => backend.runner === runner)?.name ?? KNOWN_AGENTS[runner] ?? runner
    const label = this.options.defaultName?.(runner)
    return label ? name + ' · ' + label : name
  }

  /** Whether Togle works with this agent. */
  has(runner: RunnerKind): boolean {
    return this.options.backends.some((backend) => backend.runner === runner)
  }

  /** The ways to sign in to an agent that refused to start a task until the person does (none for an agent that did not ask). */
  signInChoices(runner: RunnerKind): SignInChoice[] {
    return this.options.backends.find((backend) => backend.runner === runner)?.signInChoices?.() ?? []
  }

  /** Signs in to an agent the way it offered (one of `signInChoices`): the agent does it, and this answers when it is done. */
  async signIn(runner: RunnerKind, methodId: string): Promise<void> {
    const backend = this.backend(runner)
    if (!backend.signIn) throw new Error(`${this.nameOf(runner)} has no sign-in to do here.`)
    await backend.signIn(methodId)
  }

  /**
   * An agent the person added, or one they took off Togle's lists and added back: Togle works with it from now on. With
   * `restore`, the tasks of the agent that went on meanwhile are Togle's own again.
   */
  addBackend(backend: Backend, restore = false): void {
    if (this.disposed || this.has(backend.runner)) return
    this.options.backends.push(backend)
    this.agentsChanged()
    this.fresh()
    if (restore) void this.restoreOf(backend)
    if (backend.account && this.options.limitsChanged) void this.refreshLimits()
  }

  canRemoveProfile(id: string): boolean {
    return !this.draftTerminal && ![...this.resuming.keys(), ...this.reviewingAccounts, ...this.terminalLeases.keys()].some(key => key.startsWith(id + ':')) &&
      [...this.owned.values()].every(({ handle, running, held }) => handle.runner !== id ||
        !this.panes.has(handle) && handle.state !== 'working' && handle.state !== 'waiting' && !handle.pending.length && !running && !held?.length)
  }

  /**
   * An agent the person removed: its program is closed. An agent Togle finds by itself stays installed and its tasks go on in it, so
   * the tasks of it that Togle runs are let go of, with only their screens closed, and are off the list. A task of an agent the person
   * added ends with it, and stays in the list as stopped.
   */
  async removeBackend(runner: RunnerKind): Promise<void> {
    const at = this.options.backends.findIndex((backend) => backend.runner === runner)
    if (at < 0) return
    const [backend] = this.options.backends.splice(at, 1)
    this.agentsChanged()
    for (const [key, owned] of [...this.owned]) {
      if (owned.handle.runner !== runner || !(profileAgent(runner) in KNOWN_AGENTS)) continue
      this.owned.delete(key)
      await this.panes.release(owned.handle)
      owned.off()
      await owned.handle.close().catch(() => undefined)
    }
    await backend.close().catch(() => undefined)
    this.fresh()
  }

  /**
   * A task, with Togle's own log of it. The window takes the task from the list and asks this for the log when a task is
   * picked, so the list read last serves here however old it is: the agents are not asked again (which can take seconds) for
   * a log Togle has.
   */
  /** Synchronous snapshot at a reviewed action's last permission check. */
  managedView(key: string): TaskView | undefined {
    const owned = this.owned.get(key)
    if (!owned) return
    const info = this.cache?.infos.find(row => keyOf(row.runner, row.id) === key)
    const view = this.viewOfOwned(owned, info && this.viewOfInfo(info))
    return { ...view, agent: this.nameOf(view.runner), outsideProject: this.outsideProject(view.folder) }
  }

  /** A duplicate needs a single known opening instruction. A restored session,
   * a queued follow-up or a partially observed conversation is inconclusive. */
  workIdentity(key: string): { instruction: string; progress: boolean } | undefined {
    const owned = this.owned.get(key)
    if (!owned?.initial || owned.held?.length || owned.initial !== owned.log[0] ||
        owned.log.some(row => row.kind === 'you' && row !== owned.initial)) return
    const words = owned.initial.text.trim()
    if (words.length < 24 || words.startsWith('/') || owned.handle.terminal && !owned.handle.screen) return
    return { instruction: createHash('sha256').update(words).digest('hex'),
      progress: owned.log.some(row => row.kind === 'agent' || row.kind === 'files' || row.kind === 'command' && row.status !== 'running') }
  }

  /** Snapshot only. Reading status must never send a turn or start a title/sort job. */
  activity(key: string): readonly LogEntry[] {
    return this.owned.get(key)?.log ?? []
  }

  async detail(key: string, view?: 'report'): Promise<TaskDetail> {
    const owned = this.owned.get(key)
    const task = view === 'report' && owned?.handle.folder ? this.viewOfOwned(owned, undefined)
      : this.viewsOf(this.cache?.infos ?? (await this.infos()), view === 'report').find((view) => view.key === key)
    if (!task) throw new Error('That task is gone.')
    const current = this.owned.get(key)
    const progress = hasActiveTurn(task) && current?.progress
    return { task, log: [...(current?.log ?? [])], ...(progress ? { progress } : {}) }
  }

  async start(request: StartRequest, checkAccess?: () => void, review?: StartOptions['review']): Promise<TaskView> {
    this.availableDuringUpgrade(request.runner)
    const active = {agent:request.runner}
    this.starts.add(active)
    try { return await this.startReadyAgent(request,checkAccess,review) }
    finally { this.starts.delete(active) }
  }

  private async startReadyAgent(request: StartRequest, checkAccess?: () => void, review?: StartOptions['review']): Promise<TaskView> {
    const backend = this.backend(request.runner)
    const prompt = request.prompt.trim()
    if (!prompt) throw new Error('Say what the task is.')
    const folder = await fs.stat(request.folder).catch(() => null)
    if (!folder?.isDirectory()) throw new Error('That folder is not there.')
    // Named by the person's words (their first line), never by an agent's stand-in like "Codex task" or by what is added
    // after the words (where a saved call is).
    const title = request.title?.trim().slice(0, 120) || taskName(prompt)
    // A task of an agent that has its own screen follows the person's own settings there, as in their terminal; any other
    // task started here asks before every command and every edit.
    // A task asks every time unless its agent's screen follows the person's own settings; a request can only make it stricter.
    checkAccess?.()
    const login = backend.account || request.expectedLogin !== undefined ?
      await this.signins.check(backend, request.expectedLogin, request.folder) : undefined
    checkAccess?.()
    const handle = await backend.start({ folder: request.folder, prompt, title, asks: request.asks === true || !backend.screens,
      ...(checkAccess ? { checkAccess } : {}), ...(review ? { review } : {}) })
    const owned = await this.adopt(handle, prompt, request.background)
    this.signins.bind(owned.key, login)
    this.options.titles?.set(owned.key, title)
    this.fresh()
    const view = this.viewOfOwned(owned, undefined)
    this.options.started?.(view, request, !!checkAccess, !!review)
    return view
  }

  async openHermesSetup(output: Parameters<NonNullable<Backend['setupHermes']>>[0]): Promise<string> {
    const backend = this.backend('hermes')
    if (!backend.setupHermes || this.disposed || this.draftTerminal) throw new Error('Hermes setup is unavailable.')
    const pending: NonNullable<RunnerHub['draftTerminal']> = {}
    this.draftTerminal = pending
    try {
      const task = await backend.setupHermes(output)
      if (!task.id || !task.terminal || this.disposed || this.draftTerminal !== pending) {
        await task.close()
        throw new Error('Hermes setup was closed.')
      }
      pending.task = task
      return keyOf(task.runner, task.id)
    } catch (error) {
      if (this.draftTerminal === pending) this.draftTerminal = undefined
      throw error
    }
  }

  async remoteHermesSetup(checkAccess: () => void): Promise<HostedTerminal> {
    const backend = this.backend('hermes')
    if (!backend.setupHermes || this.disposed) throw new Error('Hermes setup is unavailable.')
    const task = await backend.setupHermes(() => {}, checkAccess)
    return this.hostSetupTerminal(task)
  }

  async reviewClaudeFolder(request: StartRequest, output?: Parameters<NonNullable<Backend['reviewFolder']>>[1]): Promise<string> {
    if (profileAgent(request.runner) !== 'claude' || !this.backend(request.runner).reviewFolder || this.disposed || this.draftTerminal) throw new Error('The folder review is unavailable.')
    const pending: NonNullable<RunnerHub['draftTerminal']> = {}
    let opened!: (key: string) => void
    let failed!: (error: unknown) => void
    const ready = new Promise<string>((resolve, reject) => { opened = resolve; failed = reject })
    this.draftTerminal = pending
    pending.started = this.start(request, undefined, { output, opened: task => {
      if (!task.id || this.disposed || this.draftTerminal !== pending) throw new Error('The folder review was closed.')
      pending.task = task
      opened(keyOf(task.runner, task.id))
    } })
    void pending.started.catch(error => {
      failed(error)
      if (!pending.task && this.draftTerminal === pending) this.draftTerminal = undefined
    })
    return ready
  }

  async reviewedClaudeStart(key: string): Promise<TaskView> {
    const review = this.draftTerminal
    if (!review?.task?.id || keyOf(review.task.runner, review.task.id) !== key || !review.started) throw new Error('The folder review was closed.')
    try {
      return await review.started
    } finally {
      if (this.draftTerminal === review) this.draftTerminal = undefined
    }
  }

  async closeDraftTerminal(key?: string): Promise<void> {
    const task = this.draftTerminal?.task
    if (key && (!task?.id || keyOf(task.runner, task.id) !== key)) return
    this.draftTerminal = undefined
    await task?.close()
  }

  async reviewRemoteClaudeFolder(folder: string, checkAccess: () => void, runner = 'claude'): Promise<HostedTerminal> {
    if (profileAgent(runner) !== 'claude') throw new Error('Choose a Claude profile.')
    const backend = this.backend(runner)
    if (!backend.reviewFolder || this.disposed) throw new Error('The folder review is unavailable.')
    const task = await backend.reviewFolder(folder, undefined, checkAccess)
    return this.hostSetupTerminal(task)
  }

  private async hostSetupTerminal(task: TaskHandle): Promise<HostedTerminal> {
    const terminal = task.terminal
    if (!terminal || this.disposed) {
      await task.close()
      throw new Error('The setup terminal is unavailable.')
    }
    let closed = false
    this.loginsInFlight++
    return {
      active: () => !this.disposed && task.terminal === terminal && task.state !== 'stopped' && task.state !== 'failed',
      read: () => terminal.read(),
      ...(terminal.snapshot ? { snapshot: () => terminal.snapshot!() } : {}),
      ...(terminal.onOutput ? { onOutput: listener => terminal.onOutput!(listener) } : {}),
      write: data => terminal.write(data),
      resize: (cols, rows) => terminal.resize(cols, rows),
      close: () => {
        if (closed) return
        closed = true
        void task.close().catch(() => undefined).finally(() => { this.loginsInFlight-- })
      }
    }
  }

  /**
   * Picks up a task that was started earlier, so it can be answered here. For an agent with its own screen (Claude Code),
   * that is its screen, opened here: a task in the background is opened by the id the agent gave it, and a session that is
   * not in the background yet goes there, with `flags` (the ones its program was started with). For any other agent, a
   * conversation Togle shows, which asks before every command.
   */
  async open(key: string, flags: string[] = []): Promise<TaskView> {
    this.availableDuringUpgrade(key.split(':')[0])
    if (this.reviewingAccounts.has(key)) throw new Error(changedLogin)
    const known = this.owned.get(key)
    if (known) {
      if (this.codexLocked(key, true)) throw new Error(changedLogin)
      // A task in the background whose screen is closed: opening it opens the screen.
      await known.handle.screen?.show()
      this.fresh()
      return this.viewOfOwned(known, undefined)
    }
    const underway = this.resuming.get(key)
    if (underway) return underway
    const resumed = this.resumeTask(key, flags)
    this.resuming.set(key, resumed)
    try { return await resumed } finally { this.resuming.delete(key) }
  }

  private async resumeTask(key: string, flags: string[]): Promise<TaskView> {
    const info = (await this.infos()).find((task) => keyOf(task.runner, task.id) === key)
    if (!info) throw new Error('That task is gone.')
    const backend = this.backend(info.runner)
    const login = backend.account && await this.signins.check(backend, this.signins.origin(key), info.folder)
    const handle = await backend.resume(info.id, backend.screens ? { folder: info.folder, ...(info.job ? { job: info.job } : {}), ...(flags.length ? { flags } : {}) } : { asks: true, folder: info.folder })
    const owned = await this.adopt(handle)
    this.signins.bind(owned.key, login)
    this.fresh()
    return this.viewOfOwned(owned, this.viewOfInfo(info))
  }

  /**
   * Closes the screen of a task in the background here, and says how to open it in a terminal of the person's own. The
   * task goes on: a conversation has one screen at a time, and the next one to open it takes it.
   */
  async handBack(key: string): Promise<{ command: string; folder: string; held?: string }> {
    if (this.codexLocked(key)) throw new Error(changedLogin)
    const owned = this.mine(key)
    const screen = owned.handle.screen
    if (!screen) throw new Error('Only a task that is the agent’s own screen can be handed back.')
    owned.handle.setYolo?.()
    this.terminalLeases.delete(key)
    const command = this.backend(owned.handle.runner).profileCommand?.(screen.line) ?? screen.line
    const folder = owned.handle.folder
    await screen.hide()
    // The screen is the person's now: what waited to go in from Chat does not go in behind them. Its words come back to them.
    const held = this.dropHeld(owned)
    this.fresh()
    return { command, folder, ...(held.length ? { held: held.join('\n\n') } : {}) }
  }

  /** A picture in a task's conversation, by the key it came with, as its agent's record keeps it; null when it is no longer kept. */
  async picture(key: string, picture: string): Promise<{ type: string; data: string } | null> {
    const kept = await this.recordOf(key)
    return (kept && (await kept.backend.picture?.(kept.id, picture).catch(() => null))) ?? null
  }

  /**
   * Takes a task over from the program that runs it in a terminal: that program is ended (the conversation is kept) and the
   * same conversation goes on in the background, with its screen here: the same screen the person had. Only for Claude
   * Code, and only for the program that was listed for it.
   */
  async takeOver(key: string): Promise<TaskView> {
    this.forgetList()
    const info = (await this.infos()).find((task) => keyOf(task.runner, task.id) === key)
    if (!info) throw new Error('That task is gone.')
    if (this.owned.has(key) || !info.pid) return this.open(key)
    if (profileAgent(info.runner) !== 'claude') throw new Error(`${this.nameOf(info.runner)} tasks cannot be taken over.`)
    // Before anything is ended: a program the person is using is not ended for a screen that cannot open.
    await this.checkSessionAccount(key)
    const problem = await this.backend(info.runner).screenProblem?.(info.id)
    if (problem) throw new Error(problem)
    const program = (await listProcesses()).find((proc) => proc.pid === info.pid)
    if (!program || !/claude/i.test(program.command)) throw new Error('That program is not Claude Code any more, so it was left alone.')
    // The conversation goes on the way the person started it: its model, effort and permission mode.
    const flags = carriedFlags(program.command)
    await endTree(info.pid)
    for (let waited = 0; waited < 5_000; waited += 200) {
      if (!(await listProcesses()).some((proc) => proc.pid === info.pid)) break
      await new Promise((resolve) => setTimeout(resolve, 200))
    }
    this.forgetList()
    try {
      return await this.open(key, flags)
    } catch (error) {
      // The person's own program is ended by now, and the conversation is saved: how to go on is told with what went wrong.
      throw new Error(`${(error as Error).message} The conversation is saved: go on in your terminal with claude --resume ${info.id}`, { cause: error })
    }
  }

  handoffOffer(task: TaskView, chatOnly: boolean) {
    const backend = this.options.backends.find(row => row.runner === task.runner)
    if (!backend?.handoffOffer) return
    if (profileAgent(task.runner) === 'codex' && (!canReopenChat(task) || taskHandoffProblem(task))) return
    return backend.handoffOffer(task, chatOnly, this.signins.login(backend)?.tag)
  }

  async takeOverFromDevice(task: TaskView, token: string, allowed: () => boolean, chatOnly = false): Promise<void> {
    const { key } = task
    if (this.owned.has(key) || this.resuming.has(key) || this.reviewingAccounts.has(key)) throw new Error('This session is already being opened in Togle.')
    const backend = this.backend(task.runner)
    const takeOver = backend.takeOverSession
    if (!takeOver) throw new Error('This agent cannot be taken over from another device.')
    const resumed = (async () => {
      const login = backend.account && await this.signins.check(backend, this.signins.origin(key) ?? task.origin, task.folder)
      if (!allowed()) throw new Error('Sharing access changed.')
      const handle = await takeOver.call(backend, task, token, allowed, chatOnly, login?.tag)
      const owned = await this.adopt(handle)
      this.signins.bind(owned.key, login)
      this.fresh()
      return this.viewOfOwned(owned, task)
    })()
    this.resuming.set(key, resumed)
    try { await resumed } finally { this.resuming.delete(key) }
  }

  /** Explicitly give work to an existing conversation, using the same delivery and queue as a reply in Chat. */
  async giveToTask(key: string, text: string): Promise<void> {
    if (!text.trim()) throw new Error('Say what to send.')
    const owned = this.owned.get(key)
    if (!owned) this.forgetList()
    const task = owned ? this.viewOfOwned(owned, undefined) : (await this.list()).find(view => view.key === key)
    if (!task) throw new Error('That task is gone.')
    const problem = taskHandoffProblem(task)
    if (problem) throw new Error(problem)
    if (!task.mine) {
      const resumed = await this.open(key)
      const resumeProblem = taskHandoffProblem(resumed)
      if (resumeProblem) throw new Error(resumeProblem)
    }
    await this.sendOrHold(key, text)
  }

  async send(key: string, text: string): Promise<void> {
    const owned = this.mine(key)
    this.availableDuringUpgrade(owned.handle.runner)
    const message = text.trim()
    if (!message) return
    if (this.signins.origin(key)) {
      await this.checkSessionAccount(key)
      if (this.mine(key) !== owned || this.codexLocked(key)) throw new Error(changedLogin)
    }
    this.availableDuringUpgrade(owned.handle.runner)
    this.terminalLeases.delete(key)
    const replies = profileAgent(owned.handle.runner) === 'codex' ? codexQuestionReplies(message) : null
    const said = this.log(owned, 'you', replies ? replies.map(reply => withQuote(reply.question, reply.answer)).join('\n\n') : message)
    said.delivery = 'sent'
    this.touch(owned)
    this.changedSoon()
    // A reply goes on from where it stopped: what went wrong is past.
    owned.problem = undefined
    owned.fault = undefined
    try {
      await owned.handle.send(message)
      said.delivery = 'delivered'
    } catch (error) {
      // It did not go in, so it is not something the person said as far as the conversation goes: the window says why, and offers to send it
      // again. (Left in the log, it would be drawn as a message the agent took in, next to the one that failed.)
      const at = owned.log.indexOf(said)
      if (at >= 0) owned.log.splice(at, 1)
      throw error
    } finally {
      this.touch(owned)
      this.fresh()
    }
  }

  /**
   * What the person sends from Chat. An agent whose screen takes a line typed while it works (Claude Code queues it, Hermes steers
   * the turn with it: `takesWordsWhileWorking`) is typed to at once, as in Terminal; typed while it asks, words would answer its
   * question, so they wait. Another agent written to on its own screen takes words only once its turn has ended: words sent while
   * it works wait too. What waits goes in together, in the order it came, when the agent can take it (not after a Stop or an error:
   * then it waits for the person). A command of the agent's own is refused at once, as it would be when it went in. Codex takes
   * words while it works.
   */
  async sendOrHold(key: string, text: string): Promise<void> {
    const owned = this.mine(key)
    const message = text.trim()
    if (!message) return
    if (!this.takesNoWords(owned)) {
      await this.send(key, message)
      return
    }
    refuseCommand(message)
    this.holdMessage(owned, message)
  }

  async sendFromPhone(key: string, text: string, quote?: string, expected?: string): Promise<PhoneDelivery> {
    const owned = this.mine(key)
    if (expected) {
      // A reviewed message to an older session can wait in the queue.
      // Bind on the first write so it cannot follow another account later.
      const origin = this.signins.origin(key)
      if (origin && origin !== expected) throw new PhoneMessageNotDispatched(changedLogin)
      if (!origin) {
        const login = await this.signins.check(this.backend(owned.handle.runner), expected, owned.handle.folder)
        if (this.mine(key) !== owned) throw new PhoneMessageNotDispatched(changedLogin)
        this.signins.bind(key, login)
      }
    }
    if (this.terminalLeases.has(key)) throw new PhoneMessageNotDispatched('A desktop is using this terminal. Try again after it closes Terminal.')
    const words = text.trim()
    if (!words) throw new Error('Enter a message.')
    refuseCommand(words)
    const message = replyWords({ text: words, quote })
    if (!this.phoneMustWait(owned)) {
      await this.send(key, message)
      return 'sent'
    }
    if (this.codexLocked(key)) throw new PhoneMessageNotDispatched(changedLogin)
    if ((owned.held?.length ?? 0) >= HELD_MOST) throw new PhoneMessageNotDispatched('The message queue is full.')
    this.holdMessage(owned, message)
    return 'queued'
  }

  phoneQueue(key: string): PhoneQueue | undefined {
    const owned = this.owned.get(key)
    if (!owned?.held?.length) return
    return {
      revision: queueRevision(owned.held), messages: [...owned.held], canSend: !this.codexLocked(key) && !this.phoneMustWait(owned),
      ...(owned.heldNote ? { note: owned.heldNote } : {})
    }
  }

  async changePhoneQueue(key: string, revision: string, action: 'send' | 'remove', index?: number): Promise<void> {
    const owned = this.mine(key)
    if (!owned.held?.length || queueRevision(owned.held) !== revision) throw new Error('The queue changed. Check it and try again.')
    if (action === 'send') {
      if (this.phoneMustWait(owned)) throw new Error('The agent is still working or waiting for an answer.')
      await this.held(key, 'send')
      return
    }
    if (typeof index !== 'number' || !Number.isSafeInteger(index) || index < 0 || index >= owned.held.length)
      throw new Error('That message is no longer queued.')
    this.dropOneHeld(owned, index)
    this.touch(owned)
    this.fresh()
  }

  private phoneMustWait(owned: Owned): boolean {
    return this.terminalLeases.has(owned.key) || owned.handle.state === 'waiting' || !!owned.handle.waitingFor ||
      !!owned.handle.pending.length || this.takesNoWords(owned)
  }

  private holdMessage(owned: Owned, message: string): void {
    owned.held = [...(owned.held ?? []), message].slice(-HELD_MOST)
    owned.heldNote = undefined
    owned.heldPaused = false
    this.touch(owned)
    this.fresh()
  }

  /**
   * What waits to go in to a task: sent now, if its agent takes words now; sent now with what the agent does stopped first
   * (`interrupt`); or taken back, all of it or the one message at `index`.
   */
  async held(key: string, action: 'send' | 'drop' | 'interrupt', index?: number): Promise<void> {
    const owned = this.mine(key)
    if (action === 'drop') {
      if (index === undefined) this.dropHeld(owned)
      else this.dropOneHeld(owned, index)
      this.fresh()
      return
    }
    if (!owned.held?.length) return
    if (this.codexLocked(key)) throw new Error(changedLogin)
    if (action === 'interrupt') {
      if (this.atWork(owned)) {
        await this.stop(key)
        await this.untilStopped(owned)
      }
      await this.deliverHeld(owned, true)
      return
    }
    if (this.takesNoWords(owned)) throw new Error(`${this.nameOf(owned.handle.runner)} is still working. It goes in when it finishes.`)
    await this.deliverHeld(owned, true)
  }

  /**
   * Takes back what waits in an agent's own queue (words typed on its screen, or sent from Chat, while it works), to change it: its screen gives
   * all of it back to its prompt and the prompt is emptied (`takeBackQueue`: all of the queue or none, as the Up arrow does it), and the words are
   * returned in the order they were queued, for the person to change in the reply box. The agent's record says what waits and what was said
   * (`read`): only words it shows came back are returned, never words the turn took in meanwhile, and when it shows nothing came back the agent
   * says so and nothing is changed.
   */
  async takeBack(key: string): Promise<string[]> {
    const owned = this.mine(key)
    const { handle } = owned
    if (!handle.takeBackQueue) throw new Error(`${this.nameOf(handle.runner)} has no queue of its own to take back.`)
    const words = await handle.takeBackQueue(async () => {
      const record = await this.history(key, false)
      return { queued: agentQueueWords(record) ?? [], said: (record?.entries ?? []).filter((entry) => entry.kind === 'you').map((entry) => entry.text) }
    })
    this.touch(owned)
    this.fresh()
    return words
  }

  /** Whether a task's agent is at work or asks something: what an interrupt would stop. One that only waits on a monitor has no turn to stop. */
  private atWork(owned: Owned): boolean {
    const { handle } = owned
    return hasActiveTurn(handle) || !!handle.waitingFor
  }

  /**
   * Whether a task's agent has stopped what it did, as far as new words go. Claude Code goes on with what it had queued when its turn is
   * stopped (Esc, here as on its screen), so it is at work again at once: it has stopped when nothing waits on its screen.
   */
  private stoppedForWords(owned: Owned): boolean {
    const { handle } = owned
    if (handle.takesWordsWhileWorking) return handle.state !== 'waiting' && !handle.waitingFor && handle.pending.length === 0
    return !this.atWork(owned)
  }

  /** Waits for a task's agent to show that it has stopped, or says it did not. */
  private async untilStopped(owned: Owned): Promise<void> {
    const began = Date.now()
    while (!this.stoppedForWords(owned) && Date.now() - began < STOP_WAIT_MS) await new Promise((resolve) => setTimeout(resolve, 100))
    if (!this.stoppedForWords(owned)) throw new Error(`${this.nameOf(owned.handle.runner)} has not stopped yet. Press Stop, and send it when it has.`)
  }

  /**
   * An interrupt from Chat: what the agent is doing is stopped, as the Stop button stops it, and the person's new words go in as
   * soon as it has stopped. What was queued before is not sent with them: it waits for the end of the turn they start. An agent
   * that is not at work has nothing to interrupt, and the words go in as any reply does.
   */
  async interrupt(key: string, text: string): Promise<void> {
    const owned = this.mine(key)
    const message = text.trim()
    if (!message) return
    if (!this.atWork(owned)) {
      await this.sendOrHold(key, message)
      return
    }
    // A line that starts as a command of the agent's own is not typed on a screen: that is told before anything is stopped.
    if (owned.handle.screen && profileAgent(owned.handle.runner) !== 'codex') refuseCommand(message)
    await this.stop(key)
    await this.untilStopped(owned)
    await this.send(key, message)
    // The words started a turn: what was queued goes in when it ends (the Stop had paused it, so that it would not start the agent again).
    if (!owned.heldNote) owned.heldPaused = undefined
    this.touch(owned)
    this.fresh()
  }

  /** Takes one waiting message back. */
  private dropOneHeld(owned: Owned, index: number): void {
    const rest = (owned.held ?? []).filter((_, at) => at !== index)
    if (rest.length === (owned.held ?? []).length) return
    if (!rest.length) {
      this.dropHeld(owned)
      return
    }
    owned.held = rest
    this.touch(owned)
  }

  /**
   * Whether a task's agent cannot be written to now: one written to on its screen, while it works or asks. Claude Code and Hermes take words
   * while they work (Claude Code's own queue holds them and takes them in as it goes, Hermes puts them in the turn at its next tool, as for
   * words typed on their screens); only a question or a permission that waits on the screen would take them as its answer.
   */
  private takesNoWords(owned: Owned): boolean {
    const { handle } = owned
    if (!handle.screen) return false
    if (handle.takesWordsWhileWorking) {
      if (!handle.waitingFor && handle.pending.length && handle.pending.every(request => request.codexFollowup)) return false
      return handle.state === 'waiting' || !!handle.waitingFor || handle.pending.length > 0
    }
    if (profileAgent(handle.runner) === 'codex') return false
    return handle.state === 'working' || handle.state === 'waiting' || !!handle.waitingFor
  }

  private dropHeld(owned: Owned): string[] {
    const dropped = owned.held ?? []
    clearTimeout(owned.heldTimer)
    owned.held = undefined
    owned.heldNote = undefined
    owned.heldPaused = undefined
    return dropped
  }

  /**
   * Whether what waits may go in now: nothing waits on the agent's screen, and its turn has ended, or (an agent whose screen takes words
   * while it works: Claude Code, Hermes) it is at work again.
   */
  private takesHeld(handle: Owned['handle']): boolean {
    if (handle.pending.length || handle.waitingFor) return false
    return handle.state === 'idle' || (!!handle.takesWordsWhileWorking && handle.state === 'working')
  }

  /** A task's state changed: when what waits may go in (see `takesHeld`), it goes in after a moment, if it still may then. */
  private heldMayGo(owned: Owned): void {
    clearTimeout(owned.heldTimer)
    if (!owned.held?.length || owned.heldPaused) return
    const { handle } = owned
    if (!this.takesHeld(handle)) return
    owned.heldTimer = setTimeout(() => void this.deliverHeld(owned, false), HELD_SETTLE_MS)
    owned.heldTimer.unref?.()
  }

  /** What waits goes in, as one message: by itself once the turn has ended, or when the person sends it. */
  private async deliverHeld(owned: Owned, asked: boolean): Promise<void> {
    if (this.disposed || this.owned.get(owned.key) !== owned || !owned.held?.length) return
    if (!asked && (owned.heldPaused || this.terminalLeases.has(owned.key) || !this.takesHeld(owned.handle))) return
    const batch = this.dropHeld(owned)
    try {
      await this.send(owned.key, batch.join('\n\n'))
    } catch (error) {
      // Keep the original rows before any messages added while the agent was receiving them.
      owned.held = [...batch, ...(owned.held ?? [])]
      owned.heldNote = (error as Error).message
      owned.heldPaused = true
      this.fresh()
      if (asked) throw error
    }
  }

  answer(key: string, requestId: string, decision: Decision): void {
    if (decision !== 'refuse' && this.codexLocked(key)) throw new Error(changedLogin)
    if (decision !== 'allow-once' && decision !== 'allow-always' && decision !== 'refuse') throw new Error('Allow once or refuse.')
    // Always only where the agent offered it for this very request, and never for one that looks dangerous.
    if (decision === 'allow-always') {
      const request = this.owned.has(key) ? this.mine(key).handle.pending.find((item) => item.id === requestId) : undefined
      if (!request || !request.always || this.withMark(request).danger) throw new Error('This one can only be allowed once.')
    }
    this.mine(key).handle.answer(requestId, decision)
  }

  /** Answer the live request matching the one reviewed on the other device. */
  decideApproval(key: string, requestId: string, decision: 'allow-once' | 'refuse', matches: (request: ViewRequest) => boolean): void {
    const handle = this.mine(key).handle
    const request = handle.pending.find(item => item.id === requestId)
    if (!request || request.kind === 'question' || !matches(this.withMark(request)))
      throw new Error('That permission request changed or was answered. Check the current request.')
    handle.answer(request.id, decision)
  }

  private forgetLease(key: string): void {
    const lease = this.leases.get(key)
    if (lease) clearTimeout(lease.timer)
    this.leases.delete(key)
  }

  /** Releasing an old grant must never revoke a newer manual choice. */
  endLease(key: string, id?: string): void {
    const lease = this.leases.get(key)
    if (!lease || (id && lease.id !== id)) return
    this.forgetLease(key)
    const owned = this.owned.get(key)
    if (owned && owned.handle.yolo?.version === lease.version) {
      owned.handle.setYolo?.()
      this.log(owned, 'note', 'Temporary YOLO mode ended.')
    }
    this.fresh()
  }

  setYolo(key: string, enabled: boolean, version: string, allowed: () => boolean = () => true, lease?: string): void {
    if (enabled && this.codexLocked(key)) throw new Error(changedLogin)
    const owned = this.mine(key)
    const { handle } = owned
    const mode = handle.yolo
    if (this.disposed || !handle.setYolo || !mode || mode.version !== version || !allowed())
      throw new Error('The session’s YOLO setting changed or is unavailable. Check the session and try again.')
    if (lease && !enabled) return this.endLease(key, lease)
    if (enabled === mode.enabled) return
    this.forgetLease(key)
    const until = Date.now() + GENI_YOLO_MS
    handle.setYolo(enabled ? lease ? () => Date.now() < until && allowed() : allowed : undefined)
    if (enabled && lease && handle.yolo?.enabled) {
      const timer = setTimeout(() => this.endLease(key, lease), GENI_YOLO_MS)
      timer.unref()
      this.leases.set(key, { id: lease, version: handle.yolo.version, timer })
    }
    this.log(owned, 'note', enabled ? lease ? 'YOLO mode is on until the turn ends or 10 minutes pass.' : 'YOLO mode is on.' : 'YOLO mode is off.')
    this.fresh()
  }

  reply(key: string, requestId: string, text: string): void | Promise<void> {
    if (this.codexLocked(key)) throw new Error(changedLogin)
    return this.mine(key).handle.reply(requestId, text)
  }

  /** Only record a remote answer after the live session accepts it. */
  replyChoice(key: string, inputId: string, choice: number): void | Promise<void> {
    if (this.codexLocked(key)) throw new Error(changedLogin)
    const owned = this.mine(key)
    const { handle } = owned
    const request = handle.pending.find(item => item.codexInputId === inputId)
    const choices = profileAgent(handle.runner) === 'codex' && (!handle.terminal || handle.screen) && request ? phoneChoices(request) : undefined
    if (!request || !choices) throw new Error('That Codex question is no longer available.')
    if (!Number.isSafeInteger(choice) || choice < 0 || choice >= choices.length) throw new Error('Select one of the answers shown.')
    const answer = choices[choice]
    const record = () => {
      const entry = this.log(owned, 'you', withQuote(request.questions![0].text, answer))
      entry.replyTo = inputId
    }
    const sent = handle.reply(request.id, answer)
    return sent ? sent.then(record) : record()
  }

  /** What the reply box of a task lists when "/" is typed: its agent's own commands and models. None for a task Togle does not run. */
  offers(key: string): TaskOffers {
    return this.owned.get(key)?.handle.offers?.() ?? { commands: [], models: [] }
  }

  async stop(key: string): Promise<void> {
    const owned = this.mine(key)
    this.terminalLeases.delete(key)
    owned.handle.setYolo?.()
    // Stopped, what waits does not go in by itself: that would start the agent again. It waits for the person.
    if (owned.held?.length) owned.heldPaused = true
    await owned.handle.stop()
    this.touch(owned)
    this.fresh()
  }

  async endCommands(key: string): Promise<number> {
    const owned = this.mine(key)
    owned.handle.setYolo?.()
    const ended = await owned.handle.endCommands()
    if (ended) this.log(owned, 'note', owned.handle.terminal ? 'Ended it.' : ended === 1 ? 'Ended the command that was running.' : `Ended ${ended} commands that were running.`)
    this.fresh()
    return ended
  }

  // A task that runs in a terminal of Togle's own: what it printed, and what the person types and how big it is shown.
  /** A passive inspection does not subscribe to the terminal, acquire a
   * lease, emit keystrokes or put its private screen in a model prompt. */
  terminalSummary(key: string, cursor: number) {
    const side = this.owned.get(key)?.handle.terminal
    if (!side) return { available: false }
    const { text, end } = side.read()
    const from = Number.isSafeInteger(cursor) && cursor > 0 ? cursor : 0
    const count = Math.min(text.length, Math.max(0, end - from))
    return { available: true, end, changed: count > 0, lines: count ? text.slice(-count).split('\n').length : 0,
      truncated: from > end || end - from > text.length, interactiveOnly: true }
  }

  terminalPanes(key: string): string[] {
    return this.panes.keys(this.mine(key).handle)
  }

  private shellAllowed(owned: Owned): boolean {
    return !this.disposed && !owned.setup && !this.background.has(owned.key) &&
      this.owned.get(owned.key) === owned && isAbsolute(owned.handle.folder) &&
      !(this.switching && this.switching === profileAgent(owned.handle.runner))
  }

  private async openShell(owned: Owned, primary: boolean, allowed: () => boolean, size?: TerminalSize,
    output: (chunk: TerminalChunk) => void = this.options.shellOutput ?? (() => {})): Promise<string> {
    const { handle, key } = owned
    const context = this.backend(handle.runner).shellContext ?? {}
    const current = () => this.shellAllowed(owned) && allowed()
    if (!current() || (this.options.requireShellIsolation && !context.wrapCommand)) throw new Error('This session cannot start a shell.')
    const pane = await this.panes.open(handle, current, output, context, primary ? key : undefined, size)
    this.fresh()
    return pane
  }

  async openSessionShell(key: string): Promise<void> {
    await this.openShell(this.mine(key), true, () => true)
  }

  openTerminalPane(key: string, output?: (chunk: TerminalChunk) => void): Promise<string> {
    return this.openShell(this.mine(key), false, () => true, undefined, output)
  }

  async closeTerminalPane(key: string, pane: string): Promise<void> {
    const handle = this.mine(key).handle
    if (this.panes.keys(handle).includes(pane)) this.terminalLeases.delete(pane)
    const closing = this.panes.close(handle, pane)
    this.fresh()
    await closing
  }

  async changeTerminalPane(key: string, folder: string, allowed: () => boolean, close?: string): Promise<void> {
    const owned = this.mine(key)
    const current = () => owned.handle.folder === folder && this.shellAllowed(owned) && allowed()
    if (!current()) throw new Error('Terminal access ended on the host.')
    if (close !== undefined) await this.closeTerminalPane(key, close)
    else await this.openShell(owned, false, current)
  }

  terminalRead(key: string): { text: string; end: number } {
    const terminal = this.terminalOf(key)
    if (!this.terminalReaders.has(terminal)) this.terminalReaders.set(terminal, randomBytes(16).toString('base64url'))
    const { text, end } = terminal.read()
    return { text, end }
  }

  terminalWrite(key: string, data: string): void {
    this.availableDuringUpgrade(key.split(':')[0])
    if (this.codexLocked(key, true)) throw new Error(changedLogin)
    const terminal = this.terminalOf(key)
    const keys = terminal.viewerKeys?.(data) ?? data
    if (!keys) return
    this.terminalLeases.delete(key)
    terminal.write(keys)
  }

  terminalResize(key: string, cols: number, rows: number): void {
    if (this.terminalLeases.has(key)) return
    this.terminalOf(key).resize(cols, rows)
  }

  async acquireRemoteTerminal(key: string, folder: string, size?: TerminalSize, pane?: string,
    allowed: () => boolean = () => true): Promise<HostedTerminal> {
    const owned = this.mine(key)
    const { handle } = owned
    this.availableDuringUpgrade(handle.runner)
    const target = pane ?? key
    const shell = !!pane || (!handle.terminal && !handle.screen)
    const origin = this.signins.origin(key)
    const access = () => !this.disposed && !this.codexLocked(key) && (!origin || this.signins.origin(key) === origin) &&
      this.owned.get(key) === owned && handle.folder === folder && allowed() &&
      (!shell || this.shellAllowed(owned))
    if (!access() || (pane !== undefined && !this.panes.keys(handle).includes(pane)) || this.terminalLeases.has(target))
      throw new Error('This terminal is unavailable.')
    const lease = Symbol()
    this.terminalLeases.set(target, lease)
    const close = () => { if (this.terminalLeases.get(target) === lease) this.terminalLeases.delete(target) }
    const held = () => this.terminalLeases.get(target) === lease && access()
    const lookup = () => shell ? this.panes.get(target, handle) : handle.terminal
    try {
      const opened = !!lookup()
      if (shell && !pane) await this.openShell(owned, true, held, size)
      else if (!opened && !pane && canOpenRemoteTaskScreen(handle.runner, handle.state, owned.setup))
        await handle.screen?.show(() => { if (!held()) throw new Error('This terminal is unavailable.') }, size)
      const terminal = lookup()
      if (!terminal || !held()) throw new Error('This agent has no open terminal.')
      if (opened && size) terminal.resize(size.cols, size.rows)
      const knownStream = this.terminalReaders.get(terminal)
      const stream = knownStream ?? randomBytes(16).toString('base64url')
      this.terminalReaders.set(terminal, stream)
      if (!shell && owned.held?.length) {
        owned.heldPaused = true
        this.fresh()
      }
      const active = () => held() && lookup() === terminal && (!shell || this.panes.get(target, handle)?.program !== null)
      const current = () => {
        if (!active()) throw new Error('Terminal control ended on the host.')
        return terminal
      }
      return {
        firstReader: !knownStream,
        stream,
        active,
        read: () => current().read(),
        ...(terminal.snapshot ? { snapshot: () => current().snapshot!() } : {}),
        ...(terminal.onOutput ? { onOutput: (listener: () => void) => current().onOutput!(listener) } : {}),
        write: data => {
          const target = current()
          const keys = target.viewerKeys?.(data) ?? data
          if (keys) target.write(keys)
        },
        resize: (cols, rows) => current().resize(cols, rows),
        close
      }
    } catch (error) {
      close()
      throw error
    }
  }

  /** Use a separate display of the same session when available. A live input
   * grant is still needed for a project shell or a keystroke. */
  async watchTerminal(key: string, folder: string, size?: TerminalSize, pane?: string, input?: () => boolean): Promise<HostedTerminal> {
    this.availableDuringUpgrade(key.split(':')[0])
    const owned = this.mine(key)
    const { handle } = owned
    const { screen } = handle
    const target = pane ?? key
    const shell = !!pane || (!screen && !handle.terminal)
    const origin = this.signins.origin(key)
    const same = () => !this.disposed && !(this.switching && this.switching === profileAgent(handle.runner)) &&
      !this.codexLocked(key) && (!origin || this.signins.origin(key) === origin) &&
      this.owned.get(key) === owned && handle.folder === folder &&
      (!shell || (this.shellAllowed(owned) && input?.() === true))
    if (!same() || pane !== undefined && !this.panes.keys(handle).includes(pane))
      throw new Error('This terminal is closed on the computer.')
    const check = () => { if (!same()) throw new Error('This terminal is unavailable.') }
    const canOpen = !shell && canOpenRemoteTaskScreen(handle.runner, handle.state, owned.setup)
    const phone = size && screen?.phoneScreen && canOpen ? await screen.phoneScreen(check, size) : undefined
    if (shell && !pane) await this.openShell(owned, true, same, size)
    else if (!phone && screen && !handle.terminal && canOpen && await screen.free?.())
      await screen.show(check, size)
    const lookup = () => phone ? (phone.program !== null ? phone : undefined)
      : shell ? this.panes.get(target, handle) : handle.terminal
    const terminal = lookup()
    if (!terminal || !same()) {
      await phone?.close()
      throw new Error('This terminal is closed on the computer.')
    }
    // The phone can have a separate Codex client, or a view of an existing
    // shell/agent. Neither is allowed to change a desktop pane's dimensions.
    const display = !phone && size ? await terminal.phoneDisplay?.(size) : undefined
    if (!same() || lookup() !== terminal) {
      display?.close()
      await phone?.close()
      throw new Error('This terminal is closed on the computer.')
    }
    const output = display ?? terminal
    const stream = display ? randomBytes(16).toString('base64url')
      : this.terminalReaders.get(terminal) ?? randomBytes(16).toString('base64url')
    if (!display) this.terminalReaders.set(terminal, stream)
    const refuse = (): never => { throw new Error('This terminal can only be watched.') }
    let closed = false
    const active = () => !closed && same() && lookup() === terminal && (!shell || this.panes.get(target, handle)?.program !== null)
    return {
      watching: true,
      stream,
      active,
      read: () => output.read(),
      ...(output.snapshot ? { snapshot: () => output.snapshot!() } : {}),
      ...(output.onOutput ? { onOutput: (listener: () => void) => output.onOutput!(listener) } : {}),
      ...(output.size ? { size: () => output.size!() } : {}),
      write: text => {
        if (!text || !active() || !input?.()) return refuse()
        // Another computer owns the keyboard for its PTY only. A second Codex
        // client has its own editor and mouse tracking on the same thread.
        if (!phone && this.terminalLeases.has(target)) throw new Error('This terminal is open on a desktop. Switch it to Chat there, then try again.')
        const data = display?.keys(text) ?? text
        const keys = terminal.viewerKeys?.(data) ?? data
        if (!keys) return
        if (!shell && owned.held?.length && !/^(?:\x1b\[<6[45];\d+;\d+M)+$/.test(keys)) { owned.heldPaused = true; this.fresh() }
        terminal.write(keys)
      },
      resize: refuse,
      close() {
        if (closed) return
        closed = true
        display?.close()
        void phone?.close().catch(() => undefined)
      }
    }
  }

  /** Types the words the task was given into its terminal, without Enter. */
  typeWords(key: string): void {
    if (this.codexLocked(key)) throw new Error(changedLogin)
    const owned = this.mine(key)
    this.terminalLeases.delete(key)
    this.terminalOf(key).typeWords()
    this.touch(owned)
    this.changedSoon()
  }

  private terminalOf(key: string): NonNullable<TaskHandle['terminal']> {
    const pane = this.panes.get(key)
    if (pane) return pane
    const review = this.draftTerminal?.task
    if (review?.id && review.terminal && keyOf(review.runner, review.id) === key) return review.terminal
    const side = this.mine(key).handle.terminal
    if (!side) throw new Error('That task does not run in a terminal.')
    return side
  }

  /** Lets go of a task Togle runs. It stays on this computer. A task in the background goes on, and Togle goes on hearing it: only its screen closes. */
  async close(key: string): Promise<void> {
    this.terminalLeases.delete(key)
    const owned = this.owned.get(key)
    if (!owned) return
    if (owned.handle.screen) {
      await owned.handle.screen.hide()
      this.fresh()
      return
    }
    owned.handle.setYolo?.()
    this.owned.delete(key)
    await this.panes.release(owned.handle)
    owned.off()
    await owned.handle.close()
    this.fresh()
  }

  /**
   * A task's conversation as its agent keeps it, for the Chat view; null when the agent keeps none Togle can read (the window then
   * shows what happened while Togle watched). A task Togle runs is read by the session it is in now: a cleared one is another.
   */
  async history(key: string, all: boolean, sessionId?: string, before?: string): Promise<TaskHistory | null> {
    const owned = this.owned.get(key)
    const kept = await this.recordOf(key)
    if (sessionId !== undefined && kept?.id !== sessionId) throw new ReportSessionChanged()
    if (!kept?.backend.history) return null
    const { backend, id, updatedAt } = kept
    const reads = this.historyReads.get(backend) ?? new Map<string, Promise<TaskHistory | null>>()
    const readKey = JSON.stringify([id, updatedAt, all, before])
    let reading = reads.get(readKey)
    if (!reading) {
      reading = kept.backend.history(id, all, before)
        .then(page => page && chatHistory(page, !before && (owned ? hasActiveTurn(owned.handle) : kept.active)))
        .catch(() => null).finally(() => { reads.delete(readKey) })
      reads.set(readKey, reading)
      this.historyReads.set(backend, reads)
    }
    if (sessionId === undefined) return reading
    const currentOwner = this.owned.get(key)
    const history = await (currentOwner ? this.readReportHistory(currentOwner, sessionId, reading) : reading)
    // A cleared or released screen can leave this task pointing at another session while its history is read.
    const handle = this.owned.get(key)?.handle
    const current = handle ? (handle.screen?.session() || handle.id) : owned?.handle.id ?? id
    if (current !== sessionId) throw new ReportSessionChanged()
    return history
  }

  private readReportHistory(owned: Owned, sessionId: string, reading: Promise<TaskHistory | null>): Promise<TaskHistory | null> {
    if ((owned.handle.screen?.session() || owned.handle.id) !== sessionId) throw new ReportSessionChanged()
    const waiters = owned.reportHistoryWaiters ??= new Set()
    let discard: () => void
    const changed = new Promise<never>((_resolve, reject) => {
      discard = () => reject(new ReportSessionChanged())
      waiters.add(discard)
    })
    return Promise.race([reading, changed]).finally(() => { waiters.delete(discard) })
  }

  /**
   * What a step of that conversation holds, for when the person opens it in the Chat view: what a command printed, or the words
   * of a thought, by the key the step came with. Asked of the agent that keeps the conversation, and given to the window only.
   */
  async step(key: string, more: string): Promise<StepDetail | null> {
    const kept = await this.recordOf(key)
    return (kept && (await kept.backend.step?.(kept.id, more).catch(() => null))) ?? null
  }

  /**
   * Which model a task's agent works with now and how hard it thinks, for the status line of a task: asked of the agent that keeps the task's
   * record (`modelOf`). What it says can change as the task goes on (/model and /effort on the agent's screen), so it is read again after a
   * few seconds, and one read answers all who ask meanwhile. Null when the agent tells neither, or keeps no record Togle can read.
   */
  async model(key: string, chatSession?: string): Promise<ModelInfo | null> {
    const handle = this.owned.get(key)?.handle
    const liveSession = handle?.screen?.session() || handle?.id || undefined
    if (chatSession !== undefined && liveSession !== undefined && chatSession !== liveSession) return null
    const session = chatSession ?? liveSession
    const cached = this.models.get(key)
    const entry: ModelReading = cached && (session === undefined || cached.session === session) ? cached : { session }
    const now = Date.now()
    const latest = entry.latest
    if (latest && now - latest.at < MODEL_KEPT_MS) return latest.value
    if (!entry.pending) {
      entry.pending = this.recordOf(key).then(record => {
        if (!record || (session !== undefined && record.id !== session)) return null
        entry.session = record.id
        return record.backend.modelOf?.(record.id) ?? null
      }).catch(() => null).then(value => {
        entry.latest = { at: Date.now(), value }
        entry.pending = undefined
        entry.chat = undefined
        return value
      })
      this.models.delete(key)
      this.models.set(key, entry)
      while (this.models.size > 60) this.models.delete(this.models.keys().next().value as string)
    }
    if (chatSession === undefined) return entry.pending
    // A remote conversation can open while the model lookup finishes for this session.
    if (latest?.value && now - latest.at < CHAT_DETAILS_KEEP_MS) return latest.value
    return entry.chat ??= waitForChatDetails(entry.pending, null)
  }

  /** Whose record a task's conversation is in, and under which id: the session a task Togle runs is in now. */
  private async recordOf(key: string): Promise<{ backend: Backend; id: string; updatedAt: number; active: boolean } | null> {
    const owned = this.owned.get(key)
    const info = owned ? undefined : (await this.infos()).find((task) => keyOf(task.runner, task.id) === key)
    const runner = owned?.handle.runner ?? info?.runner
    const id = owned ? (owned.handle.screen?.session() || owned.handle.id) : info?.id
    const backend = this.options.backends.find((one) => one.runner === runner)
    return backend && id ? { backend, id, updatedAt: owned?.updatedAt ?? info?.updatedAt ?? 0,
      active: !!info && hasActiveTurn(info) } : null
  }

  /** What the tasks Togle runs need now. Asks the agents nothing, so it is cheap enough to ask at every change. */
  attention(): TaskAttention[] {
    const mine = [...this.owned.values()].map((owned) => {
      const view = this.viewOfOwned(owned, undefined)
      return { key: owned.key, runner: view.runner, agent: this.nameOf(view.runner), title: view.title, folder: view.folder, state: view.state, pending: view.pending, line: view.line, log: owned.log, ...(view.signedOut ? { signedOut: true } : {}), ...(view.fix ? { fix: view.fix } : {}), ...(view.terminal ? { terminal: true } : {}), ...(view.waitingFor ? { waitingFor: view.waitingFor } : {}), ...(view.yolo ? { yolo: view.yolo } : {}) }
    })
    return mine
  }

  /** The tasks Togle runs that would stop in the middle if Togle quit now: working, or waiting for the person. */
  busy(): { key: string; title: string; waiting: boolean }[] {
    return [...this.owned.values()]
      .filter(({ handle }) => !survivesQuit(handle) && (handle.state === 'working' || handle.state === 'waiting'))
      .map(({ key, handle }) => ({ key, title: this.titleOf(key, handle.title), waiting: handle.state === 'waiting' }))
  }

  /** The tasks in the background that are working or waiting for the person, and that go on if Togle quits. */
  keepsGoing(): { key: string; title: string; waiting: boolean }[] {
    return [...this.owned.values()]
      .filter(({ handle }) => survivesQuit(handle) && (handle.state === 'working' || handle.state === 'waiting'))
      .map(({ key, handle }) => ({ key, title: this.titleOf(key, handle.title), waiting: handle.state === 'waiting' }))
  }

  /** Restart only when there is no running work, remote keyboard or reply held in memory. */
  idleForRestart(): boolean {
    if (this.disposed || this.preparingUpgrade || this.starts.size || this.loginsInFlight || this.draftTerminal || this.resuming.size || this.reviewingAccounts.size || this.terminalLeases.size || this.panes.busy) return false
    return [...this.owned.values()].every(({ handle, running, held }) =>
      handle.state !== 'working' && handle.state !== 'waiting' && !handle.pending.length && !running && !held?.length)
  }

  /**
   * Takes up the tasks that went on while Togle was closed, for the agents whose tasks outlive it. Each is Togle's own
   * again, with what it asks; one that asks later is taken up then.
   */
  async restore(): Promise<void> {
    await this.options.widenPath?.().catch(() => false)
    if (this.disposed) return
    await Promise.all(this.options.backends.map((backend) => this.restoreOf(backend)))
  }

  private async restoreOf(backend: Backend): Promise<void> {
    try {
      await backend.restore?.((handle) => {
        void this.adopt(handle).then(() => this.fresh(), () => undefined)
      })
    } catch {
      // An agent that cannot say what it kept now leaves the list as it is.
    }
  }

  /** Lets go of every task and ends the agents' programs. Asked twice, it is done once. */
  dispose(): Promise<void> {
    this.disposing ??= this.shutDown()
    return this.disposing
  }

  private async shutDown(): Promise<void> {
    this.disposed = true
    await this.panes.release()
    await this.closeDraftTerminal().catch(() => undefined)
    clearInterval(this.limitTimer)
    for (const key of this.leases.keys()) this.forgetLease(key)
    if (this.timer) clearTimeout(this.timer)
    this.timer = null
    const owned = [...this.owned.values()]
    for (const task of owned) task.handle.setYolo?.()
    // A task still at work is stopped as the Stop button stops it. Closing the agent's program is not enough: Hermes
    // leaves the command it was running behind, running with nobody watching. A task in the background goes on: only its
    // screen closes.
    await Promise.all(owned.filter(({ handle }) => !survivesQuit(handle) && (handle.state === 'working' || handle.state === 'waiting')).map((task) => this.stopForQuit(task)))
    this.owned.clear()
    await Promise.all(owned.map(async (task) => { task.off(); await task.handle.close().catch(() => undefined) }))
    await Promise.all(this.options.backends.map((backend) => backend.close().catch(() => undefined)))
  }

  /** Stops a task and the commands it runs, and waits a moment for them to end. */
  private async stopForQuit(task: Owned): Promise<void> {
    try {
      await task.handle.stop()
      await task.handle.endCommands()
      const limit = this.options.quitWaitMs ?? 3_000
      for (let waited = 0; task.running > 0 && waited < limit; waited += 50) await new Promise((resolve) => setTimeout(resolve, 50))
    } catch {
      // The task is going away either way.
    }
  }

  // ---- Inside ----

  private backend(runner: RunnerKind): Backend {
    const found = this.options.backends.find((backend) => backend.runner === runner)
    if (!found) throw new Error(`${this.nameOf(runner)} is not set up in this version of Togle.`)
    return found
  }

  private mine(key: string): Owned {
    const owned = this.owned.get(key)
    if (!owned) throw new Error('Togle is not running that task. Continue it first.')
    return owned
  }

  /** The tasks the agents list. One listing at a time: the window asks for the list and a task's detail at once. */
  private infos(): Promise<TaskInfo[]> {
    if (this.cache && Date.now() - this.cache.at < this.cacheMs) return Promise.resolve(this.cache.infos)
    if (this.listing?.generation === this.listGeneration) return this.listing.promise
    const generation = this.listGeneration
    const promise = (async (): Promise<TaskInfo[]> => {
      const installed = new Set((await this.status()).filter((status) => status.installed).map((status) => status.runner))
      const lists = await Promise.allSettled(this.options.backends.filter((backend) => installed.has(backend.runner)).map((backend) => backend.list()))
      const infos = lists.flatMap((result) => (result.status === 'fulfilled' ? result.value : []))
      // What the agents do not list themselves, from the record of what Togle started.
      for (const record of this.options.records?.all() ?? []) {
        if (installed.has(record.runner) && !infos.some((info) => info.runner === record.runner && info.id === record.id)) {
          infos.push({ id: record.id, runner: record.runner, title: record.title, folder: record.folder, state: 'idle', updatedAt: record.at })
        }
      }
      // A listing begun before something changed is not kept: the next one is asked for again.
      if (generation === this.listGeneration) this.cache = { at: Date.now(), infos }
      return infos
    })()
    const listing = { generation, promise }
    this.listing = listing
    void promise.finally(() => { if (this.listing === listing) this.listing = null }).catch(() => undefined)
    return promise
  }

  /** The list is read again next time, and a listing under way is not kept. */
  private forgetList(): void {
    this.cache = null
    this.listGeneration++
  }

  private fresh(): void {
    this.forgetList()
    this.changedSoon()
  }

  private changedSoon(): void {
    if (this.timer || this.disposed) return
    this.timer = setTimeout(() => {
      this.timer = null
      if (!this.disposed) this.options.changed()
    }, 100)
    this.timer.unref?.()
  }

  private touch(owned: Owned): void {
    owned.updatedAt = Date.now()
  }

  /** Togle runs the task from now on. `first` is what the person asked it, logged before anything the agent says to it. */
  private async adopt(handle: TaskHandle, first?: string, background?: true): Promise<Owned> {
    // Claude Code tells a task's id with its first answer: wait for it, as the key is built from it.
    for (let waited = 0; !handle.id; waited += 50) {
      if (handle.state === 'failed' || waited > 20_000) throw new Error(`${this.nameOf(handle.runner)} did not start the task.`)
      await new Promise((resolve) => setTimeout(resolve, 50))
    }
    const key = keyOf(handle.runner, handle.id)
    const before = this.owned.get(key)
    if (before) return before
    const owned: Owned = { key, handle, log: [], running: 0, updatedAt: Date.now(), off: () => undefined }
    this.owned.set(key, owned)
    // Kept for an agent that cannot list its tasks, to pick them up again; a task in a terminal ends with its program, and
    // one in the background is listed by its agent.
    if (background) this.background.add(key)
    if (!handle.terminal && !handle.screen || this.background.has(key)) this.options.records?.add({
      runner: handle.runner, id: handle.id, title: this.titleOf(key, handle.title), folder: handle.folder, at: Date.now(),
      ...(this.background.has(key) ? {background:true} : {})
    })
    // What the agent said while it started comes after the words it was given, though it is heard all at once below.
    if (first) {
      const message = this.log(owned, 'you', first)
      owned.initial = message
      if (handle.runner === 'hermes') message.delivery = 'sent'
    }
    owned.off = handle.on((event) => {
      this.record(owned, event)
      if (event.type === 'state') this.heldMayGo(owned)
      this.changedSoon()
    })
    return owned
  }

  private log(owned: Owned, kind: LogEntry['kind'], text: string, status?: LogEntry['status'], paths?: string[]): LogEntry {
    const entry: LogEntry = { id: this.nextLog++, at: Date.now(), kind, text, ...(status ? { status } : {}), ...(paths?.length ? { paths: paths.slice(0, 200) } : {}) }
    owned.log.push(entry)
    if (owned.log.length > LOG_LIMIT) owned.log.shift()
    return entry
  }

  private record(owned: Owned, event: TaskEvent): void {
    owned.updatedAt = Date.now()
    if (event.type === 'model') {
      this.models.delete(owned.key)
      return
    }
    // An error explains the program stopping only when the stop comes right after it (a state change between is fine).
    const justSaid = owned.justSaid
    if (event.type !== 'state') owned.justSaid = undefined
    if (event.type === 'message' || event.type === 'turn-ended' || event.type === 'ended' || event.type === 'cleared' ||
        (event.type === 'state' && !hasActiveTurn(event))) owned.progress = undefined
    switch (event.type) {
      case 'state':
        if (event.state === 'working') owned.setup = undefined
        else if (event.state !== 'waiting') this.endLease(owned.key)
        break
      case 'progress':
        owned.progress = chatProgress(event.text)
        break
      case 'message':
        this.log(owned, 'agent', chatReply(event.text))
        break
      case 'command':
        if (event.status === 'started') {
          owned.running++
          this.log(owned, 'command', event.command, 'running')
        } else {
          owned.running = Math.max(0, owned.running - 1)
          const entry = [...owned.log].reverse().find((e) => e.kind === 'command' && e.status === 'running' && e.text === event.command)
          if (entry) entry.status = event.status === 'declined' ? 'declined' : event.status === 'failed' ? 'failed' : 'finished'
        }
        break
      case 'files':
        this.log(owned, 'files', `Changed ${event.paths.length} file${event.paths.length === 1 ? '' : 's'}: ${short(event.paths.join(', '), 160)}`, undefined, event.paths)
        break
      case 'request':
        this.log(owned, 'asked', event.request.kind === 'question' ? (event.request.questions?.[0]?.text ?? 'A question') : event.request.connector ?? event.request.command ?? `Change ${event.request.files?.join(', ') ?? 'a file'}`)
        break
      case 'request-ended':
        this.log(owned, 'note', event.automatic ? 'YOLO mode allowed it.' : event.outcome === 'allowed' ? 'You allowed it.' : event.outcome === 'always' ? 'You allowed it, and the agent keeps that choice.' : event.outcome === 'refused' ? 'You refused it.' : event.outcome === 'answered' ? 'You answered.' : 'It was not needed any more.')
        break
      case 'title':
        this.options.titles?.set(owned.key, event.title)
        break
      case 'first-message-delivered': {
        const first = owned.log.find(entry => entry.kind === 'you')
        if (first) first.delivery = 'delivered'
        break
      }
      case 'turn-ended':
        this.endLease(owned.key)
        if (event.outcome === 'interrupted') this.log(owned, 'note', 'Stopped.')
        if (event.outcome === 'failed') owned.handle.setYolo?.()
        // A turn that ended with an error stops the task until the person replies; a turn that ended well clears it.
        owned.problem = event.outcome === 'failed' ? event.error || 'The turn ended with an error.' : undefined
        owned.fault = event.outcome === 'failed' ? (event.fault ?? event.error ?? undefined) : undefined
        owned.setup = event.outcome === 'failed' ? event.setup : undefined
        break
      case 'error':
        this.log(owned, 'note', event.message)
        owned.justSaid = event.message
        break
      case 'cleared':
        owned.handle.setYolo?.()
        this.models.delete(owned.key)
        for (const discard of owned.reportHistoryWaiters ?? []) discard()
        owned.reportHistoryWaiters?.clear()
        // The agent emptied the conversation, as its own terminal would empty the screen: the task goes on from nothing.
        owned.initial = undefined
        owned.log.length = 0
        owned.running = 0
        owned.problem = undefined
        owned.fault = undefined
        owned.setup = undefined
        break
      case 'ended':
        if (event.reason === 'crashed') owned.crash = justSaid ?? 'The agent program stopped.'
        owned.running = 0
        this.log(owned, 'note', event.reason === 'crashed' ? 'The agent program stopped.' : 'Let go of the task.')
        // A screen is over with its program, however that ended (the person left it, or it stopped): the conversation is
        // the agent's, and its own list shows the task again, to continue here or to take over.
        if (owned.handle.screen) {
          owned.off()
          this.owned.delete(owned.key)
          void this.panes.release(owned.handle)
          this.fresh()
        }
        break
      default:
        break
    }
  }

  private titleOf(key: string, ...candidates: (string | undefined)[]): string {
    return this.options.titles?.get(key) || candidates.find((title) => title && title.trim()) || 'Task'
  }

  private withMark(request: PendingLike): ViewRequest {
    const danger = request.kind === 'command' ? dangerOf(request.command ?? request.raw ?? '') : null
    // A command that looks dangerous is allowed once at most: never for always.
    if (!danger) return { ...request }
    const { always: _always, ...rest } = request as PendingLike & { always?: string }
    return { ...rest, danger }
  }

  private viewOfInfo(info: TaskInfo): TaskView {
    // What was asked first is for sorting only: the window and other devices are not sent it.
    const { asked: _asked, ...shown } = info
    const key = keyOf(info.runner, info.id)
    const where = info.job ? 'in the background' : 'in its own window'
    const line = info.waitingFor ? `Waiting ${where}: ${info.waitingFor}` : info.state === 'working' ? `Working ${where}` : ''
    return { ...shown, ...(this.background.has(key) ? {background:true} : {}), ...this.accountStatus(key, info.runner), key, title: this.titleOf(key, info.title), mine: false, line, pending: [], commandsRunning: false }
  }

  private viewOfOwned(owned: Owned, info: TaskView | undefined): TaskView {
    const { handle } = owned
    const sessionId = handle.screen?.session()
    const pending = handle.pending.map((request) => this.withMark(request))
    const lastCommand = [...owned.log].reverse().find((e) => e.kind === 'command' && e.status === 'running')
    const lastWords = [...owned.log].reverse().find((e) => e.kind === 'agent')
    const first = pending[0]
    // Stopped by itself (a turn that ended with an error, or a program that stopped), it waits for a reply and says why.
    const why = handle.state === 'failed' ? (owned.crash ?? owned.problem) : handle.state === 'idle' ? owned.problem : undefined
    const state: TaskState = why ? 'failed' : handle.state
    const yolo = state === 'stopped' || state === 'failed' ? undefined : handle.yolo
    // Signed out is told from what the agent's program said, never from what the agent wrote in the task.
    const signedOut = !!why && !!owned.fault && isSignedOut(owned.fault)
    const fix = signedOut ? SIGN_IN_COMMANDS[handle.runner] : undefined
    const line = first
      ? requestLine(first)
      : signedOut
        ? `${this.nameOf(handle.runner)} is signed out.`
        : why
          ? upgradeProblem(handle.runner,why) || short(why, 160)
          : handle.waitingFor
            ? `Waiting on its screen: ${handle.waitingFor}`
            : lastCommand
            ? `Running ${short(lastCommand.text, 70)}`
            : handle.state === 'working'
              ? 'Working…'
              : lastWords
                ? firstSentence(lastWords.text)
                : ''
    return {
      key: owned.key,
      ...(this.background.has(owned.key) ? {background:true} : {}),
      ...this.accountStatus(owned.key, handle.runner),
      runner: handle.runner,
      id: handle.id ?? '',
      ...(sessionId && sessionId !== handle.id ? { sessionId } : {}),
      title: this.titleOf(owned.key, handle.title, info?.title),
      folder: handle.folder || info?.folder || '',
      state,
      updatedAt: owned.updatedAt,
      mine: true,
      line,
      pending,
      ...(yolo ? { yolo } : {}),
      commandsRunning: owned.running > 0,
      ...(signedOut ? { signedOut: true } : {}),
      ...(fix ? { fix } : {}),
      ...(state === 'failed' && owned.setup ? { setup: owned.setup } : {}),
      ...(!handle.terminal && !handle.screen && this.shellAllowed(owned) ? { folderTerminal: true as const, ...this.panes.primary(owned.key, handle) } : {}),
      ...(this.shellAllowed(owned) ? { paneKeys: this.panes.keys(handle) } : {}),
      ...(handle.terminal ? { terminal: true, ...(handle.terminal.words ? { words: handle.terminal.words } : {}) } : {}),
      ...(state === 'waiting' && !pending.length ? { waitingFor: handle.waitingFor || 'your input' } : {}),
      ...(handle.shells?.length ? { shells: handle.shells.map((shell) => ({ ...shell })) } : {}),
      ...(handle.monitors?.length ? { monitors: handle.monitors.map((monitor) => ({ ...monitor })) } : {}),
      ...(handle.turnOver ? { turnOver: true } : {}),
      ...(handle.screen ? { screen: true, job: handle.screen.job, ...(handle.screen.screenId ? { screenId: handle.screen.screenId } : {}), ...(handle.screen.closed ? { screenClosed: handle.screen.closed } : {}) } : {}),
      ...(owned.held?.length ? { held: [...owned.held], ...(owned.heldNote ? { heldNote: owned.heldNote } : {}), ...(owned.heldPaused ? { heldPaused: true } : {}) } : {})
    }
  }
}

type PendingLike = TaskHandle['pending'][number]
