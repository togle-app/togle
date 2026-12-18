// Hermes on this computer. Togle runs each task as Hermes's own terminal screen (`hermes --tui`) in a terminal of Togle's own:
// the person has the program they know, with its keys, commands and questions. The conversation does not live in the screen:
// the screen is a client of the Hermes gateway that runs in the background on the computer (the one that serves its messaging
// platforms, or one a screen starts and that ends itself after ten idle minutes), so a turn goes on when the screen is
// closed and when Togle quits. Hermes's own settings and sign-in are the person's; Togle touches neither, and adds no flag
// to the screen: it follows the person's own configuration, as in their terminal.
//
// What trying Hermes 0.22.5 on Windows showed, which this follows:
// - The screen sets its window title as `<marker> <session name> · <model> · <folder>`, where the marker is `⏳` while it works,
//   `⚠` while it waits on an approval, a password or a question, and `✓` when idle (Hermes's ui-tui, useMainApp.ts). That is how
//   Togle tells what a task does, for as long as its screen is open.
// - Commands run in the gateway, not under the screen: ending the screen leaves a running command running, and the turn goes
//   on to its answer. A turn with news in the last ten minutes is not ended when its screen goes (a quiet one is, after
//   twenty seconds); a session with no turn is let go of by the gateway after twenty seconds and is opened again from its store.
// - A session is held by one screen at a time: opening one that another window holds is refused, in words, and the screen ends.
// - `hermes chat --tui --query=<words> -c <name> --create-if-missing` starts a session named <name> with the words as its
//   first turn; `hermes --tui --resume <id or name>` opens one again. `hermes sessions list` lists them (its Workspace column
//   is the folder's name only), `rename` names one, `delete` removes one.
// - Each session has a source, and `sessions list --source <name>` lists one source only: `cli` (also called `local`) for a session
//   started with `hermes chat`, which is what Togle starts, `tui` for `hermes --tui` typed in a terminal, `desktop` for the Hermes
//   Desktop app, and others for its messaging platforms and its scheduled jobs (`cron`). Togle lists the first three, so that the
//   sessions the person has in the Desktop app are among its tasks (they were not, while it asked for `cli` and `local` only). A
//   session that never got a message is in the list as well, with no words: it is left out here, as the Desktop app leaves it out.
// - Hermes tells Togle nothing else while a screen holds a session: what it asks is answered on the screen, and Togle says
//   that it waits there. Once the screen is closed Togle knows nothing of what the session does.
import { execFile, spawn } from 'node:child_process'
import { randomBytes } from 'node:crypto'
import fs from 'node:fs/promises'
import os from 'node:os'
import path from 'node:path'
import type { LogEntry, ModelInfo, StepDetail, TaskHistory, TaskInfo } from '@shared/runner'
import type { TerminalSize } from '@shared/remote-terminal'
import { exists, lines } from './acp'
import { askedLine, compactLine } from './session-text'
import { hermesEntries, hermesModel } from './hermes-history'
import { hermesFormat, markerOf, type Marker } from './session-formats/hermes'
export { markerOf, type Marker } from './session-formats/hermes'
import { escapePattern } from './session-formats/reader'
import { lastTurns } from './history-turns'
import type { RunnerUsage, UsageWindow } from '@shared/runner-usage'
import { hermesHistoryUsage, hermesPlan, hermesSessionUsage } from './usage'
import { hermesMeterProviders, hermesMeters, hermesProviderName, hermesUsageDb, hermesUsageFile } from './hermes-usage'
import { isFileKey } from './file-changes'
import { detailOf, diffOf } from './step-detail'
import { keepJson } from './keep'
import { TaskBase } from './task-base'
import { cleanWords, loadPty, openTerminal, refuseCommand, TerminalTask, type TerminalChunk } from './terminal'
import type { Backend, Detected, ResumeOptions, ScreenSide, StartOptions, TaskHandle, TerminalSide, WrapRunnerCommand } from './types'

export interface HermesOptions {
  /** What starts Hermes, before its words. Found on this computer when left out. */
  command?: string[]
  wrapCommand?: WrapRunnerCommand
  env?: NodeJS.ProcessEnv
  /** Where what its screens print goes, for the window. Required: a screen whose words are not told shows only what it had printed when it was opened. */
  told: (chunk: TerminalChunk) => void
  /**
   * A folder of Togle's own where the name each session was started with, and the id Hermes gave it, are kept between runs: a
   * to-do line that names a task by its name finds it again when Togle starts. Without one, nothing is kept.
   */
  keep?: string
  /** How long the sessions are reused, in milliseconds. */
  cacheMs?: number
  /** How often Hermes's list is looked at for the session of a task just started, in milliseconds. */
  findMs?: number
  /** How long a reply typed on its screen waits to see Hermes take it (its window title goes to busy), in milliseconds. */
  takeMs?: number
  /** How long a screen just opened is given to load its session before a line is typed on it while the turn works, in milliseconds. */
  loadMs?: number
  /** How long a session's conversation is reused before Hermes is asked for it again, in milliseconds. Each ask starts a Python program. */
  historyMs?: number
}

/** The program that starts Hermes, or null when it is not on this computer. `TOGLE_HERMES_PATH` names it by hand. */
export async function findHermes(wrapCommand?: WrapRunnerCommand): Promise<string | null> {
  const forced = process.env.TOGLE_HERMES_PATH
  if (forced && (await exists(forced))) return forced
  const words = [process.platform === 'win32' ? 'where' : 'which', 'hermes']
  const [program, ...args] = wrapCommand?.(words) ?? words
  const found = await lines(program, args)
  if (process.platform !== 'win32') return found[0] ?? null
  // The .cmd beside it is a shim that Node cannot start without a shell.
  return found.find((file) => /\.exe$/i.test(file)) ?? null
}

/** A session as `hermes sessions list` tells it. */
export interface StoredRow {
  id: string
  title: string
  /** The start of the session's first message, when the list has titles too and a column for it. */
  preview?: string
  /** The folder's name only: that is all the list says. */
  workspace: string
  /** When it last changed, in milliseconds (the list says "4h ago" or a date). */
  updatedAt: number
}

