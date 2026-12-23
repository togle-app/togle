// The sessions Claude Code keeps on this PC, for the Agents list: one JSON line per message under ~/.claude/projects, and
// the same in the folder of each other account it is used with (~/.claude-work). Read from the files Claude Code writes as
// it goes, never its sign-in; only the start and the end of each file, for its id, folder, title and what was asked.
// Keys and passwords in a title are taken out.
import { createHash } from 'node:crypto'
import { createReadStream, promises as fs } from 'node:fs'
import type { AgentQueuedPrompt, LogEntry, ModelInfo, PlanItem, StepKind, TaskHistory } from '@shared/runner'
import { chatReply, RECORD_WORDS_MOST as WORDS_MOST } from '@shared/chat'
import { tidyPlan } from '@shared/plan-items'
import { transcriptKey, claudeHomes, claudeTranscriptFiles, claudeTranscriptId, findClaudeTranscript } from './claude-transcripts'
import { addedLines } from './file-changes'
import { lastTurns } from './history-turns'
import { isRecord as isObject, text as str, type JsonRecord as Json } from './jsonrpc'
import { claudeFormat, claudeRow } from './session-formats/claude'
import { contentBlocks, contentText, escapePattern, formatPattern } from './session-formats/reader'
import { askedLine, oneLine, withoutSecrets } from './session-text'

/**
 * A session in the list: its id, its title (the one Claude Code or the person gave it, else what was asked first), what was
 * asked first when the title is something else, where it worked, when it last changed.
 */
export interface ClaudeSession {
  id: string
  title: string
  asked?: string
  cwd?: string
  updatedAt: number
}

type SessionEntry = ClaudeSession | { id: string; nonInteractive: true }

// The newest sessions looked at.
const SCANNED = 200
// Read from each end of a session file: its start (the folder, what was asked first) and its end (its title as it is now).
// A line can be longer than this (a pasted picture): its title is then looked for further back, up to the last of these.
const HEAD_BYTES = 64 * 1024
const TAIL_BYTES = [64 * 1024, 1024 * 1024, 4 * 1024 * 1024]
// When no request is in the head read (its first is longer: pictures pasted into it), how far further it's looked for,
// and the longest line read for it.
const START_BYTES = 64 * 1048576
const LONGEST_LINE = 24 * 1048576
const TITLE_CHARS = 90

// ---- Reading a session's lines ----

const parse = (line: string): Json | null => {
  if (!line || line[0] !== '{') return null
  try {
    const value: unknown = JSON.parse(line)
    return isObject(value) ? claudeRow(value) : null
  } catch {
    return null
  }
}

// What Claude Code adds to a message of theirs: reminders, a command's own output, notices of work done meanwhile.
const INJECTED = formatPattern(claudeFormat.text.injected)
const NOT_SAID = formatPattern(claudeFormat.text.ignoredReply)
// Claude Code queues subagent messages in this envelope without separate sender metadata.
const AGENT_MESSAGE_OPEN = formatPattern(claudeFormat.text.helperMessageStart)
const COMMAND_ARGS = formatPattern(claudeFormat.text.commandArgs)
const COMMAND_NAME = formatPattern(claudeFormat.text.commandName)
const PASTE_TAGS = formatPattern(claudeFormat.text.pasteTags)
/**
 * Pasted text as Claude Code writes it into what the person said: between two tags that carry the same id, with a line break of its own after
 * the opening tag and before the closing one, and blank lines around the whole (seen on 2.1.318 to 2.1.329: two or three line breaks before
 * the opening tag, one or two after the closing one). The tags and those line breaks are Claude Code's own; the person typed none of them.
 *
 * A long line that arrives in one burst counts as pasted too, cut where its input happened to fill (every 1,024 bytes): a 2,700-character
 * reply typed from Chat was recorded as two such blocks and a typed end, the first cut inside a word ("a dire", then "ct route"). Read with
 * the line breaks left in, that word was broken in the conversation, and the message no longer had the words that were sent, so Chat showed
 * it twice: once from the record, and once as the message it had sent and never found there.
 */
const PASTED = formatPattern(claudeFormat.text.pasted)
/**
 * A message without the paste tags. Pasted text of one line is part of the line it went into, and is put back there with nothing added:
 * a line typed in one burst reads as it was typed. Pasted text of several lines (a log, a file) stands on lines of its own.
 */
const withoutPasteTags = (text: string): string =>
  text.replace(PASTED, (_whole, _id: string, pasted: string) => (pasted.includes('\n') ? `\n${pasted}\n` : pasted)).replace(PASTE_TAGS, '')
/**
 * What they wrote in a message, without what Claude Code added to it. A command they ran with words after it stays as
 * they typed it ("/fix-issue SSO login fails"): the words are what they asked.
 */
const theirWords = (text: string): string => {
  if (AGENT_MESSAGE_OPEN.test(text.trimStart()) && text.trimEnd().endsWith(claudeFormat.text.helperMessageEnd)) return ''
  const args = COMMAND_ARGS.exec(text)?.[1].trim()
  const name = COMMAND_NAME.exec(text)?.[1]
  const typed = args ? `${name ? `${name.startsWith('/') ? name : `/${name}`} ` : ''}${args}` : ''
  const rest = withoutPasteTags(text.replace(INJECTED, ''))
    .trim()
    .replace(NOT_SAID, '')
  return typed && rest ? `${typed}\n${rest}` : typed || rest
}

/** The text blocks of a Claude message. */
function textOf(content: unknown): string {
  return contentText(content, claudeFormat.read.block, '\n\n')
}

function blocksOf(content: unknown): Json[] {
  return contentBlocks(content, claudeFormat.read.block)
}

/** A Claude Code line that's their own message (not a tool's result, an added notice, or a helper agent's). */
function said(r: Json): boolean {
  if (r.type !== 'user' || r.isMeta || r.isSidechain || r.isCompactSummary || !isObject(r.message)) return false
  if (isObject(r.origin) && claudeFormat.read.origin(r.origin).kind !== 'human') return false
  return !!theirWords(textOf(r.message.content)) || blocksOf(r.message.content).some(pictureSource)
}

/**
 * A message typed while Claude Code is working waits in its queue (a "queue-operation" line). When the turn takes it in, Claude Code
 * writes it as an attachment (a "queued_command") with no message line of its own, so it is not among their messages. A finished
 * task or another session sends the same way: those are not theirs.
 */
function queuedCommand(r: Json): { words: string; theirs: boolean } | null {
  const queued = claudeFormat.read.attachment(r.attachment)
  if (r.type !== 'attachment' || queued.type !== 'queued_command') return null
  const theirs = (queued.commandMode === undefined || queued.commandMode === 'prompt') &&
    (!isObject(queued.origin) || claudeFormat.read.origin(queued.origin).kind === 'human')
  return { words: theirWords(textOf(queued.prompt)), theirs }
}

