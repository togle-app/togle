import { profileAgent } from '@shared/agent-account'
import { createContext, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode, type RefObject } from 'react'
import type { LogEntry, ModelInfo, PlanItem, StepDetail, TaskHistory, TaskState, TaskView } from '@shared/runner'
import { commandsWithApproval, WAITING_FOR_APPROVAL } from '@shared/runner'
import { Icon, type IconName } from './Icon'
import './session-chat.css'
import { chatClock as clock, chatTurnStatus, isPlainBrief, chatWorkSummary } from '@shared/chat-display'
import { cleanQuote, splitQuote } from '@shared/quote'
import { richPreview, userMessageMarkdown } from '@shared/rich-text'
import { tidyPlan } from '@shared/plan-items'
import { isChatPicture, splitPictures } from '@shared/pasted-pictures'
import { attachmentPictureType } from '@shared/remote-attachments'
import type { Delivery } from '@shared/sent-messages'
import { checkTerminal, remoteDeliveryLabel, terminalCheckHelp } from '@shared/chat-delivery'
import { useKeptState } from './kept'
import { Markdown } from './Markdown'
import { QuoteBlock } from './Quote'
import { PictureOver } from './Rows'
import { Ticks } from './Ticks'
import { ReviewActions, ReviewIntro, type TaskReview } from './TaskReview'

const api = window.togle

/** Watch the messages as well as the viewport. A reply or image can grow without changing the size of the scroll box. */
export function useChatResize(log: RefObject<HTMLDivElement | null>, content: RefObject<HTMLDivElement | null>,
  visible: boolean, onResize: (box: HTMLDivElement) => void): void {
  useLayoutEffect(() => {
    const box = log.current
    const messages = content.current
    if (!visible || !box || !messages || typeof ResizeObserver === 'undefined') return
    const observer = new ResizeObserver(() => onResize(box))
    observer.observe(box)
    observer.observe(messages)
    return () => observer.disconnect()
  }, [log, content, visible, onResize])
}

/** How often the conversation of a task that works is read again, in milliseconds. */
const READ_AGAIN_MS = 3_000
/**
 * The same for Claude Code, whose session file is read from where it was read last (a file's size, and what was added): that is cheap, so
 * what is typed on its screen (a queued message, an answer) shows within a second. Codex's and Hermes's are asked of their programs.
 */
const READ_AGAIN_FILE_MS = 1_000
/** How often the model and effort of a task are read again while it works (a Claude Code task of Togle's own: while it is idle too), in milliseconds (main keeps an answer for 3 seconds). */
const MODEL_AGAIN_MS = 5_000

/** The conversations read last, by task (and whether all of it was read): one opened again shows at once and is read again behind it. */
const readBefore = new Map<string, TaskHistory | null>()
const expandedHistory = new WeakSet<TaskHistory>()
const readingEarlier = new Set<string>()
/** How many are kept: a long conversation is not small. */
const KEEP_READINGS = 8
function keepReading(key: string, history: TaskHistory | null): void {
  readBefore.delete(key)
  readBefore.set(key, history)
  while (readBefore.size > KEEP_READINGS) readBefore.delete(readBefore.keys().next().value as string)
}

/**
 * A task's conversation as its agent keeps it, read when the task changes and every few seconds while it works, and only while
 * the Chat view is on screen (`on`): in Terminal nothing reads it, and a Codex or Hermes conversation is not small. `history` is
 * null when the agent keeps none to read: the window then shows what happened while Togle watched. `showEarlier` brings the turns
 * before the last ones. A conversation read before shows at once (`loaded`) while it is read again; a read that fails keeps
 * what is shown.
 */
export function useHistory(task: Pick<TaskView, 'key' | 'state' | 'updatedAt' | 'runner' | 'sessionId'>, on: boolean) {
  // Earlier turns, once asked for, stay in view when the person leaves the task and comes back.
  const [all, setAll] = useKeptState(`open:all:${task.key}`, false)
  const session = JSON.stringify([task.key, task.sessionId])
  const reading = `${session}${all ? ' all' : ''}`
  const [read, setRead] = useState<{ session: string; reading: string; history: TaskHistory | null } | null>(() =>
    readBefore.has(reading) ? { session, reading, history: readBefore.get(reading) ?? null } : null)
  // Not while it waits for you: nothing is being said then.
  const working = task.state === 'working'
  const readIdle = useRef<string | undefined>(undefined)
  useEffect(() => {
    if (!on) return
    // Switching views alone doesn't invalidate a conversation we've loaded.
    // A new session, a new turn, or a request for earlier history still does.
    const version = JSON.stringify([reading, task.runner, task.updatedAt, task.state])
    if (!working && readIdle.current === version) return
    readIdle.current = undefined
    let live = true
    const again = (): void => {
      void api.runnerHistory(task.key, all).then(
        (found) => {
          if (!live) return
          let history = found && Array.isArray(found.entries) ? found : null
          const previous = readBefore.get(reading)
          if (!history?.entries.length && previous?.entries.length) return
          // The recent window moves as the agent writes. Keep earlier pages when the saved record still overlaps.
          const first = history?.entries[0]?.historyBefore
          if (history && first && previous && (expandedHistory.has(previous) || readingEarlier.has(reading))) {
            const overlap = previous.entries.findIndex(entry => entry.historyBefore === first)
            if (overlap >= 0) {
              history = { ...history, entries: [...previous.entries.slice(0, overlap), ...history.entries], more: previous.more, earlier: previous.earlier }
              expandedHistory.add(history)
            }
          }
          keepReading(reading, history)
          if (!working && history) readIdle.current = version
          setRead(previous => !history?.entries.length && previous?.session === session && previous.history?.entries.length
            ? previous : { session, reading, history })
        },
        () => {
          // Kept as it is: what was read before stays, and with nothing read before, there is nothing to show.
          if (!live) return
          setRead(was => was?.session === session ? was : { session, reading, history: null })
        }
      )
    }
    again()
    const timer = working ? setInterval(again, profileAgent(task.runner) === 'claude' ? READ_AGAIN_FILE_MS : READ_AGAIN_MS) : undefined
    return () => {
      live = false
      if (timer) clearInterval(timer)
    }
  }, [task.key, task.runner, task.updatedAt, task.state, all, working, on, reading, session])
  // Asked for all of it: the turns shown stay until all of it is read, unless all of it was read before.
  const shown = read?.reading === reading ? read : readBefore.has(reading) ? { reading, history: readBefore.get(reading) ?? null } : read?.session === session ? read : null
  const showEarlier = async (): Promise<void> => {
    const before = shown?.history?.earlier
    if (!before) { setAll(true); return }
    if (readingEarlier.has(reading)) return
    readingEarlier.add(reading)
    try {
      const page = await api.runnerHistory(task.key, true, before)
      const current = readBefore.get(reading)
      if (!current || current.earlier !== before || page?.before !== before || page.earlier === before)
        throw new Error('Earlier messages are unavailable.')
      const ids = new Set(current.entries.map(entry => entry.id))
      const history = { ...current, entries: [...page.entries.filter(entry => !ids.has(entry.id)), ...current.entries],
        more: page.more, earlier: page.earlier }
      expandedHistory.add(history)
      keepReading(reading, history)
      setRead(previous => previous?.reading === reading ? { session, reading, history } : previous)
    } finally { readingEarlier.delete(reading) }
  }
  return { history: shown?.history ?? null, loaded: !!shown, all, showEarlier,
    historyExpanded: !!shown?.history && expandedHistory.has(shown.history) }
}