/**
 * The sources of the sessions a person opens on a screen, as `hermes sessions list --source` names them: a terminal (`cli`, called
 * `local` by an older Hermes: the two list the same sessions), the terminal screen (`tui`) and the Desktop app (`desktop`). Its
 * messaging platforms and its scheduled jobs (`cron`) are not tasks of the person's, so they are not asked for.
 */
const SCREEN_SOURCES = hermesFormat.listing.screenSources
/** Where a session Togle starts with `hermes chat` is kept. */
const STARTED_SOURCES = hermesFormat.listing.startedSources

const columns = hermesFormat.listing.columns
const listingHeader = new RegExp(`^\\s*(?:${escapePattern(columns.title)}|${escapePattern(columns.preview)})\\s+.*\\b${escapePattern(columns.active)}\\b.*\\b${escapePattern(columns.id)}\\s*$`)
const titleColumn = new RegExp(`^\\s*${escapePattern(columns.title)}\\b`)

const UNITS: Record<string, number> = { s: 1_000, m: 60_000, h: 3_600_000, d: 86_400_000, w: 604_800_000 }

/** "just now", "4h ago", "6d ago" or a date, as a time. */
function ageOf(said: string, now: number): number {
  const text = said.trim()
  if (/just now/i.test(text)) return now
  const ago = /^(\d+)\s*([smhdw])\w*\s+ago$/i.exec(text)
  if (ago) return now - Number(ago[1]) * (UNITS[ago[2].toLowerCase()] ?? 0)
  const date = Date.parse(text)
  return Number.isNaN(date) ? 0 : date
}

/**
 * The sessions in what `hermes sessions list` printed: a table whose columns start where its header's words do. Hermes prints
 * one of four, by whether any session listed has a title and whether any has a folder: the first column is the title (or, with
 * no titles, the start of the first message), then a folder or a preview, the time, perhaps the source, and the id. Hermes pads
 * a column by characters, so the columns are cut by characters here too: a title with an emoji (two UTF-16 units) moves nothing.
 */
export function parseSessionList(output: string, now = Date.now()): StoredRow[] {
  const rows = output.split(/\r?\n/)
  const head = rows.findIndex(line => listingHeader.test(line))
  if (head < 0) return []
  const header = rows[head]
  const workspace = header.indexOf(columns.workspace)
  const preview = header.indexOf(columns.preview, 1)
  const active = header.indexOf(columns.active)
  const source = header.indexOf(columns.source)
  const id = header.lastIndexOf(columns.id)
  // The first column ends where the next one starts, and the time where the source or the id does.
  const firstEnds = Math.min(...[workspace, preview, active].filter((at) => at > 0))
  const ageEnds = source > active ? source : id
  const found: StoredRow[] = []
  for (const line of rows.slice(head + 1)) {
    if (!line.trim() || /^[\s─-]+$/.test(line) || /more not shown/i.test(line)) continue
    const cells = Array.from(line)
    const key = cells.slice(id).join('').trim().split(/\s+/)[0] ?? ''
    // A row whose id is cut or missing is not one.
    if (!key || cells.length <= id) continue
    const place = workspace > 0 ? cells.slice(workspace, active).join('').trim() : ''
    // With titles, a column of its own holds the start of the first message.
    const said = preview > 0 && titleColumn.test(header) ? cells.slice(preview, active).join('').trim() : ''
    // A dash is how the list says a session has no title (or, with no titles, no first message): none.
    const first = cells.slice(0, firstEnds).join('').trim()
    const empty = hermesFormat.listing.empty
    found.push({ id: key, title: first === empty ? '' : first, ...(said && said !== empty ? { preview: said } : {}),
      workspace: place === empty ? '' : place, updatedAt: ageOf(cells.slice(active, ageEnds).join(''), now) })
  }
  return found
}

const exec = (file: string, args: string[], options: { cwd?: string; env?: NodeJS.ProcessEnv; timeout?: number }): Promise<{ ok: boolean; out: string; text: string }> =>
  new Promise((resolve) => {
    execFile(file, args, { windowsHide: true, timeout: options.timeout ?? 20_000, maxBuffer: 16 * 1024 * 1024, ...(options.cwd ? { cwd: options.cwd } : {}), ...(options.env ? { env: options.env } : {}) }, (error, stdout, stderr) =>
      resolve({ ok: !error, out: String(stdout), text: `${stdout}${stderr}`.trim() })
    )
  })

/** The most words a task is started with: a Windows command line holds about 32,000 characters. */
const MOST_WORDS = 20_000

// A session's export is read whole: the biggest on this computer was 25 MB. Longer than this, or slower, it is left unread.
const EXPORT_MOST = 64 * 1024 * 1024
const EXPORT_MS = 30_000

/** What `hermes sessions export - --session-id <id>` printed, as JSON; null when it failed (it says so on stdout, not in an exit code that is always read). */
function exported(command: string[], env: NodeJS.ProcessEnv, id: string): Promise<unknown | null> {
  return new Promise((resolve) => {
    const child = spawn(command[0], [...command.slice(1), 'sessions', 'export', '-', '--session-id', id], { windowsHide: true, env, stdio: ['ignore', 'pipe', 'ignore'] })
    const chunks: Buffer[] = []
    let size = 0
    let over = false
    const timer = setTimeout(() => child.kill(), EXPORT_MS)
    child.stdout.on('data', (chunk: Buffer) => {
      size += chunk.length
      if (size > EXPORT_MOST) {
        over = true
        child.kill()
      } else chunks.push(chunk)
    })
    child.on('error', () => {
      clearTimeout(timer)
      resolve(null)
    })
    child.on('close', () => {
      clearTimeout(timer)
      if (over) return resolve(null)
      try {
        resolve(JSON.parse(Buffer.concat(chunks).toString('utf8')))
      } catch {
        resolve(null)
      }
    })
  })
}