/** Lines of one end of a file: whole lines only (the cut one at the edge is left out). */
async function readEnd(file: string, size: number, from: 'head' | 'tail', bytes: number): Promise<{ lines: string[]; raw: string }> {
  const handle = await fs.open(file, 'r')
  try {
    const length = Math.min(size, bytes)
    const buf = Buffer.alloc(length)
    await handle.read(buf, 0, length, from === 'head' ? 0 : size - length)
    // Without a byte order mark before its first line, which would hide that line.
    const raw = buf.toString('utf8').replace(/^﻿/, '')
    const lines = raw.split('\n')
    if (length < size) {
      if (from === 'head') lines.pop()
      else lines.shift()
    }
    return { lines, raw }
  } finally {
    await handle.close()
  }
}

/**
 * The whole lines of a file's start, as far as `bytes` into it, without any longer than `longest`: for a session whose
 * first request is longer than its head read (a picture pasted into it goes in as text), so it isn't missed.
 */
async function startLines(file: string, bytes: number, longest: number): Promise<string[]> {
  const lines: string[] = []
  let partial: Buffer[] = []
  let partialBytes = 0
  let skipping = false
  let read = 0
  const stream = createReadStream(file, { highWaterMark: 1 << 20 })
  try {
    for await (const chunk of stream as AsyncIterable<Buffer>) {
      read += chunk.length
      let from = 0
      for (let i = chunk.indexOf(10); i >= 0; i = chunk.indexOf(10, from)) {
        if (!skipping) lines.push(Buffer.concat([...partial, chunk.subarray(from, i)]).toString('utf8').replace(/^﻿/, ''))
        partial = []
        partialBytes = 0
        skipping = false
        from = i + 1
      }
      if (!skipping) {
        partial.push(chunk.subarray(from))
        partialBytes += chunk.length - from
        if (partialBytes > longest) {
          skipping = true
          partial = []
        }
      }
      if (read >= bytes) break
    }
  } finally {
    stream.destroy()
  }
  return lines
}

function titleFields(names: readonly string[]): RegExp {
  const fields = names.map(name => escapePattern(JSON.stringify(name))).join('|')
  return new RegExp(`(?:${fields || '(?!)'})\\s*:\\s*"((?:[^"\\\\]|\\\\.){1,2000})"`, 'g')
}

/** The last matching title in raw text, even in a line too long to read whole. */
function lastTitle(raw: string, pattern: RegExp): string {
  let last = ''
  for (const m of raw.matchAll(pattern)) last = m[1]
  if (!last) return ''
  try {
    return String(JSON.parse(`"${last}"`))
  } catch {
    return ''
  }
}

// The title Claude Code keeps writing as a session goes on, and the one they gave it (/rename); older versions wrote a
// summary line.
const CLAUDE_TITLE = formatPattern(claudeFormat.titles.foundInTail)
const SUMMARY = formatPattern(claudeFormat.titles.summary)
const CUSTOM_TITLE = titleFields(claudeFormat.titles.customFields)
const GENERATED_TITLE = titleFields(claudeFormat.titles.generatedFields)
const customTitle = (raw: string): string => lastTitle(raw, CUSTOM_TITLE)
const titleIn = (raw: string): string => lastTitle(raw, GENERATED_TITLE) || lastTitle(raw, SUMMARY)

const SDK_ENTRYPOINT = formatPattern(claudeFormat.text.sdkEntrypoint)
const SESSION_FILE_ID = formatPattern(claudeFormat.storage.sessionId)

/** Which session it was, where it worked, and how its own first prompt was given. */
function claudeStart(lines: string[], file: string) {
  const name = claudeTranscriptId(file)
  const named = SESSION_FILE_ID.test(name)
  const start = { id: name, cwd: undefined as string | undefined, first: '', entrypoint: '', sidechain: false, interactive: false }
  for (const line of lines) {
    const r = parse(line)
    if (!r) continue
    const session = str(r.sessionId)
    // A fork can carry prompts from the original conversation in its own file.
    if (named && session && session !== name) continue
    if (session) start.id = session
    if (r.isSidechain === true) {
      start.sidechain = true
      continue
    }
    if (!start.cwd && str(r.cwd)) start.cwd = str(r.cwd)
    const entrypoint = str(r.entrypoint)
    if (!start.first && !start.entrypoint && SDK_ENTRYPOINT.test(entrypoint)) start.entrypoint = entrypoint
    if (said(r)) {
      if (!start.first) {
        start.first = theirWords(textOf((r.message as Json).content))
        start.entrypoint = entrypoint || start.entrypoint
      }
      if (entrypoint && !SDK_ENTRYPOINT.test(entrypoint)) start.interactive = true
    }
    if (start.cwd && start.first && (!SDK_ENTRYPOINT.test(start.entrypoint) || start.interactive)) break
  }
  return start
}

async function entryOf(file: string, size: number, mtime: number): Promise<SessionEntry | null> {
  const head = await readEnd(file, size, 'head', HEAD_BYTES)
  let tail = head
  for (const bytes of TAIL_BYTES) {
    if (size <= HEAD_BYTES) break
    tail = await readEnd(file, size, 'tail', bytes)
    if (CLAUDE_TITLE.test(tail.raw) || bytes >= size) break
  }
  let start = claudeStart(head.lines, file)
  // Its first request longer than the head read (a picture pasted into it): read further, line by line.
  if (!start.first && size > HEAD_BYTES) start = claudeStart(await startLines(file, START_BYTES, LONGEST_LINE), file)
  // A helper can be listed as a live session even when its file has only sidechain messages.
  const automated = SDK_ENTRYPOINT.test(start.entrypoint) || (start.sidechain && !start.first)
  if (automated && !start.interactive && !tail.lines.some(line => {
    const row = parse(line)
    const entrypoint = str(row?.entrypoint)
    return row?.sessionId === start.id && !!entrypoint && !SDK_ENTRYPOINT.test(entrypoint) && said(row)
  })) return { id: start.id, nonInteractive: true }
  // A session where nothing was asked yet (opened and closed) is not listed.
  if (!start.first) return null
  // Its title as it is now: one they gave it (/rename), wherever it was written (Claude Code goes on writing its own
  // titles after it), else the one Claude Code wrote, else what was asked first.
  const title = oneLine(withoutSecrets((customTitle(tail.raw) || customTitle(head.raw) || titleIn(tail.raw) || titleIn(head.raw) || start.first).slice(0, 2000)), TITLE_CHARS)
  const asked = askedLine(start.first, title)
  return { id: start.id, title, ...(asked ? { asked } : {}), cwd: start.cwd, updatedAt: mtime }
}