/** The model and effort each task was last read with: a task shown again says them at once, and they are read again behind. */
const modelBefore = new Map<string, ModelInfo | null>()

/**
 * The model a task's agent works with now and the effort it thinks with, for the status line: read when the task opens, when it changes, and every
 * few seconds while it works or waits (the person can change both on the agent's own screen). Read in either view: it is a line of the agent's own
 * record, not the conversation. Null until the agent tells; a reading that tells nothing leaves what was known.
 *
 * A Claude Code task of Togle's own is read again while it is idle too. The person picks a model on its screen between turns (/model), nothing
 * about the task changes then, and the line said the old model until the next answer. Its record is a file whose end is read, and main does
 * not read a file that has not changed, so asking again costs nothing. Codex's and Hermes's are asked of their programs (Hermes's starts
 * one): those are read again only while they work.
 */
export function useModel(task: Pick<TaskView, 'key' | 'state' | 'updatedAt' | 'runner' | 'mine'>): ModelInfo | null {
  const [info, setInfo] = useState<ModelInfo | null>(() => modelBefore.get(task.key) ?? null)
  const follows = task.state === 'working' || task.state === 'waiting' || (profileAgent(task.runner) === 'claude' && task.mine)
  useEffect(() => {
    let live = true
    const again = (): void => {
      void api.runnerModel(task.key).then(
        (found) => {
          if (!live || !found) return
          modelBefore.delete(task.key)
          modelBefore.set(task.key, found)
          while (modelBefore.size > 30) modelBefore.delete(modelBefore.keys().next().value as string)
          setInfo((was) => (was?.model === found.model && was?.effort === found.effort && was?.fast === found.fast ? was : found))
        },
        () => undefined
      )
    }
    again()
    const timer = follows ? setInterval(again, MODEL_AGAIN_MS) : undefined
    return () => {
      live = false
      if (timer) clearInterval(timer)
    }
  }, [task.key, task.updatedAt, follows])
  return info
}

// ---- Times ----

/** Whether a time is one an agent's record gave: a record that has none says 0. */
export const realTime = (at: number | undefined): at is number => typeof at === 'number' && at > 946_684_800_000

/** How long something took, as a person says it: "8s", "2m 14s", "1h 5m". */
export function took(ms: number): string {
  const seconds = Math.max(1, Math.round(ms / 1000))
  if (seconds < 60) return `${seconds}s`
  const minutes = Math.floor(seconds / 60)
  if (minutes < 60) return seconds % 60 ? `${minutes}m ${seconds % 60}s` : `${minutes}m`
  const hours = Math.floor(minutes / 60)
  return minutes % 60 ? `${hours}h ${minutes % 60}m` : `${hours}h`
}

/** How long a step took, as finely as is worth reading ("3.2s", "42s", "1m 12s"). Under a second it is not said. */
function stepTime(ms: number): string | undefined {
  if (!(ms >= 1000)) return undefined
  if (ms >= 10_000) return took(ms)
  const tenths = Math.floor(ms / 100) / 10
  return `${Number.isInteger(tenths) ? tenths : tenths.toFixed(1)}s`
}

const sameDay = (a: number, b: number): boolean => new Date(a).toDateString() === new Date(b).toDateString()
const timeOf = (at: number): string => new Date(at).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })
/** A day as To-do writes it ("Monday, November 16"), or the word for it when it is today or the day before. */
function dayOf(at: number, now: number): string {
  if (sameDay(at, now)) return 'Today'
  const before = new Date(now)
  before.setDate(before.getDate() - 1)
  if (sameDay(at, before.getTime())) return 'Yesterday'
  return new Date(at).toLocaleDateString(undefined, { weekday: 'long', month: 'long', day: 'numeric' })
}

export function When({ at }: { at: number }): ReactNode {
  return (
    <time className="said-at" dateTime={new Date(at).toISOString()} title={new Date(at).toLocaleString()}>
      {timeOf(at)}
    </time>
  )
}

/** The time, again every second while `on`. */
function useNow(on: boolean): number {
  const [now, setNow] = useState(Date.now)
  useEffect(() => {
    if (!on) return
    setNow(Date.now())
    const timer = setInterval(() => setNow(Date.now()), 1000)
    return () => clearInterval(timer)
  }, [on])
  return now
}

// ---- What a step holds ----

// What the steps opened lately hold, once read: by task, step, and how the step stood (a command that ran is asked again once it
// has ended, when what it printed is whole).
const DETAILS_KEPT = 200
const details = new Map<string, StepDetail | null>()
function keepDetail(id: string, detail: StepDetail | null): void {
  details.delete(id)
  details.set(id, detail)
  while (details.size > DETAILS_KEPT) details.delete(details.keys().next().value as string)
}