/** The environment of a screen: this computer's, as a terminal gives it. */
const screenEnv = (base: NodeJS.ProcessEnv): Record<string, string> => {
  const env: Record<string, string> = {}
  for (const [key, value] of Object.entries(base)) if (value !== undefined && key !== 'ELECTRON_RUN_AS_NODE') env[key] = value
  return { ...env, TERM: 'xterm-256color', COLORTERM: 'truecolor' }
}

const OSC_TITLE = /\x1b\](?:0|2);([^\x07\x1b]*)(?:\x07|\x1b\\)/g

/** One screen: Hermes's own program in a terminal of Togle's own. It is over with its program, and the session goes on. */
class HermesScreen extends TerminalTask {
  private carry = ''
  /** How its program ended: 0 or 130 (Ctrl+C) when the person left, anything else when Hermes refused or failed. */
  code: number | undefined

  constructor(id: string, title: string, folder: string, term: ConstructorParameters<typeof TerminalTask>[5], told: (chunk: TerminalChunk) => void, gone: () => void, readonly screenId: string, private readonly marked: (marker: Marker) => void) {
    super('hermes', id, title, folder, 'Hermes', term, undefined, told, gone)
    term.onData((data) => this.sniff(data))
  }

  protected override get tag(): string {
    return this.screenId
  }

  protected override exited(code: number, signal?: number): void {
    this.code = code
    super.exited(code, signal)
  }

  /** Reads the window titles the screen sets, among what it prints; one cut in two by the end of a chunk is read with the next. */
  private sniff(data: string): void {
    const text = this.carry + data
    let end = 0
    for (const found of text.matchAll(OSC_TITLE)) {
      end = (found.index ?? 0) + found[0].length
      const marker = markerOf(found[1])
      if (marker) this.marked(marker)
    }
    const rest = text.slice(end)
    const open = rest.lastIndexOf('\x1b]')
    this.carry = open >= 0 && rest.length - open < 400 ? rest.slice(open) : ''
  }
}

/** How long a task started with words is shown as working before its screen says it is not: the screen takes a moment to begin. */
const BEGIN_MS = 25_000
const PROVIDER_MISSING = 'Hermes has no model provider on this device. Run hermes model on the device to connect one.'
const needsProvider = (output: string): boolean => /\bError:\s*No inference provider configured\b|Hermes needs a model provider before the TUI can start a session/i.test(output)
/** How long Stop waits for a screen it had to open to say whether the session works. */
const SAYS_MS = 20_000

/** What a task asks of the backend that runs it. */
interface TaskContext {
  command: string[]
  env: NodeJS.ProcessEnv
  told: (chunk: TerminalChunk) => void
  /** Something changed: the sessions are asked again soon. */
  look: () => void
  /** Asks Hermes what it lists and names, once the session is known. */
  find(task: HermesTask): Promise<void>
  /** How long to wait between two looks for the session of a task just started, in milliseconds. */
  findMs: number
  /** How long a reply waits to see Hermes take it, in milliseconds. */
  takeMs: number
  /** How long a screen just opened is given to load its session before a line is typed on it while the turn works. */
  loadMs: number
}

class HermesTask extends TaskBase implements ScreenSide {
  readonly runner = 'hermes' as const
  /** Its screen takes a line typed while a turn works: it steers the turn with it, at the next tool (measured, see `send`). */
  readonly takesWordsWhileWorking = true
  private screenTask: HermesScreen | null = null
  private screens = 0
  private sawBusy = false
  /** A turn is on (its screen showed ⏳ or ⚠ and has not shown ✓ since). */
  private turnOpen = false
  private holdUntil = 0
  private stopped = false
  /** How many times the screen's window title said a turn works or waits: a reply typed in is taken when it grows. */
  private busyMarks = 0
  /** Told when the screen next shows a marker: what Stop waits for on a screen it had to open. */
  private markedOnce: (() => void) | null = null
  private searches = 0
  private searching = false
  /** The marker of the last window title, to tell a change from a title set again. */
  private lastMarker: Marker | undefined
  private firstTurnPending: boolean
  private checkedOutput = 0
  /** The id Hermes gave the session, once it shows in its list: the task is first known by the name it was started with. */
  real: string | null = null
  closed: string | undefined

  /** `words`: when it is a new session, the words and name it is started with; a session that exists is opened by `job`. */
  constructor(
    private readonly context: TaskContext,
    id: string,
    title: string,
    folder: string,
    private starting?: { words: string }
  ) {
    super()
    this.id = id
    this.title = title
    this.folder = folder
    this.firstTurnPending = !!starting
    this.setBase(starting ? 'working' : 'idle')
    if (starting) this.holdUntil = Date.now() + BEGIN_MS
  }

  // ---- The screen ----

  get screen(): ScreenSide {
    return this
  }

  get terminal(): TerminalSide | undefined {
    return this.screenTask ?? undefined
  }

  get pid(): number | null {
    return this.screenTask?.program ?? null
  }

  get open(): boolean {
    return this.screenTask !== null
  }

  get screenId(): string | undefined {
    return this.screenTask?.screenId
  }

  /** What opens the session: the id Hermes gave it, or the name it was started with until then (Hermes takes either). */
  get job(): string {
    return this.real ?? this.id ?? ''
  }

  get line(): string {
    return `hermes --resume ${this.job}`
  }

  session(): string {
    return this.job
  }

