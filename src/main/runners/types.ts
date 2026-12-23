// What the rest of the app can do with a coding agent, whichever agent it is. One backend per agent implements it:
// see its tasks, start one, answer what it waits for, stop it, and pick it up again later.
import type { BackgroundShell, Decision, ModelInfo, PendingRequest, RunnerKind, SignInChoice, StepDetail, TaskEvent, TaskHistory, TaskInfo, TaskOffers, TaskState } from '@shared/runner'
import type { SessionHandoff } from '@shared/reach'
import type { TerminalSize } from '@shared/remote-terminal'
import type { PhoneDisplay } from './phone-display'

export type WrapRunnerCommand = (command: string[]) => string[]

export interface StartOptions {
  /** The folder the task works in. */
  folder: string
  /** The first thing it is asked. */
  prompt: string
  /** What it is called in the list; the agent's own name for it when left out. */
  title?: string
  /**
   * Whether every command asks the person first, whatever the agent's own settings say. Off for an agent whose screen
   * follows the person's own settings (Claude Code); on for a task that starts from another device.
   */
  asks?: boolean
  /** Recheck host authorization after preparing the agent and before starting the task. */
  checkAccess?: () => void
  /** Show the agent's native approval before this start. */
  review?: { opened(terminal: TaskHandle): void; output?(chunk: import('./terminal').TerminalChunk): void }
}

export interface ResumeOptions {
  asks?: boolean
  /** A saved thread being reopened after local confirmation of a new account. */
  codexSwitch?: { login: string; updatedAt: number }
  /** The folder the task worked in (as `list` told). Claude Code finds a session from there. */
  folder?: string
  /** The id its agent gave a task that runs in the background (`TaskInfo.job`): that task is opened, not started again. */
  job?: string
  /** With a task that is not in the background yet: the flags its program was started with that decide what it does (its model, effort, permission mode), so that it goes on the same way. */
  flags?: string[]
  /** Recheck host authorization immediately before reopening the session. */
  checkAccess?: () => void
}

export interface Detected {
  /** Version actually handling requests when a shared Codex daemon is already running. */
  runningVersion?: string
  managedVersion?: string
  installed: boolean
  /** What starts it. */
  command?: string
  version?: string
}

export type TerminalSnapshot = { text: string; end: number; size?: TerminalSize }

/** A task that runs in a terminal of Togle's own: what it printed, and what the person types into it. */
export interface TerminalSide {
  /** What it printed so far (the last part, when it printed a lot), and where that ends among all it ever printed. */
  read(): { text: string; end: number; start?: number }
  snapshot?(): Promise<TerminalSnapshot | undefined>
  /** Calls back when it printed something, and when its size changed. */
  onOutput?(listener: () => void): () => void
  size?(): TerminalSize
  /** What the person types, as their keys send it. */
  write(data: string): void
  /** Apply attached-session navigation rules to a viewer's keys, without changing internal CLI commands. */
  viewerKeys?(data: string): string
  phoneDisplay?(size: TerminalSize): Promise<PhoneDisplay>
  resize(cols: number, rows: number): void
  /** The words it was given that its command had no place for, until they are typed in. */
  readonly words?: string
  /** Types those words into it, without pressing Enter: the person does, once the agent is ready for them. */
  typeWords(): void
}

/**
 * The agent's own screen. Most screens attach to an independent background job.
 * A direct CLI can instead run inside the terminal that Togle owns.
 */
export interface ScreenSide {
  /** Closing the app ends this program even though the conversation can be resumed. */
  readonly stopsOnQuit?: boolean
  /** The id of the program that runs the task, while it runs. */
  readonly pid: number | null
  /** The session it is in now: the person can change it on the screen (a cleared conversation is another session). */
  session(): string
  /** The id its agent gives the task, to open it, stop it and list it. */
  readonly job: string
  /** Whether its screen is open in a terminal of Togle's own. */
  readonly open: boolean
  /** Which screen is open: each new one starts afresh. */
  readonly screenId: string | undefined
  /** Why the screen is closed, when it closed by itself: opened in another window, or could not open. */
  readonly closed: string | undefined
  /** Opens the screen here. A screen open in another window is closed by it, as the agent has one at a time. */
  show(checkAccess?: () => void, size?: TerminalSize): Promise<void>
  /** A separate client of the same running session, where the CLI supports simultaneous displays. */
  phoneScreen?(checkAccess: () => void, size: TerminalSize): Promise<TerminalSide & {
    readonly program: number | null
    close(): Promise<void>
  }>
  /**
   * Whether the screen can be opened just to look: the task runs without it, and opening it takes it from no other window.
   * Absent where the screen is the running program itself (Hermes).
   */
  free?(): Promise<boolean>
  /** Closes the screen here. The task goes on. */
  hide(): Promise<void>
  /** The line that opens the screen in the person's own terminal. */
  readonly line: string
}