/** What a step holds (what a command printed, a thought's words, how a file changed), asked for once the step is opened. */
function useDetail(taskKey: string, more: string | undefined, version: string, open: boolean): { detail: StepDetail | null; loading: boolean } {
  const id = more ? `${taskKey}\u0000${more}\u0000${version}` : ''
  const [, setRead] = useState(0)
  const has = id !== '' && details.has(id)
  useEffect(() => {
    if (!open || !more || details.has(id)) return
    let live = true
    const done = (found: StepDetail | null): void => {
      keepDetail(id, found)
      if (live) setRead((n) => n + 1)
    }
    void api.runnerStep(taskKey, more).then((found) => done(found && typeof found.text === 'string' ? found : null), () => done(null))
    return () => {
      live = false
    }
  }, [open, id, more, taskKey])
  return { detail: has ? (details.get(id) ?? null) : null, loading: open && !!more && !has }
}

/** Copies a text, and says so for a moment. */
function CopyButton({ text, label }: { text: string; label: string }): ReactNode {
  const [copied, setCopied] = useState(false)
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined)
  useEffect(() => () => clearTimeout(timer.current), [])
  const copy = (): void => {
    void navigator.clipboard.writeText(text).then(
      () => {
        setCopied(true)
        clearTimeout(timer.current)
        timer.current = setTimeout(() => setCopied(false), 1500)
      },
      () => undefined
    )
  }
  return (
    <button type="button" className="link copy-text" onClick={copy} aria-label={copied ? 'Copied' : label}>
      <Icon name={copied ? 'check' : 'copy'} size={11} />
      {copied ? 'Copied' : 'Copy'}
    </button>
  )
}

// ---- One step, as a row ----

// Whether a step of this task can be running now: while the task works or waits, or a command it started outlives a Stop. A step
// whose result never came (the task was stopped under it) is drawn as stopped then, not turning.
const StepsRun = createContext(true)

// The most files of one change listed, each on its line: the rest are counted.
const FILES_SHOWN = 6