  async show(checkAccess?: () => void, size?: TerminalSize): Promise<void> {
    if (this.screenTask) return
    const pty = await loadPty()
    if (!pty) {
      this.closed = 'Togle cannot open a terminal on this computer.'
      throw new Error(`${this.closed} The task goes on: ${this.line} opens it in your own terminal.`)
    }
    checkAccess?.()
    this.closed = undefined
    this.lastMarker = undefined
    this.checkedOutput = 0
    const [program, ...rest] = this.context.command
    // The first screen of a new session starts it; any later one opens it again.
    const args = this.starting
      ? [...rest, 'chat', '--tui', `--query=${this.starting.words}`, '--in', this.folder, '-c', this.id ?? '', '--create-if-missing']
      : [...rest, '--tui', '--resume', this.job]
    if (this.starting) {
      this.sawBusy = false
      this.turnOpen = false
      this.holdUntil = Date.now() + BEGIN_MS
    }
    this.starting = undefined
    const task: HermesScreen = new HermesScreen(
      this.id ?? this.job,
      this.title,
      this.folder,
      openTerminal(pty, program, args, this.folder || os.homedir(), screenEnv(this.context.env), size),
      this.context.told,
      () => this.screenEnded(task),
      `${(this.id ?? 'h').slice(-8)}-${++this.screens}`,
      (marker) => this.marked(marker)
    )
    this.screenTask = task
    // The terminal can draw an error after it has already changed its title back to idle.
    task.onOutput(() => {
      if (this.screenTask !== task || this.stopped || this.state === 'failed') return
      const frame = task.read()
      const from = Math.max(frame.start, this.checkedOutput - 256)
      const output = cleanWords(frame.text.slice(frame.text.length - (frame.end - from)))
      this.checkedOutput = frame.end
      if (!needsProvider(output)) return
      this.turnOpen = false
      this.emit({ type: 'turn-ended', outcome: 'failed', error: PROVIDER_MISSING, setup: 'model-provider' })
      this.setBase('failed')
      this.context.look()
    })
    if (this.firstTurnPending) {
      // Some versions create a session before submitting the first prompt, then stay idle without a turn marker.
      setTimeout(() => {
        if (this.screenTask !== task || !this.firstTurnPending || this.state === 'stopped' || this.state === 'failed') return
        const output = cleanWords(task.read().text)
        const missingProvider = needsProvider(output)
        const error = missingProvider ? PROVIDER_MISSING
          : 'Hermes did not start the first request. Open Terminal to see what is waiting.'
        this.emit({ type: 'turn-ended', outcome: 'failed', error, ...(missingProvider ? { setup: 'model-provider' } : {}) })
        this.setBase('failed')
        this.context.look()
      }, BEGIN_MS).unref?.()
    }
    this.emit({ type: 'screen', shown: true })
    this.context.look()
    this.search()
  }

  async hide(): Promise<void> {
    const task = this.screenTask
    if (!task) return
    this.screenTask = null
    this.waitingFor = undefined
    this.turnOpen = false
    this.firstTurnPending = false
    // What the session does from here on is not told: the task rests until its screen is opened again.
    if (this.state !== 'stopped') this.setBase('idle')
    this.emit({ type: 'screen', shown: false })
    await task.close()
  }

  /** The program of a screen ended: the person left it (Ctrl+C twice, `/exit`), or it did not open. */
  private screenEnded(task: HermesScreen): void {
    if (this.screenTask !== task) return
    this.screenTask = null
    this.waitingFor = undefined
    const activeTurn = this.turnOpen || this.firstTurnPending
    this.turnOpen = false
    this.firstTurnPending = false
    const said = cleanWords(task.read().text).split(/\r?\n/).map((line) => line.trim()).filter(Boolean)
    const exitedWithError = task.code !== 0 && task.code !== 130
    const buildFailed = exitedWithError && said.some(line => /^TUI build failed\.?$/i.test(line))
    if (buildFailed) {
      this.closed = said.some(line => /permission denied|\bEACCES\b/i.test(line))
        ? 'Hermes could not build its terminal. The Hermes installation on this device needs a writable or prebuilt terminal bundle.'
        : 'Hermes could not build its terminal. Open Terminal for details.'
    } else if (exitedWithError) {
      this.closed = said.slice(-3).join(' ').slice(0, 240) || 'The Hermes terminal stopped. Open Terminal for details.'
    }
    if (this.state !== 'stopped') {
      if (this.closed && (buildFailed || activeTurn)) {
        const reason = buildFailed ? this.closed : 'The Hermes terminal stopped while opening or running this task. Open Terminal for details.'
        this.holdUntil = 0
        this.emit({ type: 'turn-ended', outcome: 'failed', error: reason, ...(buildFailed ? { setup: 'terminal-build' } : {}) })
        this.setBase('failed')
      } else this.setBase('idle')
    }
    this.emit({ type: 'screen', shown: false })
    this.context.look()
  }

  // ---- What the screen's window title tells ----

  private marked(marker: Marker): void {
    const once = this.markedOnce
    this.markedOnce = null
    once?.()
    // The session is in Hermes's list from the turn's first words: a look when the turn begins finds it, however long the screen
    // took to start and however many looks that used up. Only a change of marker counts, so that a title set again says nothing.
    const changed = marker !== this.lastMarker
    this.lastMarker = marker
    if (changed && !this.real) this.searches = Math.min(this.searches, 6)
    if (marker === 'busy' || marker === 'waiting') {
      this.busyMarks++
      if (this.firstTurnPending) {
        this.firstTurnPending = false
        this.emit({ type: 'first-message-delivered' })
      }
    }
    if (marker === 'busy') {
      this.sawBusy = true
      this.turnOpen = true
      this.waitingFor = undefined
      this.stopped = false
      this.setBase('working')
      if (changed) this.search()
    } else if (marker === 'waiting') {
      this.sawBusy = true
      this.turnOpen = true
      this.waitingFor = 'approval or an answer'
      this.setBase('waiting')
      if (changed) this.search()
    } else {
      this.waitingFor = undefined
      // A task started with words is at work from the start: the idle screen that shows first is not its end.
      if (!this.sawBusy && Date.now() < this.holdUntil) return
      const ended = this.turnOpen
      this.turnOpen = false
      if (!ended && this.state === 'failed') return
      const frame = this.screenTask?.read()
      const output = frame && cleanWords(frame.text.slice(frame.text.length - (frame.end - Math.max(frame.start, this.checkedOutput))))
      this.checkedOutput = frame?.end ?? 0
      const error = ended && !this.stopped && output && needsProvider(output) ? PROVIDER_MISSING : null
      this.setBase(this.stopped ? 'stopped' : error ? 'failed' : 'idle')
      if (ended) this.emit({ type: 'turn-ended', outcome: this.stopped ? 'interrupted' : error ? 'failed' : 'completed', error,
        ...(error ? { setup: 'model-provider' } : {}) })
      // The session shows in Hermes's list once it has a message: its id and a name of the person's own are taken then.
      this.search()
    }
    this.context.look()
  }