// List entries by file, as long as the file is the same: a list asked for again reads only what changed.
const entries = new Map<string, { stamp: string; entry: SessionEntry | null }>()

/** A stopped interactive job can leave a session file containing only its title and agent name. */
export async function claudeTitleOnlySessions(home: string, ids: ReadonlySet<string>): Promise<Set<string>> {
  const titles = new Set<string>()
  const other = new Set<string>()
  for (const file of await claudeTranscriptFiles(home)) {
    const id = claudeTranscriptId(file)
    if (!ids.has(id)) continue
    const stat = await fs.stat(file).catch(() => null)
    const transcript = stat && stat.size > 0 && stat.size <= HEAD_BYTES
      ? await readEnd(file, stat.size, 'head', HEAD_BYTES).catch(() => null) : null
    const lines = transcript?.lines.filter(line => line.trim())
    if (lines?.length && lines.every(line => {
      const row = parse(line)
      return row?.sessionId === id && (row.type === 'agent-name' || row.type === 'ai-title' || row.type === 'custom-title')
    })) titles.add(id)
    else other.add(id)
  }
  for (const id of other) titles.delete(id)
  return titles
}

/**
 * What Claude Code said last in a session, in words: the text of the last answer it wrote (not a tool it used), for the
 * notice that a task finished. Read from the end of the session's file, with keys and passwords taken out. Empty when it
 * has said nothing, or the file is not there.
 */
export async function claudeLastSaid(id: string): Promise<string> {
  const found = await findClaudeTranscript(id)
  if (!found) return ''
  const { file, stat: { size } } = found
  for (const bytes of TAIL_BYTES) {
    const tail = await readEnd(file, size, 'tail', bytes).catch(() => null)
    if (!tail) return ''
    for (const line of tail.lines.slice().reverse()) {
      const r = parse(line)
      if (!r || r.isSidechain) continue
      if (said(r)) return ''
      if (r.type !== 'assistant' || !isObject(r.message)) continue
      // An interrupted tool call can leave an update as the last text in the transcript.
      if (r.message.stopReason === 'progress' || blocksOf(r.message.content).some(block => block.type === 'tool_use')) return ''
      const words = textOf(r.message.content).trim()
      if (words) return withoutSecrets(words).slice(0, 2000)
    }
    if (bytes >= size) break
  }
  return ''
}

/**
 * What Claude Code writes in the session's file when the person picks a model on its screen (/model): the line its screen shows, and nothing
 * else (no id, no record of its own). Seen on 2.1.312 to 2.1.329, in 36 picks: "Set model to `Fable 5.2` and saved as your default for new
 * sessions", with " · `max` effort for this session only" after it when an effort was picked too, or " · effort stays max (set by
 * CLAUDE_CODE_EFFORT_LEVEL); xhigh is saved" when a setting holds the effort; the default row reads "`Fable 5.2 (default)`". "Kept model as …"
 * is no pick. In each of the 36 the next answer used that model, and that effort where one was said.
 */
const MODEL_PICKED = formatPattern(claudeFormat.text.modelPicked)

/**
 * The model the person picked with this line of the session's file, and the effort when the line says one; null for any other line. The line is
 * the command's output and nothing else: as a message whose whole content is that output, or as a system line of a local command (both are
 * written). Words that only quote it (what they typed, what a tool printed) are not it.
 */