const nameOf = (file: string): string => file.replace(/[\\/]+$/, '').split(/[\\/]/).pop() || file
const folderOf = (file: string): string => {
  const cut = Math.max(file.lastIndexOf('/'), file.lastIndexOf('\\'))
  return cut > 0 ? file.slice(0, cut) : ''
}
/** A command as it is read: without the `cd <folder> &&` it so often starts with. The whole command is on the pointer. */
const shortCommand = (command: string): string => command.replace(/^\s*cd\s+(?:"[^"]*"|'[^']*'|[^\s&;]+)\s*(?:&&|;)\s*/i, '') || command
const isAddress = (text: string): boolean => /^https?:\/\//i.test(text)
/** A web address as it is read: its host and path, without the scheme and "www.". */
function shortAddress(text: string): string {
  try {
    const url = new URL(text)
    return `${url.host.replace(/^www\./, '')}${url.pathname === '/' ? '' : url.pathname}${url.search}`
  } catch {
    return text
  }
}

function FileName({ file }: { file: string }): ReactNode {
  const folder = folderOf(file)
  return (
    <>
      <span className="file-name">{nameOf(file)}</span>
      {folder && <span className="row-dim"> {folder}</span>}
    </>
  )
}

/** How a step reads: its mark, what it did (a verb) and what it did it to, and all of it for the pointer. */
interface Look {
  icon: IconName
  verb: string
  what?: ReactNode
  whole: string
}

function lookOf(entry: LogEntry, running: boolean): Look {
  const text = entry.text
  if (entry.kind === 'command') {
    const verb = entry.status === 'waiting-approval' ? WAITING_FOR_APPROVAL
      : entry.status === 'declined' ? 'Refused' : running ? 'Running' : entry.status === 'running' ? 'Command' : 'Ran'
    return { icon: 'terminal', verb, what: <code>{shortCommand(text)}</code>, whole: text }
  }
  // Code it ran (Hermes runs Python): its first line, the whole of it on the pointer and when opened.
  if (entry.step === 'code') return { icon: 'terminal', verb: running ? 'Running code' : 'Ran code', what: <code>{text.split('\n').find((line) => line.trim())?.trim() ?? ''}</code>, whole: text }
  if (entry.kind === 'asked') return { icon: 'ask', verb: 'It asked about', what: text, whole: text }
  switch (entry.step) {
    case 'read': {
      const files = entry.paths?.length ? entry.paths : [text]
      if (files.length === 1) return { icon: 'file', verb: 'Read', what: <FileName file={files[0]} />, whole: files[0] }
      return {
        icon: 'file',
        verb: 'Read',
        what: (
          <>
            <span className="file-name">{files.length} files</span>
            <span className="row-dim"> {files.map(nameOf).join(', ')}</span>
          </>
        ),
        whole: files.join('\n')
      }
    }
    case 'search':
      return { icon: 'search', verb: running ? 'Searching for' : 'Searched for', what: <code>{text}</code>, whole: text }
    case 'web':
      return isAddress(text)
        ? { icon: 'globe', verb: running ? 'Opening' : 'Opened', what: shortAddress(text), whole: text }
        : { icon: 'globe', verb: running ? 'Searching the web for' : 'Searched the web for', what: <q>{text}</q>, whole: text }
    case 'helper':
      return { icon: 'agents', verb: running ? 'Asking a helper:' : 'Asked a helper:', what: text, whole: text }
    case 'think':
      return { icon: 'thought', verb: running ? 'Thinking' : entry.took !== undefined && entry.took >= 1000 ? `Thought for ${took(entry.took)}` : 'Thought', whole: '' }
    default:
      return { icon: 'plug', verb: running ? 'Using' : 'Used', what: text, whole: text }
  }
}

/** A note between steps ("You allowed it."), in a row of its own. */
function NoteRow({ text }: { text: string }): ReactNode {
  const { count, detail } = chatWorkSummary(text)
  return (
    <div className="step-row task-note" data-kind="note">
      <div className="row-line">
        <span className="row-icon" aria-hidden="true">
          <i className="row-dot" />
        </span>
        <span className="row-words">{count && <><strong>{count}</strong> · </>}{detail}</span>
      </div>
    </div>
  )
}

/** What a line of a diff is, by how it starts. */
const diffLine = (line: string): string =>
  line.startsWith('@@') ? 'd-at' : line.startsWith('+++') || line.startsWith('---') ? 'd-head' : line.startsWith('+') ? 'd-add' : line.startsWith('-') ? 'd-del' : line.startsWith('\\') ? 'd-note' : 'd-keep'

/** How a file changed: its lines, what was added green and what was taken out red, in a small box of its own, with Copy. */
function DiffBox({ taskKey, more, file }: { taskKey: string; more: string; file: string }): ReactNode {
  const { detail, loading } = useDetail(taskKey, more, '', true)
  return (
    <div className="step-box diff-box">
      <div className="box-head">
        <span className="box-file" title={file}>
          {file}
        </span>
      </div>
      <div className="box-out">
        {loading ? (
          <p className="hint">Reading how it changed…</p>
        ) : detail ? (
          <>
            <pre className="diff" tabIndex={0} aria-label={`How ${nameOf(file)} changed`}>
              {detail.text.split('\n').map((line, index) => (
                <span key={index} className={diffLine(line)}>
                  {line || ' '}
                </span>
              ))}
            </pre>
            {detail.cut && <p className="hint">Only the start of it is shown.</p>}
            <CopyButton text={detail.text} label="Copy how it changed" />
          </>
        ) : (
          <p className="hint">How it changed is not kept any more.</p>
        )}
      </div>
    </div>
  )
}

/** One file of a change, a row that opens to how it changed. A change that failed changed nothing, and opens to nothing. */
function FileRow({ entry, file, index, taskKey }: { entry: LogEntry; file: string; index: number; taskKey: string }): ReactNode {
  const [open, setOpen] = useKeptState(`open:file:${taskKey}:${entry.id}:${file}`, false)
  const failed = entry.status === 'failed'
  const opens = !!entry.more && !failed
  const line = (
    <>
      <span className="row-icon" aria-hidden="true">
        <Icon name={failed ? 'alert' : 'pencil'} size={13} />
      </span>
      <span className="row-words">
        <span className="row-verb">{failed ? 'Tried to change' : 'Changed'}</span>{' '}
        <span className="row-what">
          <FileName file={file} />
        </span>
      </span>
      {opens && (
        <span className="row-caret" aria-hidden="true">
          <Icon name="chevron" size={11} />
        </span>
      )}
      {failed && <span className="row-note">failed</span>}
    </>
  )
  return (
    <div className={`step-row task-file${open ? ' open' : ''}`} data-kind="files" data-status={failed ? 'failed' : undefined}>
      {opens ? (
        <button type="button" className="row-line" aria-expanded={open} title={file} onClick={() => setOpen((was) => !was)}>
          {line}
        </button>
      ) : (
        <div className="row-line" title={file}>
          {line}
        </div>
      )}
      {open && entry.more && <DiffBox taskKey={taskKey} more={`${entry.more}#${index}`} file={file} />}
    </div>
  )
}

/** The files one change touched, a row for each. */
function FileRows({ entry, taskKey }: { entry: LogEntry; taskKey: string }): ReactNode {
  const files = entry.paths ?? []
  if (!files.length) return <NoteRow text={entry.text} />
  return (
    <>
      {files.slice(0, FILES_SHOWN).map((file, index) => (
        <FileRow key={file} entry={entry} file={file} index={index} taskKey={taskKey} />
      ))}
      {files.length > FILES_SHOWN && <NoteRow text={`and ${files.length - FILES_SHOWN} more ${files.length - FILES_SHOWN === 1 ? 'file' : 'files'}`} />}
    </>
  )
}

/** A command opened: the whole of it, how it ended, and what it printed, with a way to copy that. */
function CommandBox({ entry, taskKey, running, stopped }: { entry: LogEntry; taskKey: string; running: boolean; stopped: boolean }): ReactNode {
  const { detail, loading } = useDetail(taskKey, entry.more, entry.status ?? '', true)
  // Code is shown as code; a command after a $.
  const code = entry.step === 'code'
  return (
    <div className="step-box">
      <div className={code ? 'box-head code' : 'box-head'}>
        {!code && (
          <span className="box-prompt" aria-hidden="true">
            $
          </span>
        )}
        <code className="box-command">{entry.text}</code>
        {entry.status === 'failed' && <span className="box-chip bad">failed</span>}
        {entry.status === 'declined' && <span className="box-chip">refused</span>}
        {entry.status === 'waiting-approval' && <span className="box-chip">{WAITING_FOR_APPROVAL}</span>}
        {running && <span className="box-chip live">running</span>}
        {(stopped || entry.status === 'stopped') && <span className="box-chip">stopped</span>}
      </div>
      {entry.more && (
        <div className="box-out">
          {loading ? (
            <p className="hint">Reading what it printed…</p>
          ) : detail ? (
            <>
              {detail.cut && <p className="hint">Only the end of it is shown.</p>}
              <pre tabIndex={0}>{detail.text}</pre>
              <CopyButton text={detail.text} label="Copy what it printed" />
            </>
          ) : (
            <p className="hint">What it printed is not kept any more.</p>
          )}
        </div>
      )}
    </div>
  )
}

/** A thought opened: its words, as the agent kept them. */
function ThoughtBox({ entry, taskKey }: { entry: LogEntry; taskKey: string }): ReactNode {
  const { detail, loading } = useDetail(taskKey, entry.more, '', true)
  return (
    <div className="thought-box" tabIndex={0}>
      {loading ? <p className="hint">Reading its thinking…</p> : detail ? <p className="thought-words">{detail.text}</p> : <p className="hint">Its thinking is not kept any more.</p>}
    </div>
  )
}

/**
 * One thing the agent did, in one line: its mark, what it did to what, and how long it took. Success has no mark of its own: a
 * step that runs turns and counts its time, and one that failed is red. A command opens to all of it and what it printed; a
 * thought whose words were kept opens to them.
 */
function StepRow({ entry, taskKey }: { entry: LogEntry; taskKey: string }): ReactNode {
  const mayRun = useContext(StepsRun)
  const running = entry.status === 'running' && mayRun
  // Its result never came, and nothing of the task runs any more: it was stopped under it.
  const stopped = entry.status === 'running' && !mayRun
  const look = lookOf(entry, running)
  const opens = entry.kind === 'command' || entry.step === 'code' || (entry.kind === 'step' && entry.step === 'think' && !!entry.more)
  const [open, setOpen] = useKeptState(`open:step:${taskKey}:${entry.id}`, false)
  const ticking = running && realTime(entry.at)
  const now = useNow(ticking)
  // (A thought says how long it took in its words.)
  const time = ticking ? (now >= entry.at ? clock(now - entry.at) : undefined) : entry.took !== undefined && entry.step !== 'think' ? stepTime(entry.took) : undefined
  const line = (
    <>
      <span className="row-icon" aria-hidden="true">
        {running ? <i className="row-spin" /> : <Icon name={entry.status === 'failed' ? 'alert' : look.icon} size={13} />}
      </span>
      <span className="row-words">
        <span className="row-verb">{look.verb}</span>
        {look.what !== undefined && (
          <>
            {' '}
            <span className="row-what">{look.what}</span>
          </>
        )}
      </span>
      {opens && (
        <span className="row-caret" aria-hidden="true">
          <Icon name="chevron" size={11} />
        </span>
      )}
      {entry.status === 'declined' && <span className="row-note">refused</span>}
      {entry.status === 'failed' && <span className="row-note">failed</span>}
      {(stopped || entry.status === 'stopped') && <span className="row-note quiet">stopped</span>}
      {/* A clock that runs is for the eye only: read out, it would speak every second. */}
      {time && (
        <span className="row-time" aria-hidden={ticking || undefined}>
          {time}
        </span>
      )}
    </>
  )
  const kind = entry.kind === 'step' ? entry.step : entry.kind
  return (
    <div className={`step-row${entry.kind === 'command' ? ' task-cmd' : ''}${open ? ' open' : ''}`} data-kind={kind} data-status={stopped ? 'stopped' : entry.status}>
      {opens ? (
        <button type="button" className="row-line" aria-expanded={open} title={look.whole || undefined} onClick={() => setOpen((was) => !was)}>
          {line}
        </button>
      ) : (
        <div className="row-line" title={look.whole || undefined}>
          {line}
        </div>
      )}
      {open && (entry.kind === 'command' || entry.step === 'code' ? <CommandBox entry={entry} taskKey={taskKey} running={running} stopped={stopped} /> : <ThoughtBox entry={entry} taskKey={taskKey} />)}
    </div>
  )
}

/** Any entry that is not something said, as its row (or rows). */
function Rows({ entry, taskKey }: { entry: LogEntry; taskKey: string }): ReactNode {
  if (entry.kind === 'files') return <FileRows entry={entry} taskKey={taskKey} />
  if (entry.kind === 'command' || entry.kind === 'step' || entry.kind === 'asked') return <StepRow entry={entry} taskKey={taskKey} />
  return <NoteRow text={entry.text} />
}

type AnswerProps = {
  entry: LogEntry; agent: string; fresh: boolean; remote?: boolean; onQuote?: (text: string) => void
}

// Keep the transcript quiet once the agent has spoken. A failed intermediate
// command is part of Activity even if a later retry succeeds.
function Activity({ steps, taskKey, turn, answer, review }: {
  review?: boolean
  steps: LogEntry[]; taskKey: string; turn: number; answer?: AnswerProps
}) {
  const [open, setOpen] = useKeptState(`open:activity:${taskKey}:${turn}`, false)
  return <>
    {answer && <Said key={answer.entry.id} {...answer} activity={{ open, toggle: () => setOpen(was => !was) }} />}
    <details className="simple-activity" hidden={!!answer && !open} open={open} onToggle={e => setOpen(e.currentTarget.open)}>
      <summary><Icon name="chevron" size={13} />{review ? steps.length+(steps.length===1?' earlier step':' earlier steps') : 'Activity'}</summary>
      {open && <div className="activity-rows">{steps.map(entry => <Rows entry={entry} key={entry.id} taskKey={taskKey} />)}</div>}
    </details>
  </>
}

function Said({ entry, agent, fresh, remote, onQuote, activity }: AnswerProps & {
  activity?: { open: boolean; toggle(): void }
}): ReactNode {
  const box = useRef<HTMLDetailsElement>(null)
  const quote = onQuote && cleanQuote(richPreview(entry.text))
  function close() {
    if (!box.current) return
    box.current.open = false
    box.current.querySelector('summary')?.focus()
  }
  return <div className="simple-answer" role="group" aria-label={agent}>
    <div className={fresh ? 'task-agent fresh' : 'task-agent'} data-quotable="" data-copy-text={entry.text}>
      <Markdown text={entry.text} localFiles={!remote} />
    </div>
    {entry.text && <details ref={box} className="simple-more"
      onKeyDown={e => { if (e.key === 'Escape' && box.current?.open) { e.stopPropagation(); close() } }}
      onBlur={e => { if (!e.currentTarget.contains(e.relatedTarget)) e.currentTarget.open = false }}>
      <summary aria-label="Message options"><Icon name="more" size={16} /></summary>
      <div>
        {realTime(entry.at) && <When at={entry.at} />}
        {quote && <button type="button" className="link" onClick={() => { close(); onQuote?.(quote) }}>Quote</button>}
        <CopyButton text={entry.text} label="Copy the answer" />
        {activity && <button type="button" className="link" aria-expanded={activity.open}
          onClick={() => { close(); activity.toggle() }}>{activity.open ? 'Hide activity' : 'Show activity'}</button>}
      </div>
    </details>}
  </div>
}

/** The pictures read so far, by task and key: a picture shown again is not asked for again. */
const picturesRead = new Map<string, Promise<string | null>>()
function pictureOf(taskKey: string, picture: string): Promise<string | null> {
  const at = `${taskKey}\n${picture}`
  let found = picturesRead.get(at)
  if (!found) {
    // One that could not be read is asked for again the next time it is shown (its conversation may be read again by then).
    const forget = (): null => {
      picturesRead.delete(at)
      return null
    }
    found = api.runnerPicture(taskKey, picture).then((src) => src ?? forget(), forget)
    picturesRead.set(at, found)
    while (picturesRead.size > 30) picturesRead.delete(picturesRead.keys().next().value as string)
  }
  return found
}

/** The pictures pasted into a reply that were read so far, by file: a picture shown again is not asked for again. */
const pastedRead = new Map<string, Promise<string | null>>()
function pastedOf(taskKey: string, file: string): Promise<string | null> {
  const key = JSON.stringify([taskKey, file])
  let found = pastedRead.get(key)
  if (!found) {
    // One that could not be read is asked for again the next time it is shown.
    const forget = (): null => {
      pastedRead.delete(key)
      return null
    }
    found = api.pastedPicture(file).catch(() => null).then(src => src ?? api.runnerPicture(taskKey, file)).then(src => src ?? forget(), forget)
    pastedRead.set(key, found)
    while (pastedRead.size > 30) pastedRead.delete(pastedRead.keys().next().value as string)
  }
  return found
}

const sharedPictures = new Map<string, Promise<string | null>>()
type PictureReader = (picture: string) => Promise<string | null>

function sharedPicture(taskKey: string, picture: string, read: PictureReader): Promise<string | null> {
  const key = JSON.stringify([taskKey, picture])
  const found = sharedPictures.get(key)
  if (found) return found
  const reading = read(picture).catch(() => null).then(src => {
    if (!src) sharedPictures.delete(key)
    return src
  })
  sharedPictures.set(key, reading)
  while (sharedPictures.size > 6) sharedPictures.delete(sharedPictures.keys().next().value!)
  return reading
}

/**
 * A picture in what the person said: small in its card, with its own proportions (a wide strip is shown whole, not cut to a box), in a
 * place of a size of its own before it comes; pressed, it opens whole over the window. One no longer kept says so. `pasted`: `picture` is the file of one pasted into the
 * reply box (Togle keeps it a week), not the key of one in the agent's record.
 */
function Picture({ taskKey, picture, index, pasted, read, name }: { taskKey: string; picture: string; index: number; pasted?: boolean; read?: PictureReader; name?: string }): ReactNode {
  const [src, setSrc] = useState<string | null | undefined>(undefined)
  const [open, setOpen] = useState(false)
  const button = useRef<HTMLButtonElement>(null)
  useEffect(() => {
    let live = true
    const load = (): void => { void (read ? sharedPicture(taskKey, picture, read) : pasted ? pastedOf(taskKey, picture) : pictureOf(taskKey, picture)).then(found => {
      if (live) setSrc(found)
    }) }
    const target = button.current
    const observer = read && target && new IntersectionObserver(([entry], watch) => {
      if (!entry.isIntersecting) return
      watch.disconnect()
      load()
    })
    if (observer && target) observer.observe(target)
    else load()
    return () => {
      live = false
      if (observer) observer.disconnect()
    }
  }, [taskKey, picture, pasted, read])
  const label = name ?? `Picture ${index + 1}`
  if (src === null && pasted && name) return <span className="sent-file" title={picture}><Icon name="file" size={14} />{name}</span>
  if (src === null) return <span className="you-picture gone">{read ? `${label} · Preview unavailable` : 'The picture is no longer kept'}</span>
  return (
    <>
      <button
        ref={button}
        type="button"
        className={src ? 'you-picture' : 'you-picture waiting'}
        aria-label={`${label}: open it`}
        title="Open the picture"
        disabled={!src}
        onClick={(event) => {
          // The keys come back here when it closes.
          event.currentTarget.focus()
          setOpen(true)
        }}
      >
        {src && <img src={src} alt="" />}
      </button>
      {open && src && <PictureOver src={src} label={label} onClose={() => setOpen(false)} />}
    </>
  )
}

/** Keep the active request in view. An expanded message scrolls normally. */
function YouCard({ entry, at, fresh, pinned, taskKey, sending, remote, readPicture }: { entry: LogEntry; at?: number; fresh?: boolean; pinned: boolean; taskKey: string; sending?: Sending; remote?: boolean; readPicture?: PictureReader }): ReactNode {
  const box = useRef<HTMLDivElement>(null)
  const [long, setLong] = useState(false)
  // "Show all" on a long message stays pressed when the person leaves the task and comes back.
  const [whole, setWhole] = useKeptState(`open:you:${taskKey}:${entry.id}`, false)
  const pictures = remote ? [] : entry.images ?? []
  const files = remote ? [] : youFiles(entry)
  const attachments = entry.attachments ?? []
  const hasFiles = pictures.length + files.length + attachments.length > 0
  const words = youWords(entry)
  const delivery = sending?.delivery ?? (remote && entry.delivery === 'sent' ? 'sent' : 'taken')
  const uncertain = delivery === 'failed' && checkTerminal(sending?.error)
  const deliveryLabel = uncertain ? remoteDeliveryLabel.unconfirmed : remote && delivery === 'taken' ? remoteDeliveryLabel.delivered : remote && delivery === 'sent' ? remoteDeliveryLabel.sent : undefined
  // A reply that quotes a part of a message is drawn as that part over the reply.
  const quoted = splitQuote(words)
  const body = quoted?.reply ?? words
  const markdown = useMemo(() => userMessageMarkdown(body), [body])
  useLayoutEffect(() => {
    const el = box.current
    if (!el || whole) return
    const measure = (): void => {
      if (el.isConnected) setLong(el.scrollHeight > el.clientHeight + 2)
    }
    measure()
    if (typeof ResizeObserver === 'undefined') return
    const watch = new ResizeObserver(measure)
    watch.observe(el)
    return () => watch.disconnect()
  }, [entry.text, whole])
  return (
    <div className={`you-row${pinned && !whole ? ' pinned' : ''}${fresh ? ' fresh' : ''}`} title={at ? new Date(at).toLocaleString() : undefined} data-delivery={delivery} data-unconfirmed={uncertain || undefined}>
      <div className="you-head">
        <span className="you-label">You</span>
        {at !== undefined && <When at={at} />}
        {/* Every message of the person's has its ticks: two in the accent when the agent took it in (all that its record holds), and while a
            message just sent is on its way, how far it got. */}
        {entry.queued ? <span className="you-label">Queued</span> : <Ticks state={delivery} label={deliveryLabel} />}
      </div>
      {(words || !hasFiles) && (
        <div
          ref={box}
          className={`task-you${long && !whole ? ' clamped' : ''}${whole ? ' whole' : ''}`}
          data-quotable=""
          data-copy-text={body}
          onFocusCapture={() => { if (long && !whole) setWhole(true) }}
        >
          {quoted && <QuoteBlock text={quoted.quote} />}
          {body && <Markdown text={markdown} localFiles={!remote} />}
        </div>
      )}
      {hasFiles && (
        <div className="you-pictures">
          {pictures.map((picture, index) => <Picture key={picture} taskKey={taskKey} picture={picture} index={index} />)}
          {files.map((file, index) => attachmentPictureType(file)
            ? <Picture key={file} taskKey={taskKey} picture={file} index={pictures.length + index} pasted
                name={isChatPicture(file) ? undefined : file.split(/[\\/]/).pop()} />
            : <span key={file} className="sent-file" title={file}><Icon name="file" size={14} />{file.split(/[\\/]/).pop()}</span>)}
          {attachments.map(({ name, picture }, index) => picture && readPicture
            ? <Picture key={`${picture}:${index}`} taskKey={taskKey} picture={picture} index={index} name={name} read={readPicture} />
            : <span key={`${name}:${index}`} className="sent-file"><Icon name="file" size={14} />{name}</span>)}
        </div>
      )}
      {sending?.delivery === 'failed' && (
        <p className="sent-failed" role="alert">
          <span>{uncertain ? <><strong>{remoteDeliveryLabel.unconfirmed}.</strong> {terminalCheckHelp(!!sending.openTerminal)}</> : `Not sent.${sending.error ? ` ${sending.error}` : ''}`}</span>
          {uncertain && sending.openTerminal && <button type="button" className="link" onClick={sending.openTerminal}>Open Terminal</button>}
          {!uncertain && sending.retry && <button type="button" className="link" onClick={sending.retry}>Try again</button>}
          {sending.forget && <button type="button" className="link" onClick={sending.forget}>{uncertain ? 'Dismiss' : 'Remove'}</button>}
        </p>
      )}
      {(long || whole) && (
        <button type="button" className="link you-more" aria-expanded={whole} onClick={() => setWhole((was) => !was)}>
          {whole ? 'Show less' : 'Show all'}
        </button>
      )}
      {pinned && !whole && <span className="you-fade" aria-hidden="true" />}
    </div>
  )
}

interface Turn {
  key: number
  you?: LogEntry
  rest: LogEntry[]
}

/** A message the person just sent that the conversation draws before the agent's record has it: how far it got, and what to do when it did not go in. */
export interface Sending {
  delivery: Delivery
  error?: string
  openTerminal?: () => void
  retry?: () => void
  forget?: () => void
}

/** A conversation as its turns: each starts with what the person said (the first may start with the agent). */
function turnsOf(entries: readonly LogEntry[]): Turn[] {
  const turns: Turn[] = []
  for (const entry of entries) {
    if (entry.kind === 'you') turns.push({ key: entry.id, you: entry, rest: [] })
    else {
      if (!turns.length) turns.push({ key: entry.id, rest: [] })
      turns[turns.length - 1].rest.push(entry)
    }
  }
  return turns
}

/** The turn a conversation is at, by what it starts with: to tell a new turn from the one that was there. */
export function lastTurnKey(entries: readonly LogEntry[]): number | undefined {
  return entries.findLast(entry => entry.kind === 'you')?.id ?? entries[0]?.id
}

const isPlan = (entry: LogEntry): boolean => entry.kind === 'step' && entry.step === 'plan'

/**
 * What the person said, as words: with its pictures shown, the words that stand in for them ("[Image #1]") are not said again, and nor
 * are the paths of the pictures pasted into the reply box (those are drawn too: `youFiles`).
 */
export function youWords(entry: LogEntry): string {
  // Claude's stored captions include its terminal chips. Codex has already identified its chips by byte range.
  return splitPictures(entry.images?.some(key => key.startsWith('image:')) ? entry.text.replace(/\[Image #\d+\]\s*/g, '').trim() : entry.text).words
}

/** The files of the pictures pasted into the reply box that went with what the person said. */
export const youFiles = (entry: LogEntry): string[] => splitPictures(entry.text).files

/** What the person asked in one turn, for the rail beside the conversation: the turn's key, the words, and when they were said. */
export interface Prompt {
  key: number
  text: string
  at?: number
}

/** The questions of a conversation, turn by turn. A turn that starts with the agent, or with nothing said, has none. */
export function promptsOf(entries: readonly LogEntry[]): Prompt[] {
  const prompts: Prompt[] = []
  for (const turn of turnsOf(entries.filter((entry) => !isPlan(entry)))) {
    if (!turn.you) continue
    // A question that quotes a part of a message is named by what was answered, not by the part quoted.
    const said = youWords(turn.you)
    const files = youFiles(turn.you)
    const attachment = files.some(file => !isChatPicture(file)) ? files.map(file => file.split(/[\\/]/).pop()).join(', ')
      : turn.you.images?.length || files.length ? 'A picture' : ''
    const text = (splitQuote(said)?.reply ?? said).replace(/\s+/g, ' ').trim() || attachment
    if (text) prompts.push({ key: turn.key, text, ...(realTime(turn.you.at) ? { at: turn.you.at } : {}) })
  }
  return prompts
}

/** Messages stay in order. Each turn has one optional activity disclosure.
 * Keep approval requests and failure notices visible outside the disclosure. */
export function Thread({ entries, agent, state, progress, active = true, taskKey, known = null, pending, review, hasEarlier,
  stepsRun = state === 'working' || state === 'waiting', sending, remote, readPicture, onQuote }: {
  review?: TaskReview
  hasEarlier?: boolean
  entries: LogEntry[]
  agent: string
  state: TaskState
  progress?: string
  pending?: TaskView['pending']
  active?: boolean
  taskKey: string
  known?: ReadonlySet<number> | null
  stepsRun?: boolean
  sending?: ReadonlyMap<number, Sending>
  remote?: boolean
  readPicture?: PictureReader
  onQuote?: (text: string) => void
}) {
  const now = Date.now()
  const shown = pending ? commandsWithApproval(entries, pending) : entries
  const turns = turnsOf(shown.filter((entry) => !isPlan(entry)))
  const isNew = (id: number): boolean => !!known && !known.has(id)
  // Only fold a short, delivered opening request into the brief. Preserve
  // attachments, quoted messages, long prompts and pending delivery controls.
  const first = turns[0]?.you
  const brief = review && first && !hasEarlier && isPlainBrief(first.text) && first.delivery!=='sent' &&
    !first.images?.length && !first.attachments?.length && !youFiles(first).length &&
    !first.queued && !sending?.has(first.id) && !splitQuote(first.text) ? youWords(first) : undefined
  const blocks: ReactNode[] = []
  let day: number | undefined
  turns.forEach(turn => {
    const asked = turn.you && realTime(turn.you.at) ? turn.you.at : undefined
    // The day, where the conversation goes over one, and at its start when that was not today.
    if (asked !== undefined && !sameDay(asked, day ?? now)) {
      blocks.push(
        <div key={`day-${turn.key}`} className="thread-day" role="separator">
          {dayOf(asked, now)}
        </div>
      )
    }
    if (asked !== undefined) day = asked
    const steps = turn.rest.filter(entry => entry.kind === 'step' || entry.kind === 'command' || entry.kind === 'files')
    const answer = turn.rest.findLast(entry => entry.kind === 'agent' && entry.text)
    const messages: ReactNode[] = []
    for (const entry of turn.rest) {
      if (entry.kind === 'step' || entry.kind === 'command' || entry.kind === 'files') {
        if ((!answer || review) && entry === steps[0])
          messages.push(<Activity key="activity" steps={steps} taskKey={taskKey} turn={turn.key} review={!!review} />)
      } else if (entry.kind === 'agent') {
        const props = { entry, agent, fresh: isNew(entry.id), remote, onQuote }
        messages.push(!review && entry === answer && steps.length
          ? <Activity key="activity" steps={steps} taskKey={taskKey} turn={turn.key} answer={props} />
          : <Said key={entry.id} {...props} />)
      } else messages.push(<Rows key={entry.id} entry={entry} taskKey={taskKey} />)
    }
    blocks.push(
      <div key={turn.key} className="turn" data-turn={turn.key}>
        {turn.you && !(brief && turn.you===first) && <YouCard entry={turn.you} pinned={!turn.you.queued} at={asked} fresh={isNew(turn.you.id)} taskKey={taskKey} sending={sending?.get(turn.you.id)} remote={remote} readPicture={readPicture} />}
        {messages}
      </div>
    )
  })
  const status = active && !review?.row.item.done && chatTurnStatus(state, progress, shown.at(-1)?.kind === 'agent')
  return <StepsRun.Provider value={active && stepsRun}>
    {review && <ReviewIntro review={review} brief={brief}/>}
    {blocks}
    {status && <div className="chat-progress" role="status" aria-live="polite" aria-atomic="true" data-state={state}>
      <span className="chat-progress-dots" aria-hidden="true"><i /><i /><i /></span>
      <span className="chat-progress-text" dir="auto">{status}</span>
    </div>}
    {review && <ReviewActions review={review}/>}
  </StepsRun.Provider>
}

// ---- Beside the thread ----

/** The checklist of the turn at hand: the last one the agent kept in its last turn, if it kept one. */
export function currentPlan(entries: readonly LogEntry[]): PlanItem[] | undefined {
  for (let at = entries.length - 1; at >= 0; at--) {
    const entry = entries[at]
    if (entry.kind === 'you') return undefined
    // Kept from growing without end here too, for a list that was long when it was read.
    if (isPlan(entry) && entry.plan?.length) return tidyPlan(entry.plan)
  }
  return undefined
}

/**
 * The agent's own checklist for the turn at hand, by the reply box, as its own screen draws it: each thing on it in the agent's order,
 * done, being done or still to do. Chat mirrors the agent's screen in a simpler look, so none of the list is left out or counted:
 * it is open while something is left to do, and folded to its count once all of it is done (a press opens or folds it); folded it
 * names the item being done. It does not grow with its list: it has a height of its own, and a longer list scrolls in it. The item
 * being done is brought into view when it changes (with none being done, the next one to do; with all done, the last), and where the
 * person scrolled to stays until then.
 */
export function PlanCard({ plan, keep, compact }: { compact?: boolean; plan: PlanItem[]; keep: string }): ReactNode {
  const done = plan.filter((item) => item.state === 'done').length
  // Opened or folded as the person left it (`keep`: which task, which turn); undefined until they press.
  const [open, setOpen] = useKeptState<boolean | undefined>(`open:plan:${keep}${done===plan.length?' finished':''}`, undefined)
  const shown = open ?? (!compact && done < plan.length)
  const now = plan.find((item) => item.state === 'doing')
  const items = useRef<HTMLUListElement>(null)
  const current = ((): number => {
    const doing = plan.findIndex((item) => item.state === 'doing')
    if (doing >= 0) return doing
    const next = plan.findIndex((item) => item.state === 'todo')
    return next >= 0 ? next : plan.length - 1
  })()
  useLayoutEffect(() => {
    const list = items.current
    const row = list?.children[current] as HTMLElement | undefined
    if (!shown || !list || !row) return
    // Only the list moves, never the pane around it; the row before the current one shows with it, as what was just finished.
    if (row.offsetTop < list.scrollTop || row.offsetTop + row.offsetHeight > list.scrollTop + list.clientHeight) list.scrollTop = Math.max(0, row.offsetTop - row.offsetHeight * 1.5)
  }, [shown, current])
  return (
    <section className="task-plan" aria-label="Its checklist">
      <button type="button" className="plan-head" aria-expanded={shown} onClick={() => setOpen(!shown)}>
        <Icon name="chevron" size={12} />
        <span className="plan-title">Checklist</span>
        <span className="plan-count">
          {done} of {plan.length} done
        </span>
        {!shown && now && <span className="plan-now">{now.text}</span>}
      </button>
      {shown && (
        <ul className="plan-items" ref={items}>
          {plan.map((item, index) => (
            <li key={index} data-state={item.state}>
              <span className="plan-mark" aria-hidden="true">
                {item.state === 'done' ? <Icon name="check" size={11} /> : item.state === 'doing' ? <i className="row-spin" /> : <i className="plan-todo" />}
              </span>
              <span className="plan-text">{item.text}</span>
              <span className="sr-only">{item.state === 'done' ? ', done' : item.state === 'doing' ? ', being done' : ', to do'}</span>
            </li>
          ))}
        </ul>
      )}
    </section>
  )
}