  /** Looks for the session in Hermes's list, a few times, until it shows. */
  private search(): void {
    if (this.real || this.searching || this.searches >= 12 || !this.id) return
    this.searching = true
    this.searches++
    void this.context.find(this).finally(() => {
      this.searching = false
      if (!this.real && this.screenTask && this.searches < 12) setTimeout(() => this.search(), this.context.findMs).unref?.()
    })
  }

  // ---- What the person does ----

  /**
   * A reply from the cards view. Hermes takes words on its screen only, so the screen is opened out of sight when it is closed, and the
   * words are typed in with Enter, as the person would. While a turn works they are typed at once, since that is what its screen does
   * with a line typed meanwhile (measured on Hermes 0.22.5, a line typed while a command ran was not queued and did not end the turn:
   * Hermes put it in the turn at the next tool, as a user message marked "[OUT-OF-BAND USER MESSAGE", and its answer took it in). While
   * it asks (an approval, a question) they would answer it, so they wait for the person. A reply that starts as a command of its own is
   * refused (see `submit`).
   */
  async send(words: string): Promise<void> {
    const asks = (): boolean => this.state === 'waiting' || !!this.waitingFor
    if (asks()) throw new Error('It waits for you on its screen. Reply when that is answered.')
    refuseCommand(words)
    const opened = !this.screenTask
    if (opened) await this.show()
    const screen = this.screenTask
    if (!screen) throw new Error(this.closed ?? 'Its screen could not be opened.')
    const checkScreen = (): void => {
      if (this.screenTask !== screen) throw new Error(this.closed ?? 'The Hermes terminal closed before taking this reply.')
    }
    // A fresh screen may print installer output before Hermes can take a line. Wait for a title that shows Hermes is running.
    if (opened || !this.lastMarker) {
      const deadline = Date.now() + Math.max(8_000, this.context.loadMs)
      while (this.screenTask === screen && !this.lastMarker && Date.now() < deadline)
        await new Promise(resolve => setTimeout(resolve, 50))
      checkScreen()
      if (!this.lastMarker) throw new Error('Hermes has not opened its terminal yet. Open Terminal for details or try again.')
    }
    if (opened || this.state === 'working') await screen.drawn(this.context.loadMs, Math.max(25_000, this.context.loadMs))
    checkScreen()
    if (asks()) throw new Error('It waits for you on its screen. Reply when that is answered.')
    if (this.state !== 'working') {
      // A screen that was just opened prints with long pauses: it is given a longer quiet than a program that draws at once.
      await screen.settled(1_500, 20_000)
      checkScreen()
      if (asks()) throw new Error('It waits for you on its screen. Reply when that is answered.')
    }
    if (this.state === 'working') {
      // No turn begins that its title could show: the words steer the turn that works, and it goes on.
      await screen.submit(words)
      checkScreen()
      return
    }
    const before = this.busyMarks
    this.checkedOutput = screen.read().end
    await screen.submit(words)
    checkScreen()
    // At work from now: the idle screen that shows first is not the end of this turn.
    this.sawBusy = false
    this.turnOpen = false
    this.holdUntil = Date.now() + BEGIN_MS
    this.stopped = false
    this.setBase('working')
    // Hermes sets its window title to busy when a turn starts. A reply it did not take (its prompt was not ready for Enter) is
    // pressed again, twice at most, and told in words when it is still not taken: its words are on its screen.
    for (let press = 0; ; press++) {
      const took = await this.took(screen, before)
      checkScreen()
      if (took) return
      if (press >= 2) {
        this.holdUntil = 0
        if (this.screenTask === screen) this.setBase(this.stopped ? 'stopped' : 'idle')
        throw new Error('Hermes did not take the reply. Its words are on its screen: pick Session and press Enter there.')
      }
      screen.write('\r')
    }
  }

  /** Whether a turn began since `before`: the window title went to busy. Waits a while for it to. */
  private async took(screen: HermesScreen, before: number): Promise<boolean> {
    for (let waited = 0; this.screenTask === screen && waited < this.context.takeMs; waited += 50) {
      if (this.busyMarks > before) return true
      await new Promise((resolve) => setTimeout(resolve, 50))
    }
    return this.busyMarks > before
  }

  /**
   * Ctrl+C on its screen: Hermes ends the turn, and the command it runs, as in a terminal. A closed screen is opened first, and
   * Ctrl+C is pressed only if it then says the session works: on a screen that is idle it would only start to leave it.
   */
  async stop(): Promise<void> {
    if (!this.screenTask) {
      const told = new Promise<void>((resolve) => {
        this.markedOnce = resolve
        setTimeout(resolve, SAYS_MS).unref?.()
      })
      await this.show()
      await told
    }
    if (this.state !== 'working' && this.state !== 'waiting') return
    this.stopped = true
    this.screenTask?.write('\x03')
    this.setBase('stopped')
  }

  /** Hermes ends the command with the turn, so there is nothing left for a second press. */
  async endCommands(): Promise<number> {
    return 0
  }

  /** Lets go of the screen. The session goes on in Hermes, and Togle no longer hears it. */
  async close(): Promise<void> {
    await this.hide()
    this.emit({ type: 'ended', reason: 'closed' })
  }
}

const NAMES = 'names.json'
/** The most names that are remembered. */
const KEEP_NAMES = 200
/** The name Togle gives a session it starts, which is also the id of its task. */
const STARTED_NAME = /^togle-[0-9a-f]{8}$/
const SESSION_WORD = /^[\w][\w.:-]{0,200}$/
/** How long a session's model and effort are taken as they were last read, in milliseconds (reading them is a Python program). */
const MODEL_KEPT_MS = 60_000