function modelPicked(r: Json): ModelInfo | null {
  const text = r.type === 'system' && r.subtype === 'local_command' ? str(r.content) : r.type === 'user' && isObject(r.message) ? textOf(r.message.content) : ''
  if (!text) return null
  // (Without the color codes a screen's line may carry.)
  const said = MODEL_PICKED.exec(text.replace(/\x1b\[[0-?]*[ -/]*[@-~]/g, '').trim())
  const model = said?.[1].replace(/\s*\(default\)\s*$/i, '').trim()
  if (!said || !model) return null
  const effort = /`([A-Za-z][\w-]*)` effort\b/.exec(said[2])?.[1] ?? /\beffort stays ([A-Za-z][\w-]*)/.exec(said[2])?.[1]
  return { model, ...(effort ? { effort: effort.toLowerCase() } : {}) }
}

// What each session's file said last, with the size and the time of the file then: a file that has not changed since is not read again,
// so that asking every few seconds while a task is idle costs a look at the file and nothing more.
const modelsRead = new Map<string, { file: string; ino: number; size: number; mtimeMs: number; info: ModelInfo | null }>()

/**
 * The model and the effort a session works with now. Claude Code writes both on each answer it gives (the record's `message.model`, and `effort`
 * beside it), so the session's last answer says them. A model the person picked on its screen after that answer (/model) is not in any answer
 * yet: the line the pick left in the file says it, by the name Claude Code gives the model ("Fable 5.2"), with the effort when the line says
 * one; without one only the model is told, since the effort may follow the model. (It showed the model of the last answer until the next
 * one: "Sonnet 5.5" for a session just set to Fable 5.2.) What a helper agent answered with is left out, and so is an answer with no model of its
 * own ("<synthetic>"). Null when the session has no answer yet, or no file. Read from the end of the file only: it is cheap, whatever the
 * session's length, and a file that has not changed since it was read is not read again.
 */
export async function claudeModel(id: string): Promise<ModelInfo | null> {
  const found = await findClaudeTranscript(id)
  if (!found) return null
  const { file, stat: { ino, size, mtimeMs } } = found
  const before = modelsRead.get(transcriptKey(id))
  if (before?.file === file && before.ino === ino && before.size === size && before.mtimeMs === mtimeMs) return before.info
  const info = await modelAtEnd(file, size)
  if (info !== undefined) {
    modelsRead.delete(transcriptKey(id))
    modelsRead.set(transcriptKey(id), { file, ino, size, mtimeMs, info })
    while (modelsRead.size > 60) modelsRead.delete(modelsRead.keys().next().value as string)
  }
  return info ?? null
}

/** What the end of a session's file says of its model: the newest of its last answer and a model picked after it. Undefined when the file cannot be read. */
async function modelAtEnd(file: string, size: number): Promise<ModelInfo | null | undefined> {
  for (const bytes of TAIL_BYTES) {
    const tail = await readEnd(file, size, 'tail', bytes).catch(() => null)
    if (!tail) return undefined
    for (const line of tail.lines.slice().reverse()) {
      const r = parse(line)
      if (!r || r.isSidechain) continue
      // Met before any answer, from the end: it was picked after the last answer.
      const picked = modelPicked(r)
      if (picked) return picked
      if (r.type !== 'assistant' || !isObject(r.message)) continue
      const model = str(r.message.model)
      if (!model || model.startsWith('<')) continue
      const effort = str(r.effort) || str(r.perTurnEffort)
      const fast = claudeFormat.read.usage(r.message.usage).speed === 'fast'
      return { model, ...(effort ? { effort } : {}), ...(fast ? { fast } : {}) }
    }
    if (bytes >= size) break
  }
  return null
}

const COST_MARKERS = claudeFormat.records.row.values.type['cost-state'].map(kind => JSON.stringify(kind))

/** Claude's latest cost checkpoint is cumulative for this session. */
export async function claudeSessionCost(id: string): Promise<import('./usage').ReportedCost | undefined> {
  const found = await findClaudeTranscript(id)
  if (!found) return
  const { file, stat: { size } } = found
  for (const bytes of TAIL_BYTES) {
    const tail = await readEnd(file, size, 'tail', bytes)
    for (const line of tail.lines.reverse()) {
      if (!COST_MARKERS.some(marker => line.includes(marker))) continue
      const row = parse(line)
      if (row?.type !== 'cost-state' || row.sessionId !== id || typeof row.totalCostUSD !== 'number' || !Number.isFinite(row.totalCostUSD) || row.totalCostUSD < 0) continue
      return { currency: 'USD', amount: row.totalCostUSD, estimated: true, partial: row.hasUnknownModelCost === true }
    }
    if (bytes >= size) break
  }
}

// ---- A session's conversation, for the Chat view ----

// The recent read window and the smaller read for an earlier page. A run of metadata or a large record can need a wider seek.
const READ_MOST = 24 * 1048576
const PAGE_BYTES = 2 * 1048576
const PAGE_ENTRIES = 400
const COMMAND_MOST = 2_000
const ENTRIES_MOST = 8_000
const CONVERSATIONS_KEPT = 6
// The most files one run of reads names (the next read starts a new run), and the longest name of anything else it did.
const READS_MOST = 60
const NAME_MOST = 300
// The longest line read again for what a step holds (what a command printed, its thinking), and the most of that given back.
const DETAIL_LINE_MOST = 8 * 1048576
const DETAIL_MOST = 400_000
// A thought with no words kept is told only when it took this long, in milliseconds.
const THOUGHT_LEAST = 1_000
// What Claude Code writes as the result of a command that was refused or interrupted.
const REFUSED = formatPattern(claudeFormat.text.refused)
// What it writes when the person stopped it with Esc (Stop, here too): the command was run, and cut short: it is told as stopped, not as refused.
const INTERRUPTED = formatPattern(claudeFormat.text.interrupted)

/** Where a line is in a session's file, in bytes. */
interface Place {
  offset: number
  length: number
}

const CURSOR_MARK = Buffer.from('TGLCH1')
const CURSOR_PREFIX = CURSOR_MARK.toString('base64url')

// Keep the same 43-character cursor the desktop and phone already carry. Bind the position to this transcript incarnation.
function historyCursor(transcript: string, place: Place, row: number): string {
  const cursor = Buffer.alloc(32)
  CURSOR_MARK.copy(cursor)
  cursor.writeBigUInt64BE(BigInt(place.offset), 6)
  cursor.writeUInt32BE(place.length, 14)
  cursor.writeUInt32BE(row, 18)
  createHash('sha256').update(transcript).update(cursor.subarray(0, 22)).digest().copy(cursor, 22, 0, 10)
  return cursor.toString('base64url')
}

function historyPosition(transcript: string, before: string, size: number): (Place & { row: number }) | undefined {
  if (!/^[\w-]{43}$/.test(before)) return
  const cursor = Buffer.from(before, 'base64url')
  const offset = Number(cursor.readBigUInt64BE(6))
  const length = cursor.readUInt32BE(14)
  const row = cursor.readUInt32BE(18)
  if (!Number.isSafeInteger(offset) || offset + length > size || length > PICTURE_LINE_MOST || row > length) return
  const position = { offset, length, row }
  if (historyCursor(transcript, position, row) === before) return position
}

/** A tool that waits for its result: its entry when it has one, when it was called, and what it was. */
interface Waiting {
  entry?: LogEntry
  at: number
  tool: string
  /** For something put on the checklist: its words. */
  subject?: string
}

/** A thing on the checklist, and (once finished) which finished thing it was: later ones are kept when the list is tidied. */
interface ListedTask extends PlanItem {
  finished?: number
}

/** What is read of a session so far: its entries, and how far into its file. */
interface Conversation {
  transcript: string
  line: Place
  row: number
  entries: LogEntry[]
  /** Tools that wait for their result, by the id Claude Code gave the call. */
  tools: Map<string, Waiting>
  /** Where what a step holds is in the file (what a command printed, its thinking), by the key the step is opened with. */
  places: Map<string, Place>
  /** Its checklist as it stands, by the number Claude Code gave each thing on it. Tidied as it grows (see planned). */
  tasks: Map<string, ListedTask>
  /** How many things on it were finished, in all: the order in which they were. */
  finishedCount: number
  /** What they typed while Claude Code worked, that it has not taken in yet. Oldest first. */
  queued: AgentQueuedPrompt[]
  /** First complete record in the read window, used to continue across records without messages. */
  start: number
  /** Where in the file the next line starts. */
  offset: number
  /** Whether what came before was left out: a file longer than is read, or more entries than are kept. */
  cut: boolean
}

const newConversation = (transcript: string): Conversation => ({ transcript, line: { offset: 0, length: 0 }, row: 0,
  entries: [], tools: new Map(), places: new Map(), tasks: new Map(), finishedCount: 0, queued: [], start: 0, offset: 0, cut: false })

function push(state: Conversation, kind: LogEntry['kind'], text: string, at: number, more: Partial<LogEntry> = {}): LogEntry {
  // Each row's ordinal fits within the byte length of its JSON record. Appending or re-reading a slice preserves its ID.
  const entry: LogEntry = { id: state.line.offset + state.row + 1, at, kind, text, ...more,
    historyBefore: historyCursor(state.transcript, state.line, state.row) }
  state.entries.push(entry)
  if (state.entries.length > ENTRIES_MOST) {
    const dropped = new Set(state.entries.splice(0, state.entries.length - ENTRIES_MOST))
    for (const [call, waiting] of state.tools) if (waiting.entry && dropped.has(waiting.entry)) state.tools.delete(call)
    for (const gone of dropped) {
      if (gone.more) state.places.delete(gone.more)
      for (const picture of gone.images ?? []) state.places.delete(picture)
    }
    state.cut = true
  }
  return entry
}

const step = (state: Conversation, kind: StepKind, text: string, at: number, more: Partial<LogEntry> = {}): LogEntry =>
  push(state, 'step', text.slice(0, NAME_MOST), at, { step: kind, ...more })

const lastOf = (state: Conversation): LogEntry | undefined => state.entries[state.entries.length - 1]

const QUEUED_MOST = 30

/** The oldest of their queued words that are these, taken out of the queue. */
function unqueue(state: Conversation, words: string): AgentQueuedPrompt | undefined {
  const at = words ? state.queued.findIndex((item) => item.text === words) : -1
  return at < 0 ? undefined : state.queued.splice(at, 1)[0]
}

/** How long it was from a call to its result, when both have a time and they are in order. */
const spanOf = (from: number, to: number): number | undefined => (from > 0 && to >= from ? to - from : undefined)

/** A tool by the name a person reads: a connector's as "server: tool", a skill with its name, any other as Claude Code names it. */
function toolName(name: string, input: Json): string {
  const connector = /^mcp__(.+?)__(.+)$/.exec(name)
  if (connector) return `${connector[1]}: ${connector[2]}`
  if (claudeFormat.tool(name) === 'skill' && str(input.skill)) return `Skill: ${str(input.skill)}`
  return name
}

/** What a command printed, as its result's line has it. */
function printed(r: Json, block: Json, alone: boolean): string {
  const result = claudeFormat.read.toolResult(r.toolUseResult)
  // The line's own account of the result, when the line is of this one result.
  if (alone && (typeof result.stdout === 'string' || typeof result.stderr === 'string')) {
    return [str(result.stdout), str(result.stderr)].filter((part) => part.trim()).join('\n')
  }
  return textOf(block.content)
}

/** A file read. Several one after another are one step that names them all. */
function read(state: Conversation, file: string, at: number): void {
  const last = lastOf(state)
  if (last?.kind === 'step' && last.step === 'read' && last.paths && last.paths.length < READS_MOST) {
    if (!last.paths.includes(file)) last.paths.push(file)
  } else step(state, 'read', file, at, { paths: [file] })
}

/**
 * The checklist as it stands now, as a step. Changes one after another are one step that holds the last of them. A session that goes on
 * for days adds to its checklist and finishes things on it and rarely clears it (a thousand things, in every step that shows it): only
 * the latest finished things are kept, and every one still to do (shared/plan-items.ts). What goes is forgotten here too.
 */
function planned(state: Conversation, at: number): void {
  const listed = [...state.tasks.entries()]
  const kept = new Set(tidyPlan(listed.map(([, item]) => item), (item, index) => item.finished ?? index))
  if (kept.size < listed.length) state.tasks = new Map(listed.filter(([, item]) => kept.has(item)))
  const plan = [...state.tasks.values()].map(({ text, state: how }) => ({ text, state: how }))
  if (!plan.length) return
  const text = `${plan.filter((item) => item.state === 'done').length} of ${plan.length} done`
  const last = lastOf(state)
  if (last?.kind === 'step' && last.step === 'plan') {
    last.plan = plan
    last.text = text
  } else step(state, 'plan', text, at, { plan })
}

/**
 * A thought. Its time is on its line; its words are kept by Claude Code only now and then, and are read again from the file
 * when the step is opened. Thoughts one after another are one step, with their times added up; a short one with no words is
 * not told at all.
 */
function thought(state: Conversation, r: Json, block: Json, position: number, first: boolean, at: number, place: Place | undefined): void {
  const took = first && typeof r.thinkingDurationMs === 'number' && r.thinkingDurationMs > 0 ? Math.round(r.thinkingDurationMs) : 0
  const key = str(block.thinking).trim() && place && str(r.uuid) ? `think:${str(r.uuid)}:${position}` : undefined
  const last = lastOf(state)
  if (last?.kind === 'step' && last.step === 'think' && !(key && last.more)) {
    if (took) last.took = (last.took ?? 0) + took
    if (key && place) {
      last.more = key
      state.places.set(key, place)
    }
    return
  }
  if (!key && took < THOUGHT_LEAST) return
  step(state, 'think', '', at, { ...(took ? { took } : {}), ...(key ? { more: key } : {}) })
  if (key && place) state.places.set(key, place)
}

/** A tool Claude Code called: the entry it becomes, and what waits for its result. */
function called(state: Conversation, block: Json, at: number): void {
  const name = str(block.name)
  const input = claudeFormat.read.toolInput(block.input)
  const group = claudeFormat.tool(name)
  const id = str(block.id)
  const wait = (entry?: LogEntry, subject?: string): void => {
    if (id) state.tools.set(id, { at, tool: name, ...(entry ? { entry } : {}), ...(subject ? { subject } : {}) })
  }
  if (group === 'run') {
    if (str(input.command)) wait(push(state, 'command', str(input.command).slice(0, COMMAND_MOST), at, { status: 'running' }))
  } else if (group === 'edit') {
    // Its result says whether it changed the file, and holds how.
    const file = str(input.file_path) || str(input.notebook_path)
    if (file) wait(push(state, 'files', `Changed 1 file: ${file}`, at, { paths: [file] }))
  } else if (group === 'read') {
    if (str(input.file_path)) read(state, str(input.file_path), at)
  } else if (group === 'search') {
    if (str(input.pattern)) wait(step(state, 'search', str(input.pattern), at))
  } else if (group === 'web') {
    const what = str(input.url) || str(input.query)
    if (what) wait(step(state, 'web', what, at))
  } else if (group === 'helper') {
    wait(step(state, 'helper', str(input.description) || 'A helper', at, { status: 'running' }))
  } else if (group === 'createTask') {
    // Its number comes with the result: it is on the checklist from then.
    if (str(input.subject)) wait(undefined, str(input.subject).slice(0, NAME_MOST))
  } else if (group === 'updateTask') {
    const item = state.tasks.get(String(input.taskId))
    const to = str(input.status)
    if (to === 'deleted') state.tasks.delete(String(input.taskId))
    else if (item) {
      if (to === 'completed') {
        if (item.state !== 'done') item.finished = ++state.finishedCount
        item.state = 'done'
      }
      else if (to === 'in_progress') item.state = 'doing'
      else if (to === 'pending') item.state = 'todo'
      if (str(input.subject)) item.text = str(input.subject).slice(0, NAME_MOST)
    }
    if (item || to === 'deleted') planned(state, at)
  } else if (name) wait(step(state, 'tool', toolName(name, input), at))
}

/** A tool's result: how its step ended, how long it took, and where what it printed is. */
function ended(state: Conversation, call: string, waiting: Waiting, r: Json, block: Json, alone: boolean, at: number, place: Place | undefined): void {
  const failed = block.is_error === true
  const took = spanOf(waiting.at, at)
  const result = alone ? claudeFormat.read.toolResult(r.toolUseResult) : {}
  if (claudeFormat.tool(waiting.tool) === 'createTask') {
    if (failed || !waiting.subject) return
    const task = claudeFormat.read.resultTask(result.task)
    const number = typeof task.id === 'string' || typeof task.id === 'number' ? String(task.id) : /#(\d+)/.exec(textOf(block.content))?.[1]
    if (!number) return
    state.tasks.set(number, { text: waiting.subject, state: 'todo' })
    planned(state, at)
    return
  }
  const entry = waiting.entry
  if (!entry) return
  if (entry.kind === 'files') {
    // A change that failed (or was refused) changed nothing: it is not opened to a change that did not happen.
    if (failed) {
      entry.status = 'failed'
      return
    }
    const patch = Array.isArray(result.structuredPatch) ? result.structuredPatch.filter(isObject) : []
    const created = !patch.length && str(result.type) === 'create' && str(result.content) !== ''
    if (place && (patch.length || created)) {
      entry.more = `file:${call}`
      state.places.set(entry.more, place)
    }
    return
  }
  if (entry.kind === 'command') {
    const words = textOf(block.content).trim()
    entry.status = failed ? (INTERRUPTED.test(words) ? 'stopped' : REFUSED.test(words) ? 'declined' : 'failed') : 'finished'
    if (took !== undefined) entry.took = took
    if (place && printed(r, block, alone).trim()) {
      entry.more = call
      state.places.set(call, place)
    }
  } else if (entry.step === 'helper') {
    entry.status = failed ? 'failed' : 'finished'
    // A helper sent off to work on its own answers at once: how long it then works is not told here.
    if (took !== undefined && result.isAsync !== true) entry.took = took
  } else {
    if (failed) entry.status = 'failed'
    const told = typeof result.durationMs === 'number' ? result.durationMs : typeof result.durationSeconds === 'number' ? result.durationSeconds * 1000 : took
    if (told !== undefined && told >= 0) entry.took = Math.round(told)
  }
}

/** Read one transcript record. A page boundary can fall between the blocks of a single record. */
function feedLine(state: Conversation, line: string, place: Place, until = Infinity): boolean {
  const r = parse(line)
  if (!r) return false
  if (r.isSidechain) return true
  state.line = place
  state.row = 0
  const stamp = Date.parse(str(r.timestamp))
  const at = Number.isFinite(stamp) ? stamp : 0
  // What they type while Claude Code works waits in its queue, which is where Chat shows it (as the agent's screen does), not in the
  // conversation. The line that says what became of it settles it: the turn takes it in (an attachment: it is theirs from there, at
  // the time they typed it), they take it back (it goes), a finished task or another session sent it (it goes), or it starts a turn
  // of its own (its message line, further on, is it).
  if (r.type === 'queue-operation') {
    if (r.operation === 'enqueue') {
      const words = theirWords(str(r.content))
      if (words) {
        // Queue entries have their own IDs so they never match a recorded prompt or shift another queued prompt.
        state.queued.push({ id: Number.MAX_SAFE_INTEGER - place.offset, text: words, at })
        if (state.queued.length > QUEUED_MOST) state.queued.shift()
      }
    // They take it back: the Up arrow on the screen gives the queue back to the prompt, one "popAll" line for each message (measured on
    // Claude Code 2.1.328; a "remove" that is not an absorption is the same). It is theirs again, in the prompt, and is queued again when they press Enter.
    } else if (r.operation === 'popAll' || (r.operation === 'remove' && r.reason !== 'absorbed_mid_turn')) {
      if (r.operation === 'popAll' && r.content === undefined) state.queued.length = 0
      else unqueue(state, theirWords(str(r.content)))
    }
    return true
  }
  const command = queuedCommand(r)
  if (command) {
    const waiting = unqueue(state, command.words)
    if (command.theirs && command.words) push(state, 'you', command.words.slice(0, WORDS_MOST), waiting?.at ?? at,
      waiting ? { id: waiting.id } : undefined)
    return true
  }
  if (!isObject(r.message)) return true
  const content = r.message.content
  const blocks = blocksOf(content)
  if (r.type === 'user') {
    if (said(r)) {
      const words = theirWords(textOf(content))
      // Words that waited in the queue and then started this turn are this line.
      const waiting = unqueue(state, words)
      // The pictures in it (one pasted, a screenshot), each read again from this line when the window shows it.
      const pictures = blocks.flatMap((block, position) => (pictureSource(block) ? [`image:${place.offset}#${position}`] : []))
      push(state, 'you', words.slice(0, WORDS_MOST), at, {
        ...(waiting ? { id: waiting.id } : {}), ...(pictures.length ? { images: pictures } : {})
      })
      for (const picture of pictures) state.places.set(picture, place)
      return true
    }
    // A prompt that something else sent (a scheduled wakeup, a loop) waits in the queue as the person's words do, and starts a turn of its own
    // with a line that is not theirs (a system prompt): it still takes that prompt out of the queue. Without this it stayed in the Queued card for
    // good, as a message the person never typed (the queue's enqueue line says nothing of who sent it).
    unqueue(state, theirWords(textOf(content)))
    const results = blocks.filter((block) => block.type === 'tool_result')
    for (const [position, block] of results.entries()) {
      if (position >= until) break
      state.row = position
      const call = str(block.tool_use_id)
      const waiting = state.tools.get(call)
      if (!waiting) continue
      state.tools.delete(call)
      ended(state, call, waiting, r, block, results.length === 1, at, place)
    }
  } else if (r.type === 'assistant') {
    // Claude Code can append text and a tool call in separate JSONL records, with a
    // null stop_reason until the last block. Resolve only the still-open text.
    const tool = r.message.stopReason === 'progress' || blocks.some(block => block.type === 'tool_use')
    const phase = tool ? 'progress' : r.message.stopReason === 'final' ? undefined : 'pending'
    if (phase !== 'pending') {
      for (let i = state.entries.length - 1; i >= 0; i--) {
        const previous = state.entries[i]
        if (previous.step === 'think') continue
        if (previous.kind !== 'agent' || previous.phase !== 'pending') break
        if (tool) previous.phase = 'progress'
        else delete previous.phase
      }
    }
    let thoughts = 0
    blocks.forEach((block, position) => {
      if (position >= until) return
      state.row = position
      if (block.type === 'text') {
        const words = str(block.text).trim()
        if (words && !NOT_SAID.test(words)) push(state, 'agent', chatReply(words), at, phase ? { phase } : {})
      } else if (block.type === 'thinking') thought(state, r, block, position, thoughts++ === 0, at, place)
      else if (block.type === 'tool_use') called(state, block, at)
    })
  }
  return true
}

/** The last turns of what is read, or all of them (up to a limit). */
function snapshotConversation(state: Conversation, all: boolean, beforeEntry?: number): TaskHistory {
  const page = beforeEntry !== undefined
  const start = page ? Math.max(0, beforeEntry - PAGE_ENTRIES) : 0
  const history = lastTurns(page ? state.entries.slice(start, beforeEntry) : state.entries, all, state.cut || start > 0)
  if (history.more) history.earlier = history.entries[0]?.historyBefore ?? historyCursor(state.transcript, { offset: state.start, length: 0 }, 0)
  if (!page && state.queued.length) history.queued = state.queued.map(entry => ({ ...entry, text: entry.text.slice(0, WORDS_MOST) }))
  return history
}

/** Read a bounded range and use the preceding byte to tell whether the first line is complete. */
async function readRange(file: string, from: number, to: number, state: Conversation, stop?: Place & { row: number }): Promise<void> {
  const begin = from > 0 ? from - 1 : from
  const handle = await fs.open(file, 'r')
  let buffer: Buffer
  try {
    buffer = Buffer.alloc(to - begin)
    const { bytesRead } = await handle.read(buffer, 0, buffer.length, begin)
    buffer = buffer.subarray(0, bytesRead)
  } finally {
    await handle.close()
  }
  const partial = begin < from && buffer[0] !== 10
  const firstEnd = partial ? buffer.indexOf(10, 1) : -1
  const bom = from === 0 && buffer[0] === 0xef && buffer[1] === 0xbb && buffer[2] === 0xbf
  let at = firstEnd >= 0 ? firstEnd + 1 : bom ? 3 : from - begin
  state.start = begin + at
  if (partial && firstEnd < 0) {
    state.offset = state.start
    return
  }
  for (let end = buffer.indexOf(10, at); end >= 0; end = buffer.indexOf(10, at)) {
    const length = end - at
    if (length <= PICTURE_LINE_MOST) feedLine(state, buffer.toString('utf8', at, end), { offset: begin + at, length })
    at = end + 1
  }
  // A file can end with a whole record without a newline. Older reads include the ending record only for a mid-record cursor.
  const length = buffer.length - at
  if (length > 0 && length <= PICTURE_LINE_MOST && (!stop || (stop.row > 0 && begin + at === stop.offset)) &&
    feedLine(state, buffer.toString('utf8', at).trim(), { offset: begin + at, length }, stop?.row)) at = buffer.length
  state.offset = begin + at
}

type SavedConversation = { file: string; transcript: string; state: Conversation; earlierPlaces: Map<string, Place> }
const conversations = new Map<string, SavedConversation>()
// One look at a session's file at a time: two at once would read the same lines twice.
const reading = new Map<string, Promise<unknown>>()

async function readEarlier(held: SavedConversation, before: string, size: number): Promise<TaskHistory | null> {
  const position = historyPosition(held.transcript, before, size)
  if (!position) return null
  // Seek before the requested row. Only read through its JSON record when the row is inside it.
  const end = position.offset + (position.row > 0 ? position.length : 0)
  const read = async (most: number) => {
    const state = newConversation(held.transcript)
    const from = Math.max(0, position.offset - most)
    state.cut = from > 0
    await readRange(held.file, from, end, state, position)
    if (!state.entries.length && state.start >= position.offset) state.start = from
    return state
  }
  // Prefer the already parsed window when it has entries before the cursor, including completed tool results.
  let state = held.state
  let index = state.entries.findIndex(entry => entry.historyBefore === before)
  if (index < 0 || (index === 0 && state.cut)) {
    state = await read(PAGE_BYTES)
    if (!state.entries.length && state.cut) state = await read(PICTURE_LINE_MOST)
    index = state.entries.length
  }
  const page = snapshotConversation(state, false, index)
  for (const entry of page.entries) {
    for (const key of [...(entry.images ?? []), ...(entry.more ? [entry.more] : [])]) {
      const place = state.places.get(key)
      if (place) held.earlierPlaces.set(key, place)
    }
  }
  while (held.earlierPlaces.size > ENTRIES_MOST) held.earlierPlaces.delete(held.earlierPlaces.keys().next().value!)
  return { ...page, before }
}

async function readConversation(id: string, all: boolean, before?: string): Promise<TaskHistory | null> {
  const found = await findClaudeTranscript(id, { allowEmpty: true })
  const held = conversations.get(transcriptKey(id))
  if (!found) {
    conversations.delete(transcriptKey(id))
    return null
  }
  const { file, stat: { ino, size, birthtimeMs } } = found
  const transcript = JSON.stringify([id, file, ino, birthtimeMs])
  // Re-read from the start when a transcript is replaced or shortened.
  const kept = held?.transcript === transcript && size >= held.state.offset ? held :
    { file, transcript, state: newConversation(transcript), earlierPlaces: new Map<string, Place>() }
  conversations.delete(transcriptKey(id))
  conversations.set(transcriptKey(id), kept)
  while (conversations.size > CONVERSATIONS_KEPT) conversations.delete(conversations.keys().next().value!)
  if (before?.startsWith(CURSOR_PREFIX)) return readEarlier(kept, before, size)
  const { state } = kept
  if (size > state.offset) {
    const from = Math.max(state.offset, size - READ_MOST)
    const appended = state.offset > 0 && from === state.offset
    if (from > state.offset) {
      kept.state = newConversation(transcript)
      kept.state.cut = true
    }
    const start = kept.state.start
    await readRange(file, from, size, kept.state)
    if (appended) kept.state.start = start
  }
  return snapshotConversation(kept.state, all)
}

/**
 * The conversation of a Claude Code session as the session's file keeps it, for the Chat view: its last turns, or all (up to a
 * limit). Recent reads use what the file gained since the last look. An earlier cursor seeks into the saved file as needed.
 */
export function claudeConversation(id: string, all = false, before?: string): Promise<TaskHistory | null> {
  const read = () => readConversation(id, all, before)
  const run = (reading.get(transcriptKey(id)) ?? Promise.resolve()).then(read, read)
  reading.set(transcriptKey(id), run)
  void run.finally(() => {
    if (reading.get(transcriptKey(id)) === run) reading.delete(transcriptKey(id))
  }).catch(() => undefined)
  return run
}

/** The line of a session's file where its conversation found what a key names, read again; null when it is not held any more. */
async function lineAt(id: string, key: string, most = DETAIL_LINE_MOST): Promise<Json | null> {
  const held = conversations.get(transcriptKey(id))
  const place = held?.state.places.get(key) ?? held?.earlierPlaces.get(key)
  if (!held || !place || place.length > most) return null
  const handle = await fs.open(held.file, 'r').catch(() => null)
  if (!handle) return null
  try {
    const buffer = Buffer.alloc(place.length)
    const { bytesRead } = await handle.read(buffer, 0, place.length, place.offset)
    return parse(buffer.toString('utf8', 0, bytesRead).trim())
  } finally {
    await handle.close()
  }
}

/** The kinds of picture Claude Code keeps in what was said, and that the window shows. */
const PICTURE_TYPES = new Set(['image/png', 'image/jpeg', 'image/gif', 'image/webp'])
/** The longest line read again for a picture in it: a big screenshot is several megabytes of base64. */
const PICTURE_LINE_MOST = 48 * 1048576

/** A picture block in what the person said: its bytes are in the line, in base64. */
function pictureSource(block: Json): Json | undefined {
  if (block.type !== 'image') return
  const source = claudeFormat.read.picture(block.source)
  if (source.type === 'base64' && PICTURE_TYPES.has(str(source.media_type)) && str(source.data)) return source
}

/**
 * A picture the person put in what they said (one pasted, a screenshot), read again from its line: `key` is the one its entry
 * came with ("image:<where the line is>#<which block>"). Null when the line is not held any more or holds no such picture.
 */
export async function claudePicture(id: string, key: string): Promise<{ type: string; data: string } | null> {
  const position = Number(/^image:\d+#(\d+)$/.exec(key)?.[1] ?? NaN)
  if (!Number.isInteger(position)) return null
  const r = await lineAt(id, key, PICTURE_LINE_MOST)
  if (!r || r.type !== 'user' || !isObject(r.message) || !Array.isArray(r.message.content)) return null
  const block = blocksOf(r.message.content)[position]
  const source = block && pictureSource(block)
  return source ? { type: str(source.media_type), data: str(source.data) } : null
}

/**
 * How a file changed in a session, read again from the result of the change where the conversation found it: its patch, a line
 * for each (" " kept, "+" added, "-" taken out, "@@" where), or all of a file it made, each line added. `more` is the key the
 * change came with ("file:<call>", and "#0" for its one file). Null when it is not held, or the line there is not that result.
 */
export async function claudeChange(id: string, more: string): Promise<string | null> {
  const key = /^(file:[^#]+)(?:#0)?$/.exec(more)?.[1]
  if (!key) return null
  const r = await lineAt(id, key)
  if (!r || r.type !== 'user' || !isObject(r.message) || !Array.isArray(r.message.content)) return null
  const results = blocksOf(r.message.content).filter((block) => block.type === 'tool_result')
  const call = key.slice('file:'.length)
  // The line's own account of the result is of its one result: that one.
  if (results.length !== 1 || str(results[0].tool_use_id) !== call || results[0].is_error === true) return null
  const result = claudeFormat.read.toolResult(r.toolUseResult)
  const patch = Array.isArray(result.structuredPatch) ? result.structuredPatch.filter(isObject).map(claudeFormat.read.patch) : []
  if (patch.length) {
    const number = (value: unknown): number => (typeof value === 'number' ? value : 0)
    return patch.map((hunk) => [`@@ -${number(hunk.oldStart)},${number(hunk.oldLines)} +${number(hunk.newStart)},${number(hunk.newLines)} @@`, ...(Array.isArray(hunk.lines) ? hunk.lines.map(str) : [])].join('\n')).join('\n')
  }
  if (result.type === 'create' && str(result.content)) return addedLines(str(result.content))
  return null
}

/**
 * What a step of a session holds, read again from the session's file where the conversation found it: what a command printed,
 * or the words of a thought. `more` is the key the step came with, and only a key this conversation gave is looked up: nothing
 * of a place in the file comes from outside. Null when the conversation is not held any more, the key is not one of its own,
 * or the line there is not the one the key names (the file was written again).
 */
export async function claudeStep(id: string, more: string): Promise<string | null> {
  const r = await lineAt(id, more)
  if (!r || !isObject(r.message) || !Array.isArray(r.message.content)) return null
  const blocks = blocksOf(r.message.content)
  const thinking = /^think:(.+):(\d+)$/.exec(more)
  let text = ''
  if (thinking) {
    const block = blocks[Number(thinking[2])]
    if (str(r.uuid) !== thinking[1] || block?.type !== 'thinking') return null
    text = str(block.thinking)
  } else {
    const results = blocks.filter((block) => block.type === 'tool_result')
    const block = results.find((one) => str(one.tool_use_id) === more)
    if (!block) return null
    text = printed(r, block, results.length === 1)
  }
  return text.trim() ? text.slice(-DETAIL_MOST) : null
}

/**
 * The newest `limit` saved conversations and the print-mode sessions to omit from live rows.
 * When a session has more than one transcript, use the most recently written copy.
 */
export async function claudeSessionListing(limit = 100, reported?: ReadonlySet<string>) {
  const files: string[] = []
  for (const home of await claudeHomes()) files.push(...await claudeTranscriptFiles(home))
  const stated = (
    await Promise.all(
      files.map(async (file) => {
        const stat = await fs.stat(file).catch(() => null)
        return stat && stat.size > 0 ? { file, size: stat.size, mtime: stat.mtimeMs } : null
      })
    )
  )
    .filter((c): c is { file: string; size: number; mtime: number } => !!c)
    .sort((a, b) => b.mtime - a.mtime)
  const found: ClaudeSession[] = []
  const seen = new Set<string>()
  const nonInteractive = new Set<string>()
  for (const [index, c] of stated.entries()) {
    const recent = index < SCANNED && found.length < limit
    if (!recent && !reported?.size) break
    // Classify live rows even when their transcripts fall outside the saved list.
    if (!recent && !reported?.has(claudeTranscriptId(c.file))) continue
    const stamp = `${c.size}:${Math.round(c.mtime)}`
    let entry = entries.get(c.file)?.stamp === stamp ? entries.get(c.file)!.entry : undefined
    if (entry === undefined) {
      entry = await entryOf(c.file, c.size, c.mtime).catch(() => null)
      entries.set(c.file, { stamp, entry })
    }
    if (!entry || seen.has(entry.id)) continue
    seen.add(entry.id)
    if ('nonInteractive' in entry) nonInteractive.add(entry.id)
    else if (recent) found.push(entry)
  }
  return { saved: found, nonInteractive }
}

export async function claudeSessions(limit = 100): Promise<ClaudeSession[]> {
  return (await claudeSessionListing(limit)).saved
}