/** One task Togle is running: it can be watched, answered, stopped and talked to. */
export interface TaskHandle {
  readonly runner: RunnerKind
  /** Its own id in its agent. Known at once for Codex; Claude Code gives it with its first answer. */
  readonly id: string | null
  readonly title: string
  readonly folder: string
  readonly state: TaskState
  /** What it waits for now. */
  readonly pending: readonly PendingRequest[]
  readonly yolo?: import('@shared/runner').SessionYolo
  setYolo?(allowed?: () => boolean): void
  /** Hears what the task does, starting with what already happened (up to the last 500 events). */
  on(listener: (event: TaskEvent) => void): () => void
  /** The next thing it is asked: the first request of a task, or a reply to what it said. */
  send(text: string): Promise<void>
  /** Allows or refuses one command or edit. Allowing is once only. */
  answer(requestId: string, decision: Decision): void
  /** Answers a question the agent asked in words. */
  reply(requestId: string, text: string): void | Promise<void>
  /** The first press: the agent starts nothing new. Whether a command already running goes on depends on the agent. */
  stop(): Promise<void>
  /** The second press: ends the commands already running. Resolves with how many it ended. */
  endCommands(): Promise<number>
  /** Lets go of the task. It stays on this computer and can be picked up again. */
  close(): Promise<void>
  /** Present for a task that runs in a terminal of Togle's own, while that terminal is open. */
  readonly terminal?: TerminalSide
  /** Present for a task that runs in the background and has the agent's own screen, which Togle hears too (Claude Code). */
  readonly screen?: ScreenSide
  /** What a task waits for in its agent's own screen when Togle has no request of its own for it ("permission prompt"). */
  readonly waitingFor?: string
  /**
   * Whether its agent's own screen takes a line typed while a turn only works, in its own way (Claude Code queues it, Hermes steers the
   * turn with it): then Chat types it at once, as Terminal does, and holds words only while something waits on the screen (they would
   * answer it). Without this, words sent while it works wait in Togle until its turn has ended.
   */
  readonly takesWordsWhileWorking?: boolean
  /**
   * Gives what waits in its agent's own queue (words typed while it works) back to the person: it comes out of the queue and its prompt is
   * left empty, so that the words are Chat's to change and send again. All of the queue or none, as Claude Code's Up arrow does it. `read`
   * says what its record holds now (the words queued, in the order typed, and everything the person said in the conversation, to tell
   * words the turn took in from words that came back). Resolves with the words that came back; none when nothing was queued; rejects, with
   * nothing changed, when the agent did not give the queue back. Left out by an agent that has no queue of its own.
   */
  takeBackQueue?(read: () => Promise<{ queued: readonly string[]; said: readonly string[] }>): Promise<string[]>
  /** What the task started that still runs in the background, when its agent tells (Claude Code's shells). */
  readonly shells?: readonly BackgroundShell[]
  /** What the task watches in the background for its agent to go on with, when its agent tells (Claude Code's monitors). */
  readonly monitors?: readonly BackgroundShell[]
  /** Working only because it waits on a monitor: its turn is over, so there is no turn to stop (Claude Code). */
  readonly turnOver?: boolean
  /** The commands and models its agent told it has for this task, so far. Left out by an agent that tells none. */
  offers?(): TaskOffers
}

export interface ShellContext {
  env?: NodeJS.ProcessEnv
  wrapCommand?: WrapRunnerCommand
}