export class HermesBackend implements Backend {
  get shellContext() { return { env: this.options.env, wrapCommand: this.options.wrapCommand } }

  readonly runner = 'hermes' as const
  readonly screens = true
  private readonly tasks = new Set<HermesTask>()
  private cache: { at: number; rows: StoredRow[] } | null = null
  /** Hermes asked for its list again, behind the list it gave last. */
  private asking: Promise<void> | null = null
  private closed = false
  private resolved?: Promise<TaskContext>
  /** The name each session Togle started was started with, and the id Hermes gave it. */
  private readonly names = new Map<string, string>()
  /** The conversation of the sessions asked for lately, by the id Hermes gave, and when it was read. */
  private readonly conversations = new Map<string, { at: number; running?: Promise<LogEntry[] | null>; entries: LogEntry[] | null; details: Map<string, string> }>()
  private readonly sessionExports = new Map<string, Promise<unknown | null>>()
  /** The model and the effort each session was last seen with (from its last export), and when: asked again only after a while. */
  private readonly modelSeen = new Map<string, { at: number; info: ModelInfo | null }>()
  private readonly planWindows = new Map<string, UsageWindow[]>()
  private loaded?: Promise<void>

  constructor(private readonly options: HermesOptions) {}

  async limits() {
    const [program, ...prefix] = await this.command()
    const env = this.options.env ?? process.env
    const file = hermesUsageFile(env, !!this.options.command)
    const read = async (provider?: string) => {
      const status = await exec(program, [...prefix, 'usage', '--json', ...(provider ? ['--provider', provider] : [])], { env, timeout: 20_000 })
      if (status.ok) {
        const reply = JSON.parse(status.out)
        const key = typeof reply.provider === 'string' ? reply.provider : provider
        return { key, windows: hermesPlan(reply).map(window => key ? { ...window, provider: hermesProviderName(key) } : window) }
      }
      if (/No account usage available for provider/i.test(status.text)) return { key: provider, windows: [] }
      throw new Error('Hermes limits are unavailable')
    }
    const [current, providers] = await Promise.all([read().catch(() => undefined), hermesUsageDb(file, hermesMeterProviders)])
    const requested = new Set(providers ?? [])
    for (const provider of this.planWindows.keys()) if (provider) requested.add(provider)
    if (current?.key) requested.delete(current.key)
    const others = await Promise.allSettled([...requested].map(p => read(p)))
    if (!current && !others.some(r => r.status === 'fulfilled')) throw new Error('Hermes limits are unavailable')
    const remember = ({ key, windows }: { key: string | undefined; windows: UsageWindow[] }): void => {
      if (windows.length) this.planWindows.set(key ?? '', windows)
      else this.planWindows.delete(key ?? '')
    }
    if (current) remember(current)
    for (const result of others) if (result.status === 'fulfilled') remember(result.value)
    return [...this.planWindows.values()].flat()
  }

  async usage(id?: string): Promise<RunnerUsage> {
    const env = this.options.env ?? process.env
    if (id !== undefined) await this.ready()
    const real = id === undefined ? undefined : this.sessionOf(id)
    if (real !== undefined && !SESSION_WORD.test(real)) return { kind: 'unavailable', reason: 'unsupported' }
    const meters = await hermesUsageDb(hermesUsageFile(env, !!this.options.command), db => hermesMeters(db, real))
    if (meters) return meters
    if (real !== undefined) {
      return hermesSessionUsage(await this.exportSession(real, await this.command()), real)
    }
    const [program, ...prefix] = await this.command()
    const days = String(Math.ceil(Date.now() / 86_400_000))
    const history = await exec(program, [...prefix, 'insights', '--days', days], { env, timeout: 20_000 })
    return history.ok ? hermesHistoryUsage(history.out) : { kind: 'unavailable', reason: 'temporary' }
  }

  private async command(): Promise<string[]> {
    if (this.options.command?.length) return this.options.wrapCommand?.(this.options.command) ?? this.options.command
    const found = await findHermes(this.options.wrapCommand)
    if (!found) throw new Error('Hermes is not installed on this computer.')
    return this.options.wrapCommand?.([found]) ?? [found]
  }

  private exportSession(id: string, command: string[]): Promise<unknown | null> {
    const pending = this.sessionExports.get(id)
    if (pending) return pending
    const reading = exported(command, this.options.env ?? process.env, id).finally(() => { this.sessionExports.delete(id) })
    this.sessionExports.set(id, reading)
    return reading
  }

  private context(): Promise<TaskContext> {
    this.resolved ??= this.command().then((command) => ({
      command,
      env: this.options.env ?? process.env,
      told: this.options.told,
      look: () => {
        this.cache = null
      },
      find: (task) => this.locate(task),
      findMs: this.options.findMs ?? 3_000,
      takeMs: this.options.takeMs ?? 5_000,
      loadMs: this.options.loadMs ?? 6_000
    }))
    this.resolved.catch(() => {
      this.resolved = undefined
    })
    return this.resolved
  }

  /** Show Hermes's model picker before starting a session. Never pass task
   * text, run a shell, or send its output to the normal task stream. */
  async setupHermes(output: (chunk: TerminalChunk) => void, checkAccess?: () => void): Promise<TaskHandle> {
    const [pty, context] = await Promise.all([loadPty(), this.context()])
    if (!pty || this.closed) throw new Error('The Hermes provider picker is unavailable.')
    const [program, ...prefix] = context.command
    const args = [...prefix, 'model', '--no-browser']
    const home = os.homedir()
    checkAccess?.()
    const terminal = openTerminal(pty, program, args, home, screenEnv(context.env))
    return new TerminalTask(this.runner, 'setup-' + randomBytes(12).toString('hex'), 'Choose a provider', home,
      'Hermes', terminal, undefined, output, () => {})
  }

  async detect(): Promise<Detected> {
    const command = this.options.command?.length ? this.options.command : [await findHermes(this.options.wrapCommand)].filter((found): found is string => !!found)
    if (!command.length) return { installed: false }
    const words = [...command, '--version']
    const [program, ...args] = this.options.wrapCommand?.(words) ?? words
    const version = (await lines(program, args))[0]
    return { installed: true, command: command[0], ...(version ? { version } : {}) }
  }

  // ---- What Hermes lists ----

  /**
   * The sessions Hermes keeps that came from a terminal or a screen (not its messaging platforms or its scheduled jobs): one list
   * is asked for each source (see `SCREEN_SOURCES`), at the same time, and the sessions are put together, newest first.
   */
  private async stored(sources: readonly string[] = SCREEN_SOURCES): Promise<StoredRow[]> {
    const command = await this.command()
    const env = this.options.env ?? process.env
    const asked = await Promise.all(sources.map((source) => exec(command[0], [...command.slice(1), 'sessions', 'list', '--source', source, '--limit', '60'], { env })))
    const seen = new Set<string>()
    return asked
      .flatMap((out) => (out.ok ? parseSessionList(out.out) : []))
      .filter((row) => !seen.has(row.id) && !!seen.add(row.id))
      .sort((a, b) => b.updatedAt - a.updatedAt)
  }

  /** Asks Hermes for its list behind the one it gave last: once at a time, and not kept if the list was dropped meanwhile. */
  private askAgain(): void {
    if (this.asking) return
    const kept = this.cache
    this.asking = this.stored()
      .then((rows) => {
        if (this.cache === kept && !this.closed) this.cache = { at: Date.now(), rows }
      })
      .catch(() => undefined)
      .finally(() => {
        this.asking = null
      })
  }

  async list(): Promise<TaskInfo[]> {
    await this.ready()
    const live = [...this.tasks].filter((task) => task.id)
    // Asking Hermes for its list starts two Python programs (about two seconds): it is asked again after a while, or when
    // something changed. Once it has answered, the list it gave is used while it is asked again behind it, so that the list of
    // tasks does not wait two seconds each time. When something changed (no list kept), it is waited for.
    const maxAge = this.options.cacheMs ?? 20_000
    if (!this.cache || (maxAge <= 0 && Date.now() - this.cache.at > maxAge)) {
      this.cache = { at: Date.now(), rows: await this.stored().catch(() => [] as StoredRow[]) }
    } else if (Date.now() - this.cache.at > maxAge) this.askAgain()
    const mine = new Set(live.map((task) => task.real).filter((id): id is string => !!id))
    // A session Togle started is listed under the name it was started with, as its task was: a to-do line that names the task finds it.
    const startedAs = new Map([...this.names].map(([name, id]) => [id, name]))
    const found: TaskInfo[] = this.cache.rows
      // A session that a task of Togle's runs is that task, and not a second row.
      .filter((row) => !mine.has(row.id))
      // One that never got a message has no words (no title, no start of a first message): there is nothing in it to open.
      .filter((row) => !!row.title || !!row.preview)
      .map((row): TaskInfo => {
        const title = row.title || row.workspace || 'Hermes task'
        const asked = row.preview ? askedLine(row.preview, title) : undefined
        return { id: startedAs.get(row.id) ?? row.id, runner: 'hermes', title, ...(asked ? { asked } : {}), folder: '', state: 'idle', updatedAt: row.updatedAt }
      })
    for (const task of live) {
      found.push({ id: task.id as string, runner: 'hermes', title: task.title || 'Hermes task', folder: task.folder, state: task.state, updatedAt: Date.now(), job: task.job, ...(task.waitingFor ? { waitingFor: task.waitingFor } : {}) })
    }
    return found.sort((a, b) => b.updatedAt - a.updatedAt)
  }

  /**
   * A session's conversation as Hermes keeps it, for the Chat view: what was asked, what Hermes said, the commands it ran and the
   * files it changed. Hermes is asked with `sessions export`, which starts a Python program and takes a second or two, so a session
   * is asked for again only after a while. Null when Hermes has no such session or the export cannot be read.
   */
  async history(id: string, all: boolean): Promise<TaskHistory | null> {
    await this.ready()
    const real = this.sessionOf(id)
    if (!SESSION_WORD.test(real)) return null
    const held = this.conversations.get(real)
    if (held && (held.running || Date.now() - held.at < (this.options.historyMs ?? 8_000))) {
      const entries = held.running ? await held.running : held.entries
      return entries ? lastTurns(entries, all) : null
    }
    const command = await this.command()
    // What is kept is the conversation as entries, never the export: an export holds every row of the session, 25 MB for the biggest here.
    // With the entries, what their steps hold to be opened (what a command printed, a thought's words): kept as long as they are.
    const details = new Map<string, string>()
    const running = this.exportSession(real, command).then((session) => {
      // The same export says which model and effort the session has: kept, so that the status line does not ask for it again.
      if (session) this.seen(real, hermesModel(session))
      return session ? hermesEntries(session, details) : null
    })
    const entry: { at: number; running?: Promise<LogEntry[] | null>; entries: LogEntry[] | null; details: Map<string, string> } = { at: Date.now(), running, entries: null, details }
    this.conversations.set(real, entry)
    const entries = await running
    entry.running = undefined
    entry.entries = entries
    entry.at = Date.now()
    // Only a few sessions are kept.
    while (this.conversations.size > 4) this.conversations.delete(this.conversations.keys().next().value as string)
    return entries ? lastTurns(entries, all) : null
  }

  /** What a step of that conversation holds (what a command printed, a thought's words), as the session's last export gave it. */
  async step(id: string, more: string): Promise<StepDetail | null> {
    const raw = this.conversations.get(this.sessionOf(id))?.details.get(more)
    return isFileKey(more) ? diffOf(raw) : detailOf(raw)
  }

  private seen(session: string, info: ModelInfo | null): void {
    this.modelSeen.delete(session)
    this.modelSeen.set(session, { at: Date.now(), info })
    while (this.modelSeen.size > 8) this.modelSeen.delete(this.modelSeen.keys().next().value as string)
  }