export interface Backend {
  /** A session shell inherits exactly the same CLI profile and host isolation as its agent. */
  readonly shellContext?: ShellContext
  /** Switch only when no task is in flight. The binary is selected by the host. */
  upgrade?(plan: import('@shared/agent-upgrade').AgentUpgrade, program: string, check: () => void): Promise<void>
  resetProgram?(): void
  /** Official account status for this specific installation, when available. */
  account?(folder?: string): Promise<import('@shared/agent-account').AgentLogin>
  /** Local confirmation dialog only. Never include this in reports or task state. */
  codexAccountLabel?(expected: string): Promise<string | undefined>
  codexLogin?(signal: AbortSignal, method: 'browser' | 'device'): Promise<import('./codex-login').CodexChallenge>
  claudeLogin?(signal: AbortSignal): Promise<import('./claude-login').ClaudeChallenge>
  usage?(sessionId?: string): Promise<import('@shared/runner-usage').RunnerUsage>
  limits?(): Promise<import('@shared/runner-usage').UsageWindow[]>
  readonly runner: RunnerKind
  readonly profile?: string
  profileCommand?(command: string): string
  /** Its name as the person reads it, for an agent Togle does not know by name (one added in Settings). */
  readonly name?: string
  /** Its tasks run in the background and open as the agent's own screen, following the person's own settings (Claude Code). */
  readonly screens?: boolean
  detect(): Promise<Detected>
  /** The tasks this agent has on this computer, newest first. */
  list(): Promise<TaskInfo[]>
  start(options: StartOptions): Promise<TaskHandle>
  /** Opens the agent's own folder trust prompt for a start that needs approval. */
  setupHermes?(output: (chunk: import('./terminal').TerminalChunk) => void, checkAccess?: () => void): Promise<TaskHandle>
  reviewFolder?(folder: string, output?: (chunk: import('./terminal').TerminalChunk) => void, checkAccess?: () => void): Promise<TaskHandle>
  /** Picks up a task that was started earlier, here or in the agent's own app. */
  resume(id: string, options?: ResumeOptions): Promise<TaskHandle>
  handoffOffer?(info: TaskInfo, chatOnly: boolean, loginTag?: string): SessionHandoff | undefined | Promise<SessionHandoff | undefined>
  takeOverSession?(info: TaskInfo, token: string, allowed: () => boolean, chatOnly?: boolean, loginTag?: string): Promise<TaskHandle>
  /**
   * Picks up the tasks Togle ran before and that went on without it, and hands each to `adopt` as it appears: now, and later
   * whenever one of them asks something. Only for an agent whose tasks outlive Togle.
   */
  restore?(adopt: (task: TaskHandle) => void): Promise<void>
  /** Why the agent's own screen cannot be opened here, in words, or nothing when it can: asked before a program is ended for it. */
  screenProblem?(id: string): Promise<string | undefined>
  /**
   * The conversation of a task as the agent keeps it (its last turns, or all of them with `all`), or null when the agent keeps
   * none Togle can read. Left out by an agent that tells none: the window then shows what happened while Togle watched.
   */
  history?(id: string, all: boolean, before?: string): Promise<TaskHistory | null>
  /**
   * What a step of that conversation holds, to show when it is opened (what a command printed, the words of a thought), by the
   * key the step came with (`LogEntry.more`). Null when nothing is kept under that key. Only a key the agent's own reading of
   * the conversation gave is looked up: the key says nothing of where to read.
   */
  step?(id: string, more: string): Promise<StepDetail | null>
  /**
   * A picture in what the person said in that conversation, by the key its entry came with (`LogEntry.images`): its type and
   * its bytes in base64. Read again from the agent's own record only when the window shows it; null when it is not kept.
   */
  picture?(id: string, key: string): Promise<{ type: string; data: string } | null>
  /**
   * The model a task works with now and the effort it thinks with, as the agent's own record says it, for the window's status line. Null when
   * the agent tells neither (yet). Left out by an agent that keeps none Togle can read.
   */
  modelOf?(id: string): Promise<ModelInfo | null>
  /**
   * The ways to sign in to an agent that refused to start a task until the person does (ACP agents that ask for `authenticate`), as
   * it told them; none when it did not ask. Left out by an agent that never asks.
   */
  signInChoices?(): SignInChoice[]
  /** Signs in the way the agent offered (one of `signInChoices`): the agent does it, in its own page, and answers when it is done. */
  signIn?(methodId: string): Promise<void>
  /** Stops using the agent's program. Tasks that run in the background go on. */
  close(): Promise<void>
}