  /**
   * The model and the effort a session runs on, from its export (the session's `model`, and the effort in its `model_config`). An export starts a
   * Python program and takes a second or two, so it is asked for again only after a minute, and the conversation's own export, when Chat reads
   * one, answers it too. Null when Hermes has no such session or tells neither.
   */
  async modelOf(id: string): Promise<ModelInfo | null> {
    await this.ready()
    const real = this.sessionOf(id)
    if (!SESSION_WORD.test(real)) return null
    const seen = this.modelSeen.get(real)
    if (seen && Date.now() - seen.at < MODEL_KEPT_MS) return seen.info
    const session = await this.exportSession(real, await this.command())
    const info = session ? hermesModel(session) : null
    this.seen(real, info)
    return info
  }

  /** A session by the id Hermes knows it by: one Togle started has the name it was started with as its id here. */
  private sessionOf(id: string): string {
    return this.names.get(id) ?? [...this.tasks].find((task) => task.id === id)?.real ?? id
  }

  /** Finds the id Hermes gave a session Togle started, by the name it was started with, and gives it the name of the person's words. */
  private async locate(task: HermesTask): Promise<void> {
    if (!task.id || task.real) return
    // Not asked by folder: a session whose first turn failed (its model did not answer) is in the list with no folder at all.
    // Only where a session Togle starts is kept (`hermes chat`), so that this costs two of Hermes's programs and not four.
    const rows = await this.stored(STARTED_SOURCES).catch(() => [] as StoredRow[])
    const row = rows.find((candidate) => candidate.title.startsWith(task.id as string))
    if (!row) return
    const command = await this.command()
    // The person's own words as its name, so that Hermes's own list reads as Togle's does. Hermes keeps one session to a name
    // (the rename then ends with an error): a name that is taken is tried again with a number, as Hermes does itself ("#2").
    if (task.title) {
      const words = task.title.slice(0, 110)
      for (let n = 1; n <= 5; n++) {
        const named = await exec(command[0], [...command.slice(1), 'sessions', 'rename', row.id, n === 1 ? words : `${words} #${n}`], { env: this.options.env ?? process.env })
        if (named.ok) break
      }
    }
    task.real = row.id
    this.cache = null
    await this.remember(task.id, row.id)
  }

  // ---- What is kept between runs ----

  private ready(): Promise<void> {
    this.loaded ??= (async () => {
      if (!this.options.keep) return
      try {
        const saved = JSON.parse(await fs.readFile(path.join(this.options.keep, NAMES), 'utf8')) as { names?: unknown }
        for (const item of Array.isArray(saved.names) ? (saved.names as unknown[]) : []) {
          const { name, id } = (item ?? {}) as { name?: unknown; id?: unknown }
          if (typeof name === 'string' && typeof id === 'string' && STARTED_NAME.test(name) && SESSION_WORD.test(id)) this.names.set(name, id)
        }
      } catch {
        // Nothing was kept yet, or what was kept cannot be read: Togle starts without it.
      }
    })()
    return this.loaded
  }

  private async remember(name: string, id: string): Promise<void> {
    await this.ready()
    this.names.delete(name)
    this.names.set(name, id)
    // The oldest are let go of when there are many.
    for (const old of [...this.names.keys()].slice(0, Math.max(0, this.names.size - KEEP_NAMES))) this.names.delete(old)
    // A write that fails is only not kept: after a restart the task is listed under the id Hermes gave it.
    const keep = this.options.keep
    if (keep) await keepJson(path.join(keep, NAMES), { names: [...this.names].map(([kept, session]) => ({ name: kept, id: session })) })
  }

  // ---- Starting and opening ----

  async start(options: StartOptions): Promise<TaskHandle> {
    if (this.closed) throw new Error('Hermes is closed.')
    if (options.prompt.length > MOST_WORDS) throw new Error('That is too long to start a task with. Put the words in a file, and ask the task to read it.')
    const context = await this.context()
    options.checkAccess?.()
    // A name of its own: Hermes would open a session that already has the name instead of starting one.
    const name = `togle-${randomBytes(4).toString('hex')}`
    const title = options.title?.trim() || compactLine(options.prompt)
    const task = new HermesTask(context, name, title, options.folder, { words: options.prompt })
    this.tasks.add(task)
    try {
      await task.show(options.checkAccess)
    } catch (error) {
      this.tasks.delete(task)
      throw error
    }
    return task
  }

  async resume(id: string, options: ResumeOptions = {}): Promise<TaskHandle> {
    if (this.closed) throw new Error('Hermes is closed.')
    // A session id or name is handed to Hermes as a word of its command: one that could be read as a flag is not one.
    if (!SESSION_WORD.test(id)) throw new Error('That is not a session Hermes knows.')
    const context = await this.context()
    await this.ready()
    // A session Togle started is listed under the name it was started with, and that name opens the session Hermes gave it.
    const session = this.names.get(id) ?? id
    const find = (): HermesTask | undefined => [...this.tasks].find((task) => task.job === id || task.id === id || task.real === session)
    let known = find()
    if (!known) {
      const stored = (await this.stored().catch(() => [] as StoredRow[])).find((row) => row.id === session)
      // Another open of the same session may have finished while the list was read: one session, one task, one screen.
      known = find()
      if (!known) return this.opened(context, id, session, stored?.title || 'Hermes task', options)
    }
    await known.show()
    return known
  }

  private async opened(context: TaskContext, id: string, session: string, title: string, options: ResumeOptions): Promise<HermesTask> {
    const task = new HermesTask(context, id, title, options.folder ?? '')
    task.real = session
    this.tasks.add(task)
    try {
      await task.show()
    } catch (error) {
      this.tasks.delete(task)
      throw error
    }
    return task
  }

  /** Stops using Hermes. The sessions go on in its gateway: only the screens close here. */
  async close(): Promise<void> {
    this.closed = true
    await Promise.all([...this.tasks].map((task) => task.close()))
    this.tasks.clear()
  }
}
