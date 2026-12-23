import { accountLabel, profileAgent } from '@shared/agent-account'
import { setupAgent } from '@shared/agent-setup'
import { offerFor, UpgradeRecovery } from './AgentUpgrade'
import { upgradeProblem } from '@shared/agent-upgrade'
import { AgentSignIn, canSignIn } from './AgentSignIn'
import { codexPaused, LocalCodexSignIn } from './LocalCodexSignIn'
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ClipboardEvent, type CSSProperties, type DragEvent as ReactDragEvent, type FormEvent, type HTMLAttributes, type KeyboardEvent, type MouseEvent as ReactMouseEvent, type ReactNode } from 'react'
import { AGENT_INSTALLS, agentQueueWords, changedFiles, CLAUDE_FOLDER_TRUST_REQUIRED, CODEX_THREAD_IN_USE, hasActiveTurn, KNOWN_AGENTS, isFresh, needsYou, slashList, type AgentSetupIssue, type LogEntry, type RunnerStatus, type TaskDetail, type TaskOffers, type TaskView, type ViewRequest } from '@shared/runner'
import { approvalConfirmation, approvalTitle, canReviewApproval, connectorTitle, type ApprovalChoice } from '@shared/remote-approval'
import { canReopenChat, desktopHandoff, deviceUpdateInstructions, remoteTaskKey, type DeviceTasks, type QueuedRemoteReply, type RemoteAct, type RemoteGroupChange, type RemoteReplyConfirmation, type RemoteReplyResult, type RemoteTask, type RemoteTaskGroup, type ReplyOutboxSnapshot } from '@shared/reach'
import { desktopProduct, releaseChannel } from '@shared/product'
import { nativeChatSource, nativeChatWindowCopy } from '@shared/native-chat-copy'
import { promptPreview, type PhoneDelivery } from '@shared/phone-report'
import { useChatPreview } from './TaskSessionRow'
import { matchesSessionFilter, RECENT_SESSION_HINT, SESSION_FILTERS, sessionFilterCounts, type SessionFilter } from '@shared/session-filters'
import { backgroundCount, needsTerminalDecision, terminalDecisionText, sessionStatus, waitingOnBackground, waitingOnQuestion } from '@shared/session-status'
import { useReach } from './Devices'
import { openSettings } from './open-settings'
import { useHotkeys } from './hotkeys'
import { Icon } from './Icon'
import { useChecklist, useTodo } from './Todo'
import { PersonalTask, ReplyMic, ReviewHeader, ReviewIntro, ReviewActions, type TaskReview } from './TaskReview'
import { AGENTS_FOUND, keepAnswer, keptAnswer, TASKS_LISTED, useKeptState, WaitLine } from './kept'
import { AgentLead, AgentMark, agentOf } from './AgentMark'
import { useGeni } from './geni/desktop'
import { backgroundKeys } from '@shared/work'
import { LinkTask } from './WorkLinks'
import { AccountLimits, AgentUsage, AgentUsageList, CombinedAgentUsage, SharedAgentUsageList } from './AgentUsage'
import { DETAIL_MIN, LIST_COLLAPSE_BELOW, LIST_MAX, LIST_MIN, setPanes, usePanes } from './panes'
import { PointMenu, type Point } from './PointMenu'
import { FormOver } from './Rows'
import { ResizeHandle } from './ResizeHandle'
import { applyGroupChange, madeKey, NO_GROUPS, ownGroupOf, projectFolderOf, projectKeyOf, subjectFolded, type GroupChange, type TaskGroups } from '@shared/task-groups'
import { cleanQuote, replyWords, withQuote, splitQuote } from '@shared/quote'
import { attachmentCount, isChatPicture, rasterType, splitPictures } from '@shared/pasted-pictures'
import { attachmentName, ATTACHMENT_BYTES, type FileInput } from '@shared/remote-attachments'
import { knownWith, placeSent, SENT_GIVE_UP_MS, tailDelivery, type SentMessage } from '@shared/sent-messages'
import { hideSecrets } from '@shared/secret-redaction'
import { messageOf, QuoteBar, QuoteBlock, QuoteFloat, selectionIn, useQuoteSpot, wordsOfMessage } from './Quote'
import { RequestCard } from './RequestCard'
import { ConnectorSignIn } from './ConnectorSignIn'
import { declineOnly, signInChoices } from '@shared/connector-signin'
import { CodexQuestionCard, CodexQuestions } from './CodexQuestions'
import { AttachButton, PictureChips, attachmentMessage, fileDrop, readSelectedAttachments, useAttached, type Attached } from './ReplyPictures'
import { StateMark, type MarkKind } from './StateMark'
import { currentPlan, lastTurnKey, PlanCard, promptsOf, Thread, useChatResize, useHistory, useModel, youWords, type Sending } from './TaskThread'
import { modelLine, modelTitle } from '@shared/model-words'
import { Ticks } from './Ticks'
import { followSharedConversation, pruneSharedConversations, SharedConversation, sharedEntries, SharedUsage, sharesConversation, useSharedConversation, warmSharedConversation } from './SharedConversation'
import { ThreadRail } from './ThreadRail'
import { pruneRemoteScreens, TerminalView } from './TerminalView'
import { FolderTrustReview } from './FolderTrustReview'

const api = window.togle

// Nothing sent yet, nothing queued: one list each, so that a state that is back to it is not kept.
type LocalSentMessage = SentMessage & { copyFiles?: Attached[] }
const NO_SENT: LocalSentMessage[] = []
const NO_WORDS: string[] = []

interface ReplyRecall {
  draft: string
  replies: string[]
  at: number
  earlierThan?: number
  loading?: boolean
}

function repliesNewestFirst(entries: readonly LogEntry[]): string[] {
  const replies: string[] = []
  for (const entry of entries) {
    if (entry.kind !== 'you') continue
    const words = youWords(entry)
    const reply = splitQuote(words)?.reply ?? words
    if (reply.trim()) replies.push(reply)
  }
  return replies.reverse()
}

/** The next id of a message sent from here (they are told apart by it; the thread draws them with the same number below 0). */
let sentCounter = 1

// An agent that is not working says Idle, not Done: its session is still open and takes the next message.
// How often the list is asked for again: what runs in a terminal of its own sends no message when it changes.
const REFRESH_MS = 4_000
// The space under the reply part that floats over the foot of the conversation, in px (its `bottom` in the stylesheet): the conversation keeps room for it.
const DOCK_FOOT = 12
// The task looked at last, for when the screen is opened again.
// The task shown, kept while the page lives (a screen left and come back to) and over a page that loads again.
let remembered: string | undefined = (() => {
  try {
    return sessionStorage.getItem('togle.selected') || undefined
  } catch {
    return undefined
  }
})()
// Where each thread was read to when its task was last on screen, and the list's own scroll: kept while the window is open, so that a
// place drawn again is where it was left.
const threadScrolls = new Map<string, { top: number; stick: boolean }>()
function readFromEnd(key:string) {
  threadScrolls.delete(key)
  followSharedConversation(key)
}
let listScroll = 0
// What was asked for from outside (a notice, the to-do list) is taken once: Agents drawn again later does not go back to it.
let focusTaken = 0
let sessionTaken = 0
let cardTaken = 0
export type TaskDestination = {
  view: 'cards' | 'session' | 'list'
  request?: string
  handoff?: { command: string; folder: string; held?: string }
}
export type TaskFocus = { key: string; seq: number; destination?: TaskDestination }
// Keep the task list and installed agents while navigating between pages.
const KEPT_TASKS = TASKS_LISTED
const KEPT_STATUS = AGENTS_FOUND
// What Togle saw of each task it runs (its own log), read last: a task opened again shows it at once. A few dozen at most.
const logs = new Map<string, LogEntry[]>()
function keepLog(key: string, entries: LogEntry[]): void {
  logs.delete(key)
  logs.set(key, entries)
  while (logs.size > 24) logs.delete(logs.keys().next().value as string)
}

const errorText = (error: unknown): string => (error as Error).message.replace(/^Error invoking remote method '[^']+': (Error: )?/, '')
const baseName = (folder: string): string => folder.replace(/[\\/]+$/, '').split(/[\\/]/).pop() || folder
const matchesSession = (query: string, title: string, agent: string): boolean =>
  title.toLowerCase().includes(query) || agent.toLowerCase().includes(query)

/** When a scheduled job runs next, as a person says it: "4:00 PM", "tomorrow 8:00 AM", "Mon 9:00 AM". */
function nextTime(at: number, now: number): string {
  const when = new Date(at)
  const today = new Date(now)
  const time = when.toLocaleTimeString(undefined, { hour: 'numeric', minute: '2-digit' })
  const days = Math.round((new Date(when.getFullYear(), when.getMonth(), when.getDate()).getTime() - new Date(today.getFullYear(), today.getMonth(), today.getDate()).getTime()) / 86_400_000)
  return days <= 0 ? time : days === 1 ? `tomorrow ${time}` : `${when.toLocaleDateString(undefined, { weekday: 'short' })} ${time}`
}

function ago(at: number, now: number): string {
  if (!at) return ''
  const minutes = Math.max(0, Math.round((now - at) / 60_000))
  if (minutes < 1) return 'just now'
  if (minutes < 60) return `${minutes} min ago`
  const hours = Math.round(minutes / 60)
  if (hours < 24) return `${hours} h ago`
  const days = Math.round(hours / 24)
  return days === 1 ? 'yesterday' : `${days} days ago`
}

const isDetail = (value: unknown): value is TaskDetail => typeof value === 'object' && value !== null && 'task' in value && 'log' in value
const NO_OFFERS: TaskOffers = { commands: [], models: [] }
// The tallest the list of an agent's commands gets, in pixels: about seven rows, and the rest scrolls.
const SLASH_LIST_HEIGHT = 208

// A task on another of the person's devices is picked by its device and its key there.
const REMOTE = 'remote:'
const remoteKey = remoteTaskKey

/** A task is shown as its agent's own screen (Terminal), or as its conversation, a card for what it asks and a reply box (Chat). Kept as `session` and `cards`. */
type View = 'cards' | 'session'

/** The tasks the person's other devices share, kept current. */
function useRemoteTasks(member: boolean | undefined): DeviceTasks[] | undefined {
  const [remote, setRemote] = useState<DeviceTasks[] | undefined>(() => keptAnswer('agents.devices'))
  useEffect(() => {
    if (!member) {
      if (member === false) {
        setRemote(undefined)
        keepAnswer('agents.devices', undefined)
        pruneSharedConversations([])
        pruneRemoteScreens([])
      }
      return
    }
    let live = true
    let reading = 0
    const read = (): void => {
      const request = ++reading
      void api.reachRemoteTasks().then(list => {
        if (!live || request !== reading) return
        const shared = Array.isArray(list) ? list : []
        pruneSharedConversations(shared)
        pruneRemoteScreens(shared)
        keepAnswer('agents.devices', shared)
        setRemote(shared)
      }, () => undefined)
    }
    read()
    const off = api.onReachChanged(read)
    return () => { live = false; off() }
  }, [member])
  return member === false ? [] : remote
}

// ---- How the list is organized: by project, then by what the work is about, then by where each task stands ----

/** The mark in the list and the open conversation follows the displayed status. */
const chipMark = (state: ReturnType<typeof sessionStatus>['state'], schedule?: string): MarkKind =>
  state === 'idle' ? (schedule ? 'resting' : 'done') : state

type TaskStatus = Pick<TaskView, 'state' | 'setup' | 'signedOut' | 'accountChanged' | 'schedule'> & Pick<RemoteTask, 'monitors' | 'shells' | 'turnOver'>
const backgroundLabels = (items: TaskStatus['monitors']): string[] =>
  Array.isArray(items) ? items.flatMap(item => typeof item?.label === 'string' ? [item.label] : []) : []

function TaskStateChip({ task, lastReported = false }: { task: TaskStatus; lastReported?: boolean }) {
  const { state, label } = sessionStatus(task, !lastReported)
  const details = state === 'watching' ? [...backgroundLabels(task.monitors), ...backgroundLabels(task.shells)] : []
  if (lastReported) details.push(`Last reported by the host · ${sessionStatus(task).label}`)
  return <span className="state-chip" data-state={state} title={details.length ? details.join('\n') : undefined}>
    <StateMark kind={chipMark(state, task.schedule)} still={state !== 'working'} />{label}
  </span>
}

function TaskBackgroundHints({ task }: { task: TaskStatus }) {
  if (waitingOnBackground(task)) return null
  const monitors = backgroundCount(task.monitors?.length ?? 0, 'monitor')
  const shells = backgroundCount(task.shells?.length ?? 0, 'shell')
  return <>
    {monitors && <span className="hint monitors-hint" title={backgroundLabels(task.monitors).join('\n')}>{monitors} active</span>}
    {shells && <span className="hint shells-hint" title={backgroundLabels(task.shells).join('\n')}>{shells} running</span>}
  </>
}
/** Where a task stands, in the order a subject lists them: it needs you, it works, it finished and you have not opened it, it is done. */
const standing = (task: TaskView): number => (needsYou(task) ? 0 : task.state === 'working' ? 1 : isFresh(task) ? 2 : 3)
/** Inside one standing the order holds still: the working ones by name (they change all the time), the others newest first. */
const inOrder = (a: TaskView, b: TaskView): number =>
  standing(a) - standing(b) || (standing(a) === 1 ? a.title.localeCompare(b.title) : b.updatedAt - a.updatedAt) || a.key.localeCompare(b.key)
const byName = (a: string, b: string): number => a.localeCompare(b, undefined, { sensitivity: 'base' })
/** A project is its folder: the same folder, the same project, however its path is written (Windows does not tell case apart). */
const projectKey = (folder: string): string => projectKeyOf(folder, api.platform)
/** The folder a folder is in ("C:\work" for "C:\work\website"): where a project is, to know it by. */
const parentOf = (folder: string): string => folder.replace(/[\\/]+$/, '').replace(/[\\/][^\\/]*$/, '')
/** A scheduled job's row is the job; work outside any project is Everyday; the rest is in a project, its folder. */
const kindOf = (task: TaskView): 'scheduled' | 'everyday' | 'project' => (task.schedule ? 'scheduled' : task.outsideProject || !task.folder ? 'everyday' : 'project')
/** The group Togle puts a task in by itself, by its key (task-groups.ts): main sorts each of these by subject. */
const ownGroup = (task: TaskView): string => ownGroupOf(task, api.platform)

/**
 * The colors of a group's mark. None is amber, indigo, green or red: those say how a task stands. A group keeps its color:
 * a project's is worked out from its folder, a made group's from its id (so a new name keeps it), with nothing kept.
 */
const MARK_COLORS = ['#f29ac6', '#c3a3ff', '#6ec5ef', '#b6d86c', '#a7b0c2']
function markColor(key: string): string {
  let hash = 0
  for (let at = 0; at < key.length; at++) hash = (hash * 31 + key.charCodeAt(at)) >>> 0
  return MARK_COLORS[hash % MARK_COLORS.length]
}
/** The letter on a group's mark: the first letter or digit of its name. */
const markLetter = (name: string): string => (name.match(/[\p{L}\p{N}]/u)?.[0] ?? '?').toLocaleUpperCase()

type GroupKind = 'made' | 'scheduled' | 'everyday' | 'project'
/** What waits for you, works and is new among some tasks. */
interface Counted {
  waiting: number
  working: number
  fresh: number
}
const countsOf = (tasks: (TaskStatus & Pick<TaskView, 'fresh'>)[]): Counted => ({ waiting: tasks.filter(needsYou).length, working: tasks.filter((task) => task.state === 'working' && !waitingOnBackground(task)).length, fresh: tasks.filter(isFresh).length })
interface TaskGroup {
  key: string
  kind: GroupKind
  name: string
  /** A project's folder, and the folder it is in, to know it by; none for the other kinds. */
  folder: string
  where: string
  /** Its tasks under no heading: one just started, one alone in its subject, one the person dropped on the group, or all of them while sorting is off. */
  loose: TaskView[]
  subjects: { name: string; tasks: TaskView[]; counts: Counted }[]
  counts: Counted
  /** A group of Togle's own that the person gave a name: its own name can be given back. */
  renamed: boolean
}

/** A group's mark, the same on the group in the list and on its tasks: a letter on its color, a clock, or a house. */
function GroupMark({ group, size = 'big' }: { group: Pick<TaskGroup, 'kind' | 'key' | 'name'>; size?: 'big' | 'small' }) {
  if (group.kind === 'scheduled' || group.kind === 'everyday') {
    return (
      <span className={`project-mark ${size} ${group.kind}`} aria-hidden="true">
        <Icon name={group.kind === 'scheduled' ? 'clock' : 'home'} size={size === 'big' ? 14 : 10} />
      </span>
    )
  }
  return <span className={`project-mark ${size}`} style={{ background: markColor(group.key) }} data-letter={markLetter(group.name)} aria-hidden="true" />
}

/** Both local and shared project lists use the same card, including the folder line and action placement. */
function TaskGroupCard({ group, folded, hasOpen, drop, section, onFold, onMenu, rename, start, children }: {
  group: Pick<TaskGroup, 'kind' | 'key' | 'name' | 'where' | 'folder'> & { counts?: Counted }
  folded: boolean; hasOpen?: boolean; drop?: boolean; section?: HTMLAttributes<HTMLElement>
  onFold: () => void; onMenu?: (event: ReactMouseEvent) => void; rename?: ReactNode
  start?: { label: string; disabled?: boolean; run(): void }; children: ReactNode
}) {
  const where = group.kind === 'project' ? group.where : group.kind === 'scheduled' ? 'Jobs that run by themselves'
    : group.kind === 'everyday' ? 'Not in a project' : 'Your group'
  return <section className={`task-project ${group.kind}${folded ? ' folded' : ''}${drop ? ' drop' : ''}${hasOpen ? ' has-open' : ''}`}
    aria-label={group.name} {...section}>
    <div className="task-project-head" onContextMenu={onMenu}>
      {rename ?? <button type="button" className="group-fold" aria-expanded={!folded}
        title={group.counts && countWords(group.counts) || undefined} onClick={onFold}>
        <span className="fold-chevron" aria-hidden="true"><Icon name="chevron" size={12} /></span>
        <GroupMark group={group} />
        <span className="task-project-title">
          <span className="task-project-name" title={group.name}>{group.name}</span>
          {where && <span className="task-project-sub"><span className="task-project-where" title={group.folder || undefined}>{where}</span></span>}
        </span>
        {group.counts && <Counts counts={group.counts} />}
      </button>}
      {start && <button type="button" className="ghost icon-only group-new-task" title="New task in this group" aria-label={start.label}
        disabled={start.disabled} onClick={start.run}><Icon name="plus" size={15} /></button>}
    </div>
    {!folded && children}
  </section>
}

const deviceIcon = (role: DeviceTasks['role']) => role === 'computer' ? 'monitor' : role

function DeviceTaskHeading({ name, role = 'computer', status, updatedAt, content, folded, onFold }: {
  name: string; role?: DeviceTasks['role']; status?: string; updatedAt?: number; content: string; folded: boolean; onFold: () => void
}) {
  return <div className="tasks-head">
    <button type="button" className="group-fold device-fold" aria-expanded={!folded} aria-controls={content} onClick={onFold}>
      <span className="fold-chevron" aria-hidden="true"><Icon name="chevron" size={14} /></span>
      <span className="project-mark big device-mark" aria-hidden="true"><Icon name={deviceIcon(role)} size={15} /></span>
      <span className="task-project-title">
        <span className="tasks-label" title={name}>{name}</span>
        {status && <span className="task-project-where" title={updatedAt ? `Last updated ${new Date(updatedAt).toLocaleString()}` : undefined}>{status}</span>}
      </span>
    </button>
  </div>
}

type GroupDevice = { id: string; name: string; available: boolean }

function GroupNameDialog({ initial = '', devices, disabled, onClose, onSave }: {
  initial?: string; devices?: GroupDevice[]; disabled?: boolean; onClose: () => void; onSave: (name: string, device: string) => Promise<unknown>
}) {
  const [name, setName] = useState(initial)
  const [device, setDevice] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const submitting = useRef(false)
  const valid = !!name.trim() && !disabled && (!devices || devices.some(item => item.id === device && item.available))
  const title = initial ? 'Rename group' : 'New group'
  const save = async (): Promise<void> => {
    if (!valid || submitting.current) return
    submitting.current = true
    setBusy(true)
    setError('')
    try {
      await onSave(name.trim(), device)
      onClose()
    } catch (caught) {
      setError(errorText(caught))
    } finally {
      submitting.current = false
      setBusy(false)
    }
  }
  return <FormOver label={title} className="group-name-dialog" busy={busy} onClose={onClose} onSubmit={() => void save()}>
    <h3>{title}</h3>
    <label>Group name<input value={name} onChange={event => setName(event.target.value)} maxLength={60} disabled={busy} required /></label>
    {devices && devices.length > 1 && <label>Device<select value={device} disabled={busy} onChange={event => setDevice(event.target.value)}>
      {devices.map(item => <option key={item.id} value={item.id} disabled={!item.available}>{item.name}</option>)}
    </select></label>}
    {error && <p className="error" role="alert">{error}</p>}
    <div className="row">
      <button type="button" className="small" disabled={busy} onClick={onClose}>Cancel</button>
      <button type="submit" className="primary small" disabled={busy || !valid}>{initial ? 'Save' : 'Create group'}</button>
    </div>
  </FormOver>
}

/** The mark between two parts of where a task is, in its header. */
const CrumbGap = () => <span className="crumb-gap" aria-hidden="true"><Icon name="chevron" size={12} /></span>

function groupOf(base: Omit<TaskGroup, 'loose' | 'subjects' | 'counts'>, tasks: TaskView[], placed: TaskGroups['placed']): TaskGroup {
  // Scheduled jobs keep the order of their names: a job's row stays where it is as it runs.
  const order = base.kind === 'scheduled' ? (a: TaskView, b: TaskView): number => byName(a.title, b.title) || a.key.localeCompare(b.key) : inOrder
  // A task the person moved has the subject they dropped it on, or none: a subject Togle gives it later does not move it.
  const subjectOf = (task: TaskView): string => (base.kind === 'scheduled' ? '' : task.key in placed ? placed[task.key].subject ?? '' : task.subject?.trim() ?? '')
  const subjects = new Map<string, TaskView[]>()
  for (const task of tasks) {
    const subject = subjectOf(task)
    if (subject) subjects.set(subject, [...(subjects.get(subject) ?? []), task])
  }
  // A heading shows once two tasks share it: over one task it would say what the task's own name says.
  const headed = [...subjects.entries()].filter(([, list]) => list.length > 1)
  const underHeading = new Set(headed.flatMap(([, list]) => list.map((task) => task.key)))
  return {
    ...base,
    loose: tasks.filter((task) => !underHeading.has(task.key)).sort(order),
    subjects: headed.sort(([a], [b]) => byName(a, b)).map(([subject, list]) => ({ name: subject, tasks: list.sort(order), counts: countsOf(list) })),
    counts: countsOf(tasks)
  }
}

/**
 * The tasks in groups, each in a place of its own that does not change: the groups the person made, in the order they made
 * them (`withMade`: also the empty ones); scheduled jobs; work outside any project (Everyday); then one group for each project,
 * A to Z by its name (two folders of one name are told apart by the folder they are in). A task the person moved is in the
 * group they put it in. Inside a group, by subject (A to Z), each subject's tasks in the order of where they stand; tasks under
 * no heading come first. Nothing here depends on when a task last changed, except among the ones that are done.
 */
function groupTasks(list: TaskView[], arrangement: TaskGroups, withMade: boolean): TaskGroup[] {
  const made = new Set(arrangement.made.map((group) => madeKey(group.id)))
  const keyOf = (task: TaskView): string => {
    const placed = arrangement.placed[task.key]?.group
    return placed && placed !== 'scheduled' && (!placed.startsWith('made:') || made.has(placed)) ? placed : ownGroup(task)
  }
  const byGroup = new Map<string, TaskView[]>()
  for (const task of list) byGroup.set(keyOf(task), [...(byGroup.get(keyOf(task)) ?? []), task])
  const named = (key: string, own: string): { name: string; renamed: boolean } => ({ name: arrangement.names[key] ?? own, renamed: key in arrangement.names })
  const groups: TaskGroup[] = []
  for (const group of arrangement.made) {
    const tasks = byGroup.get(madeKey(group.id)) ?? []
    if (tasks.length || withMade) groups.push(groupOf({ key: madeKey(group.id), kind: 'made', name: group.name, renamed: false, folder: '', where: '' }, tasks, arrangement.placed))
  }
  for (const kind of ['scheduled', 'everyday'] as const) {
    const tasks = byGroup.get(kind) ?? []
    if (tasks.length) groups.push(groupOf({ key: kind, kind, ...named(kind, kind === 'scheduled' ? 'Scheduled' : 'Everyday'), folder: '', where: '' }, tasks, arrangement.placed))
  }
  const projects = [...byGroup.entries()]
    .filter(([key]) => key.startsWith('project:'))
    .map(([key, tasks]) => {
      const folder = projectFolderOf(tasks.find((task) => ownGroup(task) === key)?.folder ?? key.slice('project:'.length))
      return { key, folder, own: baseName(folder), tasks }
    })
  for (const project of projects) {
    if (projects.filter((other) => other.own.toLocaleLowerCase() === project.own.toLocaleLowerCase()).length > 1) {
      project.own = `${baseName(parentOf(project.folder)) || parentOf(project.folder)}/${project.own}`
    }
  }
  projects
    .map((project) => ({ ...project, ...named(project.key, project.own) }))
    .sort((a, b) => byName(a.name, b.name) || a.key.localeCompare(b.key))
    .forEach((project) => groups.push(groupOf({ key: project.key, kind: 'project', name: project.name, renamed: project.renamed, folder: project.folder, where: parentOf(project.folder) }, project.tasks, arrangement.placed)))
  return groups
}

/** The person's own arrangement (task-groups.ts): what main last sent, read again behind it, with the changes not yet kept laid over it, so a change shows at once. */
const KEPT_GROUPS = 'agents.groups'
function useArrangement(): [TaskGroups, (change: GroupChange, rejectOnError?: boolean) => Promise<void>] {
  const [fromMain, setFromMain] = useState<TaskGroups>(() => keptAnswer<TaskGroups>(KEPT_GROUPS) ?? NO_GROUPS)
  const [pending, setPending] = useState<GroupChange[]>([])
  useEffect(() => {
    let live = true
    const read = (): void => {
      void api.taskGroups().then((groups) => {
        keepAnswer(KEPT_GROUPS, groups)
        if (live) setFromMain((was) => (JSON.stringify(was) === JSON.stringify(groups) ? was : groups))
      }, () => undefined)
    }
    read()
    // Main changes it too: the tasks dropped on a heading that Togle's sorting renamed follow it.
    const off = api.onRunnersChanged(read)
    return () => {
      live = false
      off()
    }
  }, [])
  const change = useCallback((next: GroupChange, rejectOnError = false): Promise<void> => {
    setPending((was) => [...was, next])
    const settle = (): void => setPending((was) => was.filter((item) => item !== next))
    return api.changeTaskGroups(next).then((groups) => {
      keepAnswer(KEPT_GROUPS, groups)
      setFromMain(groups)
      settle()
    }, (error: unknown) => {
      settle()
      if (rejectOnError) throw error
    })
  }, [])
  return [pending.reduce(applyGroupChange, fromMain), change]
}

/** The groups folded, kept in the page between runs, as the view picked for each task is. `fold` folds or opens one (by itself, the other of what it is). */
const FOLDED = 'togle.foldedgroups'
const groupFoldKey = (group: string, earlier: boolean): string => (earlier ? 'earlier:' : 'recent:') + group
function useFolded(): [Set<string>, (key: string, fold?: boolean) => void] {
  const [folded, setFolded] = useState<Set<string>>(() => {
    try {
      const stored = JSON.parse(localStorage.getItem(FOLDED) ?? '[]') as unknown
      const keys = Array.isArray(stored) ? stored.filter((key): key is string => typeof key === 'string') : []
      // Existing unscoped preferences applied to both sections.
      return new Set(keys.flatMap(key => /^(recent|earlier|device):/.test(key) ? [key] : [groupFoldKey(key, false), groupFoldKey(key, true)]))
    } catch {
      return new Set()
    }
  })
  const toggle = useCallback((key: string, fold?: boolean) => {
    setFolded((was) => {
      if (fold !== undefined && was.has(key) === fold) return was
      const next = new Set(was)
      if (next.has(key)) next.delete(key)
      else next.add(key)
      try {
        localStorage.setItem(FOLDED, JSON.stringify([...next].slice(-400)))
      } catch {
        // Not kept: it opens unfolded next time.
      }
      return next
    })
  }, [])
  return [folded, toggle]
}

/** What a dragged task carries: its key. */
const DRAG = 'application/x-togle-task'
/** How long a dragged task stays over a folded box or heading before it opens. */
const SPRING_MS = 500
/** A box, or a heading in one, as one word: what a dragged task is over, and what it opened. */
const spot = (group: string, subject = ''): string => `${group}\n${subject}`

/** What waits, works and is new in a group or a folded heading, in words. */
const countWords = (counts: Counted): string => [counts.waiting && `${counts.waiting} waiting`, counts.working && `${counts.working} working`, counts.fresh && `${counts.fresh} new`].filter(Boolean).join(', ')

/** What waits, works and is new in a group or a folded heading: numbers in the colors of the dots that say it, and the words for a screen reader. */
function Counts({ counts }: { counts: Counted }) {
  const words = countWords(counts)
  if (!words) return null
  return (
    <span className="group-counts" role="img" aria-label={words} title={words}>
      {!!counts.waiting && <span className="count-pill wait">{counts.waiting}</span>}
      {!!counts.working && <span className="count-pill work">{counts.working}</span>}
      {!!counts.fresh && <span className="count-pill fresh">{counts.fresh}</span>}
    </span>
  )
}

/** `focus`: a task to show, asked for from outside (a notice, the to-do list); a new `seq` asks again. */
export function useTaskCatalog() {
  const reach = useReach()
  const listedRemote = useRemoteTasks(reach ? reach.available && reach.standing === 'member' : undefined)
  const checklist = useChecklist()
  return {reach,listedRemote,checklist}
}

export function Tasks({ catalog, section, onSection, focus, resultKeys, closeResults, onOpenCall }: {
  catalog:ReturnType<typeof useTaskCatalog>
  section: 'todo' | 'agents'
  onSection(section:'todo'|'agents'):void
  focus?: TaskFocus; resultKeys?: string[]; closeResults?: () => void; onOpenCall:(id:string)=>void
}) {
  // Keep a single keyed detail tree. A tab change should never create a second
  // terminal or discard a draft, a selection or a conversation's scroll position.
  const [usage, setUsage] = useState(false)
  const mode = section === 'todo' ? 'list' : usage ? 'usage' : 'devices'
  useLayoutEffect(() => { if (section === 'todo') setUsage(false) }, [section])
  // Opened again, the screen starts from what it read last (see kept.tsx), and reads again behind it.
  const [tasks, setTasks] = useState<TaskView[]>(() => keptAnswer<TaskView[]>(KEPT_TASKS) ?? [])
  const [status, setStatus] = useState<RunnerStatus[]>(() => keptAnswer<RunnerStatus[]>(KEPT_STATUS) ?? [])
  const [agentKey, setSelected] = useState<string | undefined>(remembered)
  // Togle's own log of the task shown, read behind it: the task itself is its row in the list.
  const [log, setLog] = useState<{ key: string; entries: LogEntry[]; progress?: string } | null>(() => (remembered && logs.has(remembered) ? { key: remembered, entries: logs.get(remembered) ?? [] } : null))
  // A task picked that the list does not have yet (one just started): the list is read for it.
  const [lookingFor, setLookingFor] = useState<string>()
  const [listError, setError] = useState('')
  const [actionError, setActionError] = useState<{ key: string; message: string }>()

  const [loaded, setLoaded] = useState(() => keptAnswer(KEPT_TASKS) !== undefined)
  const [search, setSearch] = useState('')
  const [filter, setFilter] = useKeptState<SessionFilter>('agents.filter', 'all')
  const query = search.trim().toLowerCase()
  const [filteredFolds, setFilteredFolds] = useState<Set<string>>(() => new Set())
  // The person's own arrangement of the list, and what they are doing to it: a group folded, a task dragged (where it is
  // over, and the folded boxes and headings it opened by staying over them, open until the drag ends), a group being
  // named, a row's menu.
  const [arrangement, changeGroups] = useArrangement()
  const [folded, toggleFold] = useFolded()
  const [dragging, setDragging] = useState<string>()
  const [dropAt, setDropAt] = useState<{ group: string; subject: string; earlier: boolean }>()
  const [sprung, setSprung] = useState<Set<string>>(() => new Set())
  const [renaming, setRenaming] = useState<string>()
  const [makingGroup, setMakingGroup] = useState(false)
  const [rowMenu, setRowMenu] = useState<{ at: Point; key: string } | null>(null)
  const [groupMenu, setGroupMenu] = useState<{ at: Point; key: string } | null>(null)
  const [now, setNow] = useState(Date.now())
  const [showEarlier, setShowEarlier] = useKeptState('agents.earlier', false)
  const [showArchived, setShowArchived] = useKeptState('agents.archived', false)
  const [removing, setRemoving] = useState<{ key: string; title: string }>()
  const listBox = useRef<HTMLElement>(null)
  const listScroller = useRef<HTMLDivElement>(null)
  const locateInList = useRef(false)
  const tasksBox = useRef<HTMLDivElement>(null)
  // How wide the list is, and whether it is hidden: what the person set by dragging its edge (panes.ts).
  const panes = usePanes()
  // Take over pressed on a row: the task opens with the question that confirms it.
  const [takingOver, setTakingOver] = useState<string>()
  // A task handed back: the line that goes on in the person's own terminal, shown where the task was.
  const [handedBack, setHandedBack] = useState<{ key: string; command: string; folder: string; held?: string }>()
  const {reach,listedRemote,checklist} = catalog
  const remote = listedRemote ?? []
  const replyOutbox = useReplyOutbox(reach?.available === true && reach.standing === 'member')
  const queued = replyOutbox?.queued ?? null
  const remoteConnected = reach?.link === 'member' && reach.connection === 'on'
  const visibility = arrangement.visibility ?? {}
  const background = backgroundKeys(useGeni().view)
  const activeTasks = tasks.filter(task => !visibility[task.key] && !task.background && !background.has(task.key))
  const activeDevices = remote.map(device => ({
    ...device,
    online: remoteConnected && device.online,
    tasks: device.tasks.filter(task => !visibility[remoteKey(device.device, task.key)] &&
      !task.background && !background.has(remoteKey(device.device,task.key)))
  }))
  // Task selection is independent from sorting, filtering and device management.
  // Only commands use the device-qualified key. A shared project tag is never an address.
  const sources = [
    ...activeTasks.map(task=>({key:task.key,device:'local',host:reach?.me?.name || 'This computer',online:true,
      project:task.outsideProject ? '' : projectFolderOf(task.folder),task,account:agentOf(task),owner:undefined,preview:undefined})),
    ...activeDevices.flatMap(owner=>owner.tasks.map(task=>({key:remoteKey(owner.device,task.key),device:owner.device,
      host:owner.name,project:task.folder,online:remoteConnected && owner.online && !owner.updateRequired,task,account:task.agent,
      owner,preview:owner.online && !owner.updateRequired ? ()=>warmSharedConversation(owner,task) : undefined})))
  ]
  const todo = useTodo({active:section==='todo',now,sources,onOpenCall,checklist,onSelectSession:readFromEnd})
  const review = todo.review
  const selected = section==='agents' ? agentKey : review?.row.session ? review.row.link : undefined
  const linked = selected ? todo.rows.find(row=>row.link===selected) : undefined
  const hasDetail = section==='agents' ? !!selected : !!review
  const error = listError || (actionError && actionError.key === selected ? actionError.message : '')
  const groupDevices = [{ id: '', name: 'This computer', available: true },
    ...remote.filter(device => device.groups !== undefined).map(device => ({
      id: device.device, name: device.online ? device.name : `${device.name} (offline)`,
      available: remoteConnected && device.online && !!device.start
    }))]
  const createGroup = async (name: string, device: string): Promise<void> => {
    const id = crypto.randomUUID().slice(0, 24)
    if (device) await api.reachChangeGroup(device, { kind: 'make', id, name })
    else await changeGroups({ kind: 'make', id, name }, true)
    toggleFold(device ? `device:${device}` : localFold, false)
  }
  const selectedNow = useRef(selected)
  selectedNow.current = selected
  const selectTask = useCallback((key: string): void => {
    if (key === selectedNow.current && section==='agents') return
    setActionError(undefined)
    setSelected(key)
  }, [section])
  const tasksNow = useRef(tasks)
  tasksNow.current = tasks
  // Answers are taken in the order they were asked for: one that comes after a newer one is not shown over it.
  const turns = useRef({ list: 0, listShown: 0, status: 0, statusShown: 0, log: 0 })

  /** Togle's own log of a task, read behind it. Taken only for the task still shown, and only the newest answer; one that fails keeps what is shown. */
  const readLog = useCallback(async (key: string | undefined): Promise<void> => {
    if (!key || key.startsWith(REMOTE)) return
    const turn = ++turns.current.log
    const next: unknown = await api.runnerDetail(key).catch(() => null)
    if (!isDetail(next) || next.task.key !== key || selectedNow.current !== key || turn !== turns.current.log) return
    keepLog(key, next.log)
    setLog({ key, entries: next.log, progress: next.progress })
  }, [])

  /** The list and the agents, each taken when it comes (one does not wait for the other), and the log of the task shown. */
  const refresh = useCallback(async (): Promise<void> => {
    const listTurn = ++turns.current.list
    const statusTurn = ++turns.current.status
    const list = api.runnerTasks().then(
      (found) => {
        if (listTurn < turns.current.listShown) return
        turns.current.listShown = listTurn
        const next = Array.isArray(found) ? found : []
        keepAnswer(KEPT_TASKS, next)
        setTasks(next)
        setLookingFor(undefined)
      },
      (caught) => setError(errorText(caught))
    ).finally(() => {
      setNow(Date.now())
      setLoaded(true)
    })
    const agents = api.runnerStatus().then(
      (found) => {
        if (statusTurn < turns.current.statusShown) return
        turns.current.statusShown = statusTurn
        const next = Array.isArray(found) ? found : []
        keepAnswer(KEPT_STATUS, next)
        setStatus(next)
      },
      () => undefined
    )
    await Promise.all([list, agents, readLog(selectedNow.current)])
  }, [readLog])

  useEffect(() => {
    void refresh()
    const off = api.onRunnersChanged(() => void refresh())
    const timer = setInterval(() => void refresh(), REFRESH_MS)
    return () => {
      off()
      clearInterval(timer)
    }
  }, [refresh])

  // A task picked shows at once, from its row in the list and what was read of it before; its log is read behind it, and the
  // list too when it does not have the task yet.
  useEffect(() => {
    remembered = agentKey
    try {
      if (agentKey) sessionStorage.setItem('togle.selected', agentKey)
      else sessionStorage.removeItem('togle.selected')
    } catch {
      /* kept for this run only */
    }
  }, [agentKey])
  useEffect(() => {
    setLog(selected && logs.has(selected) ? { key: selected, entries: logs.get(selected) ?? [] } : null)
    if (selected && !selected.startsWith(REMOTE) && !tasksNow.current.some((task) => task.key === selected)) {
      setLookingFor(selected)
      void refresh()
    } else void readLog(selected)
  }, [selected, refresh, readLog])

  // The task shown: its row in the list, and Togle's own log of it.
  const listed = selected && !selected.startsWith(REMOTE) ? tasks.find((task) => task.key === selected) : undefined
  const entries = listed ? (log?.key === listed.key ? log.entries : logs.get(listed.key)) : undefined
  const detail: TaskDetail | null = listed ? { task: listed, log: entries ?? [],
    progress: log?.key === listed.key ? log.progress : undefined } : null
  const logRead = !!listed && (!!entries || !listed.mine)

  // Notifications can also address an agent which has never been made a task.
  // Refresh once for a newly assigned session before choosing its destination.
  const [lookedUp,setLookedUp] = useState<number>()
  const lookingUp = useRef<number | undefined>(undefined)
  useLayoutEffect(() => {
    if (!focus || focus.seq === focusTaken) return
    setUsage(false)
    if (section==='todo' && focus.key) {
      const row = todo.rows.find(item=>item.link===focus.key)
      if (!row && lookedUp!==focus.seq) {
        if (lookingUp.current!==focus.seq) {
          lookingUp.current = focus.seq
          void todo.refreshList().then(()=>setLookedUp(focus.seq))
        }
        return
      }
      if (row) todo.choose(row)
      else {
        setSelected(focus.key)
        onSection('agents')
      }
    } else if (focus.destination?.view==='list' || !focus.key && focus.destination?.view==='session') {
      if (section==='todo') todo.back()
      else setSelected(undefined)
    } else if (focus.key) selectTask(focus.key)
    focusTaken = focus.seq
    if (focus.destination?.handoff) setHandedBack({ key: focus.key, ...focus.destination.handoff })
  })

  useEffect(() => {
    const request = focus?.destination?.request
    if (!request || focus.seq === cardTaken || selected !== focus.key || !listed?.pending.some(q => q.id === request)) return
    const frame = requestAnimationFrame(() => {
      const card = [...document.querySelectorAll<HTMLElement>('[data-task-request]')].find(el => !el.closest('[inert]') && el.dataset.taskRequest === request)
      if (card) {
        cardTaken = focus.seq
        card.scrollIntoView({ block: 'nearest' })
        card.focus({ preventScroll: true })
      }
    })
    return () => cancelAnimationFrame(frame)
  }, [focus, selected, listed])

  /** Does something for the person, and shows what went wrong in plain words. */
  const act = useCallback(
    async (work: () => Promise<unknown>, key = selectedNow.current): Promise<void> => {
      setError('')
      setActionError(undefined)
      try {
        await work()
      } catch (caught) {
        // A slow response for one device must never appear over another task.
        if (key && selectedNow.current === key) setActionError({ key, message: errorText(caught) })
      } finally {
        void refresh()
      }
    },
    [refresh]
  )

  // Only an explicit request to see the terminal may reopen a closed screen.
  // Saved or external sessions still need their own Continue or Take over step.
  const opening = useRef(new Set<string>())
  const openScreen = useCallback((task: TaskView) => {
    if (!task.mine || !task.screen || task.terminal || task.accountChanged || opening.current.has(task.key)) return
    opening.current.add(task.key)
    void act(() => api.openRunnerTask(task.key), task.key).finally(() => opening.current.delete(task.key))
  }, [act])
  useEffect(() => {
    if (!focus?.key || sessionTaken === focus.seq || focus.destination?.view !== 'session') return
    if (section !== 'agents' || selected !== focus.key) return
    const task = tasks.find(item => item.key === selected)
    if (!task) return
    sessionTaken = focus.seq
    openScreen(task)
  }, [focus, tasks, section, selected, openScreen])

  const installed = status.filter((s) => s.installed)

  const visibleFilter = activeTasks.length || activeDevices.some(device => device.tasks.length) ? filter : 'all'
  const filtering = !!query || visibleFilter !== 'all'
  const searchedLocal = query ? activeTasks.filter(task => matchesSession(query, task.title, agentOf(task))) : activeTasks
  const searchedDevices = query ? activeDevices.map(device => ({
    ...device,
    tasks: device.tasks.filter(task => matchesSession(query, task.title, task.agent))
  })) : activeDevices
  const filterCounts = sessionFilterCounts([{ online: true, tasks: searchedLocal }, ...searchedDevices], now)
  const localMatches = filtering ? searchedLocal.filter(task => matchesSessionFilter(task, visibleFilter, now)) : []
  const canLoadEarlier = (device: DeviceTasks) => filter !== 'recent' && remoteConnected && device.online && !!device.sessionCatalog?.more
  const displayedDevices = filtering ? searchedDevices.map(device => ({
    ...device,
    tasks: device.tasks.filter(task => matchesSessionFilter(task, visibleFilter, now, device.online))
  })).filter(device => device.tasks.length || device.updateRequired || canLoadEarlier(device))
    : activeDevices
  const noMatches = filtering && loaded && !localMatches.length && !displayedDevices.some(device => device.tasks.length)
  const localFold = 'device:this-computer'
  const deviceFolds = filtering ? filteredFolds : folded
  const localFolded = deviceFolds.has(localFold)
  const toggleDeviceFold = (key: string): void => {
    if (!filtering) return toggleFold(key)
    setFilteredFolds(previous => {
      const next = new Set(previous)
      if (next.has(key)) next.delete(key)
      else next.add(key)
      return next
    })
  }
  useLayoutEffect(() => {
    const scroller = listScroller.current
    if (!scroller) return
    scroller.scrollTop = filtering ? 0 : listScroll
    if (locateInList.current) {
      locateInList.current = false
      scroller.querySelector('.task-row.selected')?.scrollIntoView({block:'nearest'})
    }
  }, [query,filter,filtering,mode])
  const knownRemote = new Set(remote.flatMap(device => device.tasks.map(task => remoteKey(device.device, task.key))))
  const queuedOutOfView = (queued ?? []).filter(reply => {
    const key = remoteKey(reply.device, reply.task)
    return !knownRemote.has(key) || visibility[key] === 'removed'
  })
  const archived = [
    ...tasks.filter(task => visibility[task.key] === 'archived').map(task => ({ key: task.key, title: task.title, device: 'This computer' })),
    ...remote.flatMap(device => device.tasks.flatMap(task => {
      const key = remoteKey(device.device, task.key)
      return visibility[key] === 'archived' ? [{ key, title: task.title, device: device.name }] : []
    }))
  ]
  const changeVisibility = async (key: string, next: 'archived' | 'removed' | 'active'): Promise<void> => {
    try {
      await changeGroups({ kind: 'session-visibility', task: key, visibility: next }, true)
      if (next === 'archived') setShowArchived(true)
      if (next !== 'active') setSelected(current => current === key ? undefined : current)
    } catch (caught) {
      setError(errorText(caught))
    }
  }
  const manage = (key: string, title: string, onExport?: () => void): ReactNode => <SessionMenu key={key} hidden={!!visibility[key]} onExport={onExport}
    onVisibility={() => void changeVisibility(key, visibility[key] ? 'active' : 'archived')}
    onRemove={visibility[key] === 'removed' ? undefined : () => setRemoving({ key, title })} />
  // In the list: what waits for you or works, what finished within a day, and what finished that you have not opened (that
  // never folds away unseen). Older tasks fold under Earlier. Both are organized the same way (groupTasks), with the person's
  // own arrangement over Togle's: the groups they made, the names they gave, the tasks they moved.
  const recent = (task: TaskView): boolean => needsYou(task) || task.state === 'working' || isFresh(task) || matchesSessionFilter(task, 'recent', now)
  const shown = groupTasks(activeTasks.filter(recent), arrangement, true)
  const earlier = activeTasks.filter((task) => !recent(task))
  const earlierGroups = groupTasks(earlier, arrangement, false)
  // Which group each task is in, as the list shows it: a task's header shows the same, and a row names its folder when its
  // group is not its folder's.
  const placeOf = new Map<string, TaskGroup>()
  for (const group of [...shown, ...earlierGroups]) for (const task of [...group.loose, ...group.subjects.flatMap((subject) => subject.tasks)]) placeOf.set(task.key, group)
  // A task dropped on a group (or on a subject in one) is moved there; dropped back where Togle puts it, the move is undone.
  const dropTask = (key: string, group: string, subject?: string): void => {
    const task = tasks.find((item) => item.key === key)
    if (!task || group === 'scheduled') return
    if (group === ownGroup(task) && (subject ?? '') === (task.subject?.trim() ?? '')) changeGroups({ kind: 'put-back', task: key })
    else changeGroups({ kind: 'place', task: key, group, ...(subject ? { subject } : {}) })
  }
  // A group and a subject take a dropped task (not Scheduled: only scheduled jobs are there). Folded, one opens when the
  // task stays over it a moment (and folds again if the task goes elsewhere), and one the task is dropped in opens for good.
  const dropOn = (group: string, earlier: boolean, subject = '') => {
    const here = (was: typeof dropAt): boolean => was?.group === group && was.subject === subject && was.earlier === earlier
    return group === 'scheduled'
      ? {}
      : {
          onDragOver: (event: ReactDragEvent) => {
            if (!dragging) return
            event.preventDefault()
            event.stopPropagation()
            event.dataTransfer.dropEffect = 'move'
            setDropAt((was) => (here(was) ? was : { group, subject, earlier }))
          },
          onDragLeave: (event: ReactDragEvent) => {
            if (!(event.currentTarget as Node).contains(event.relatedTarget as Node)) setDropAt((was) => (here(was) ? undefined : was))
          },
          onDrop: (event: ReactDragEvent) => {
            event.preventDefault()
            event.stopPropagation()
            const key = event.dataTransfer.getData(DRAG) || dragging
            setDropAt(undefined)
            setDragging(undefined)
            setSprung(new Set())
            if (!key) return
            dropTask(key, group, subject || undefined)
            toggleFold(groupFoldKey(group, earlier), false)
            if (subject && subjectFolded(arrangement, group, subject, earlier)) changeGroups({ kind: 'fold-subject', group, subject, earlier, folded: false })
          }
        }
  }
  // Where a dragged task is, when that is a folded box or heading: it opens there after a moment.
  const overGroup = dropAt ? groupFoldKey(dropAt.group, dropAt.earlier) : ''
  const overSpot = dragging && dropAt ? spot(overGroup, dropAt.subject) : undefined
  const overFolded = !!dropAt && (dropAt.subject ? subjectFolded(arrangement, dropAt.group, dropAt.subject, dropAt.earlier) : folded.has(overGroup))
  useEffect(() => {
    if (!overSpot || !overFolded || sprung.has(overSpot)) return
    const timer = setTimeout(() => setSprung((was) => new Set(was).add(overSpot)), SPRING_MS)
    return () => clearTimeout(timer)
  }, [overSpot, overFolded, sprung])
  // The name typed for a group, kept once, however the box closes (Enter, Escape or a click elsewhere).
  const finishRename = (group: TaskGroup, typed: string): void => {
    if (renaming !== group.key) return
    setRenaming(undefined)
    const name = typed.trim()
    if (name && name !== group.name) changeGroups({ kind: 'rename', group: group.key, name })
  }
  // A new group, named by the person straight away.
  const newGroup = (task?: string): void => {
    const id = `g${Date.now().toString(36)}${Math.random().toString(36).slice(2, 6)}`
    changeGroups({ kind: 'make', id, name: 'New group' })
    if (task) changeGroups({ kind: 'place', task, group: madeKey(id) })
    setRenaming(madeKey(id))
  }
  const row = (task: TaskView, old = false): ReactNode => (
    <TaskRow
      key={task.key}
      task={task}
      now={now}
      old={old}
      selected={task.key === selected}
      withFolder={filtering || (kindOf(task) === 'project' && placeOf.get(task.key)?.key !== ownGroup(task))}
      dragging={dragging === task.key}
      onSelect={() => { selectTask(task.key); openScreen(task) }}
      onTakeOver={takesOver(task) ? () => { setTakingOver(task.key); selectTask(task.key) } : undefined}
      onDragStart={filtering ? undefined : (event) => {
        event.dataTransfer.setData(DRAG, task.key)
        event.dataTransfer.effectAllowed = 'move'
        setDragging(task.key)
      }}
      onDragEnd={() => {
        setDragging(undefined)
        setDropAt(undefined)
        setSprung(new Set())
      }}
      onMenu={(at) => setRowMenu({ at, key: task.key })}
    />
  )
  // A group is a box. Its head folds it (a folded box keeps its counts and still takes a dropped task) and has its own menu
  // on a right-click (or the menu key): Rename, Togle's own name back, Delete a group the person made. Its mark (a letter on
  // its color; a clock for scheduled jobs, a house for Everyday), its name, where a project's folder is, and what waits, works
  // and is new in it.
  // A subject heading in it folds the same way: it says how many tasks it holds and, folded, what waits, works and is new
  // in them; it still takes a dropped task, and it shows when the task open is in it. Its tasks hang from it on a line.
  const groupBox = (group: TaskGroup, old: boolean): ReactNode => {
    const foldKey = groupFoldKey(group.key, old)
    const isFolded = folded.has(foldKey) && !sprung.has(spot(foldKey))
    const over = overGroup === foldKey
    const hasOpen = isFolded && [...group.loose, ...group.subjects.flatMap((subject) => subject.tasks)].some((task) => task.key === selected)
    return (
      <TaskGroupCard key={group.key} group={{ ...group, counts: old ? undefined : group.counts }}
        folded={isFolded} hasOpen={hasOpen} drop={over && !dropAt?.subject} section={dropOn(group.key, old)}
        onFold={() => toggleFold(foldKey)} onMenu={old || renaming === group.key ? undefined : (event) => {
            event.preventDefault()
            const box = event.currentTarget.getBoundingClientRect()
            // From the menu key there is no pointer: the menu opens by the head.
            setGroupMenu({ key: group.key, at: event.clientX || event.clientY ? { x: event.clientX, y: event.clientY } : { x: box.left + 24, y: box.bottom - 4 } })
          }}
        rename={!old && renaming === group.key ? (
            <span className="group-renaming">
              <GroupMark group={group} />
              <input
                className="group-rename"
                aria-label={`A name for ${group.name}`}
                defaultValue={group.name}
                maxLength={60}
                autoFocus
                onFocus={(event) => event.currentTarget.select()}
                // Enter keeps the name, Escape keeps the one it had, and a click elsewhere keeps what was typed.
                onKeyDown={(event) => {
                  if (event.key === 'Enter') finishRename(group, event.currentTarget.value)
                  else if (event.key === 'Escape') finishRename(group, group.name)
                }}
                onBlur={(event) => finishRename(group, event.currentTarget.value)}
              />
            </span>
          ) : undefined}
        start={!old && group.kind !== 'scheduled' && installed.length > 0 && renaming !== group.key ? {
          label: `New task in ${group.name}`,
          run: () => void api.openTaskBox({ group: group.key, ...(group.folder ? { folder: group.folder } : {}) }).catch(caught => setError(errorText(caught)))
        } : undefined}>
          <>
            {!!group.loose.length && <div className="task-list" role="list">{group.loose.map((task) => row(task, old))}</div>}
            {group.subjects.map((subject) => {
              const subjectIsFolded = subjectFolded(arrangement, group.key, subject.name, old) && !sprung.has(spot(foldKey, subject.name))
              const holdsOpen = subjectIsFolded && subject.tasks.some((task) => task.key === selected)
              const held = `${subject.tasks.length} tasks`
              return (
                <div key={subject.name} className={`task-subject${subjectIsFolded ? ' folded' : ''}${over && dropAt?.subject === subject.name ? ' drop' : ''}${holdsOpen ? ' has-open' : ''}`} role="group" aria-label={subject.name} {...dropOn(group.key, old, subject.name)}>
                  <button type="button" className="subject-fold" aria-expanded={!subjectIsFolded} onClick={() => changeGroups({ kind: 'fold-subject', group: group.key, subject: subject.name, earlier: old, folded: !subjectIsFolded })}>
                    <span className="fold-chevron" aria-hidden="true"><Icon name="chevron" size={11} /></span>
                    <span className="task-subject-name" title={subject.name}>{subject.name}</span>
                    <span className="subject-count" role="img" aria-label={held} title={held}>{subject.tasks.length}</span>
                    {subjectIsFolded && !old && <Counts counts={subject.counts} />}
                  </button>
                  {!subjectIsFolded && <div className="task-list" role="list">{subject.tasks.map((task) => row(task, old))}</div>}
                </div>
              )
            })}
            {group.kind === 'made' && !group.loose.length && !group.subjects.length && <p className="group-empty">Drag a task here, or right-click one and pick Move to.</p>}
          </>
      </TaskGroupCard>
    )
  }
  const projectList = (groups: TaskGroup[], old: boolean): ReactNode => groups.map((group) => groupBox(group, old))
  // A group head's own menu (right-click, or the menu key): rename it, take Togle's own name back, delete one the person made.
  const menuGroup = groupMenu ? shown.find((group) => group.key === groupMenu.key) : undefined
  const groupItems = menuGroup
    ? [
        { label: 'Rename', onSelect: () => setRenaming(menuGroup.key) },
        ...(menuGroup.renamed ? [{ label: 'Use Togle’s name', onSelect: () => changeGroups({ kind: 'rename', group: menuGroup.key, name: '' }) }] : []),
        ...(menuGroup.kind === 'made' ? [{ label: 'Delete group', danger: true, onSelect: () => changeGroups({ kind: 'remove', group: menuGroup.key }) }] : [])
      ]
    : []
  // A row's own menu (right-click, or the menu key): move it to another group, or a new one, or put it back where Togle puts it.
  const menuTask = rowMenu ? tasks.find((task) => task.key === rowMenu.key) : undefined
  const menuItems = menuTask
    ? [
        ...shown
          .filter((group) => group.kind !== 'scheduled' && group.key !== placeOf.get(menuTask.key)?.key)
          .map((group) => ({ label: `Move to ${group.name}`, onSelect: () => dropTask(menuTask.key, group.key) })),
        { label: 'Move to a new group', onSelect: () => newGroup(menuTask.key) },
        ...(menuTask.key in arrangement.placed ? [{ label: 'Put back where Togle puts it', onSelect: () => changeGroups({ kind: 'put-back', task: menuTask.key }) }] : [])
      ]
    : []
  // The task on screen, told to main: one that finished is not new once it has been seen here.
  const onScreen = selected?.startsWith(REMOTE) ? selected : detail?.task.key ?? null
  useEffect(() => {
    api.taskOnScreen(onScreen)
  }, [onScreen])
  useEffect(() => () => api.taskOnScreen(null), [])
  const remoteSelected = selected?.startsWith(REMOTE)
    ? remote.flatMap((device) => device.tasks.map((task) => ({ device, task }))).find(({ device, task }) => remoteKey(device.device, task.key) === selected)
    : undefined


  const openDevices = () => { setUsage(false); onSection('agents') }
  const openAgent = (key: string) => {
    const source = sources.find(row => row.key === key)
    if (!source) { openDevices(); return }
    const {owner,task} = source
    const local = 'runner' in task ? task : undefined
    const device = owner ? 'device:'+owner.device : localFold
    toggleFold(device,false)
    if (owner) {
      const group = groupsOnDevice(owner).find(item=>item.rows.some(row=>row.key===task.key))
      if (group) toggleFold(device+':group:'+group.id,false)
    }
    locateInList.current = true
    if (local) {
      const earlier = !recent(local)
      if (earlier) setShowEarlier(true)
      const group = placeOf.get(key)
      if (group) {
        toggleFold(groupFoldKey(group.key,earlier),false)
        const subject = group.subjects.find(item => item.tasks.some(row => row.key === key))
        if (subject && subjectFolded(arrangement, group.key, subject.name, earlier))
          void changeGroups({ kind:'fold-subject', group:group.key, subject:subject.name, earlier, folded:false })
      }
    }
    setFilter('all')
    setSearch('')
    openDevices()
    setSelected(key)
    if (local) openScreen(local)
  }
  const openChat = () => {
    if (section==='todo' || !linked) return
    todo.choose(linked)
    onSection('todo')
  }
  const createTask = () => void api.openTaskBox({newTask:true}).catch(caught=>setError(errorText(caught)))
  const openResult = (key:string) => {
    const row = todo.rows.find(item=>item.link===key)
    if (!row) return openAgent(key)
    todo.choose(row)
    if (section!=='todo') onSection('todo')
  }

  return (
    <div className={`tasks ${hasDetail ? 'has-detail' : ''}${section==='todo' ? ' review-workspace' : ''}${panes.listHidden ? ' list-hidden' : ''}`} style={panes.list === undefined ? undefined : ({ '--list-width': `${panes.list}px` } as CSSProperties)} aria-label={section==='agents'?'Agents':'Tasks'} data-section={section} ref={tasksBox}>
      <aside ref={listBox} className="tasks-list" aria-label={mode==='devices' ? 'Agent tasks on your devices' : mode==='usage' ? 'Agent usage' : 'Your tasks'} data-mode={mode}>
        {mode === 'list' ? todo.sidebar : <>
          <WaitLine waiting={!loaded} label="Reading the tasks" />
          <header className="task-scope-header">
            {mode==='usage' && <button className="ghost icon-only" aria-label="Back to agents" title="Back to agents"
              onClick={()=>setUsage(false)}><Icon name="back" size={17}/></button>}
            <h2>{mode==='usage'?'Agent usage':'Agents'}</h2>
            {mode==='devices' && <>
              <button className="ghost icon-only" title="Agent usage across devices" aria-label="Agent usage"
                onClick={()=>setUsage(true)}><Icon name="usage" size={17}/></button>
              <button className="ghost icon-only" aria-label="Manage devices" title="Manage devices"
                onClick={()=>openSettings('devices')}><Icon name="settings" size={16}/></button>
            </>}
          </header>
          {mode === 'usage' ? <CombinedAgentUsage agents={installed} devices={activeDevices.map(device=>({
            ...device,online:remoteConnected && device.online && !device.updateRequired,
          }))} now={now}/> : <>
        <header className="tasks-toolbar">
          <div className="tasks-head-actions" role="group" aria-label="Task actions">
            <button type="button" className="small" onClick={() => setMakingGroup(true)}><Icon name="folderPlus" size={15} />New group</button>
            <button type="button" className="primary small"
              onClick={() => void api.openTaskBox({}).catch(caught => setError(errorText(caught)))}><Icon name="plus" size={15} />New task</button>
          </div>
          <label className="tasks-search">
            <Icon name="search" size={15} />
            <input type="search" aria-label="Search agents and sessions" placeholder="Search agents and sessions"
              spellCheck={false} value={search} onChange={event => {
                setSearch(event.target.value)
                setFilteredFolds(new Set())
              }} />
          </label>
          <div className="tasks-filters" role="group" aria-label="Filter sessions">
            {SESSION_FILTERS.map(([value, label]) => <button key={value} type="button" aria-pressed={filter === value}
              title={value === 'recent' ? RECENT_SESSION_HINT : undefined} onClick={() => {
                setFilter(value)
                setFilteredFolds(new Set())
              }}>{value === 'all' ? label : `${label} ${filterCounts[value]}`}</button>)}
          </div>
        </header>
        <div className="tasks-list-scroll" ref={listScroller} onScroll={event => {
          if (!filtering) listScroll = event.currentTarget.scrollTop
        }}>
        {noMatches && <p className="empty" role="status">{displayedDevices.some(canLoadEarlier)
          ? 'No matches in loaded sessions.' : visibleFilter === 'recent' && !query
          ? 'No sessions updated in the last day.' : 'No matching sessions.'}</p>}
        {(!filtering || localMatches.length > 0) && (
        <section className="task-device task-local-device" aria-label="Agent tasks on this computer">
        <DeviceTaskHeading name="This computer" content="device-tasks-local" folded={localFolded} onFold={() => toggleDeviceFold(localFold)} />
        <div id="device-tasks-local" className="device-task-content" hidden={localFolded}>
        {!localFolded && <>
        {rowMenu && menuTask && <PointMenu at={rowMenu.at} label={`Move ${menuTask.title}`} items={menuItems} onClose={() => setRowMenu(null)} />}
        {filtering ? <div className="task-list" role="list">{localMatches.map(task => row(task, !recent(task)))}</div> : <>
        <AgentUsageList agents={installed} />
        {groupMenu && menuGroup && <PointMenu at={groupMenu.at} label={`Change ${menuGroup.name}`} items={groupItems} onClose={() => setGroupMenu(null)} />}
        {loaded && !installed.length && (status.some((agent) => agent.removed) ? <p className="empty">No agent is on Togle’s lists. Add one back in Settings.</p> : <NoAgents />)}
        {!!shown.length && <div className="task-groups">{projectList(shown, false)}</div>}
        {!!earlier.length && (
          <div className="task-earlier">
            <button className="link task-earlier-toggle" aria-expanded={showEarlier} onClick={() => setShowEarlier(!showEarlier)}>
              Earlier · {earlier.length} task{earlier.length === 1 ? '' : 's'}
            </button>
            {showEarlier && <div className="task-groups">{projectList(earlierGroups, true)}</div>}
          </div>
        )}
        {loaded && !!installed.length && !tasks.length && <p className="empty">No tasks yet. Start one, or let an agent run in a terminal and it shows here.</p>}
        </>}
        </>}
        </div>
        </section>
        )}
        {displayedDevices.map(device => <RemoteDeviceGroups key={device.device} device={device} now={now} selected={selected}
          connected={remoteConnected} filtering={filtering} canLoadEarlier={canLoadEarlier(device)}
          folded={deviceFolds} toggleFold={toggleDeviceFold} select={selectTask} problem={setError} />)}
        {!filtering && archived.length > 0 && <section className="task-earlier task-archive" aria-label="Archived sessions">
          <button type="button" className="link task-earlier-toggle" aria-expanded={showArchived} onClick={() => setShowArchived(!showArchived)}>
            Archived · {archived.length}
          </button>
          {showArchived && <div className="task-list">{archived.map(item =>
            <button key={item.key} type="button" className="archived-session" aria-pressed={selected === item.key} onClick={() => selectTask(item.key)}>
              <span>{item.title}</span><small>{item.device}</small>
            </button>
          )}</div>}
        </section>}
        {!filtering && queuedOutOfView.length > 0 && <details className="task-earlier">
          <summary>Outbox · {queuedOutOfView.length}</summary>
          <ReplyQueue replies={queuedOutOfView} waiting={reply => {
            const name = remote.find(host => host.device === reply.device)?.name
            return name ? `Queued for ${name}` : 'Waiting for the device'
          }} problem={setError} />
        </details>}
        {/* With Reach in this Togle and no other device yet: where the design says Togle mentions more than one device. */}
        {!filtering && reach?.available && reach.standing !== 'member' && (
          <div className="task-device task-devices-mention">
            <span className="tasks-label">Other devices</span>
            <p>Your server, your laptop, your phone.</p>
            <button className="primary small" onClick={() => openSettings('devices')}>Add a device</button>
          </div>
        )}
        </div>
        </>}
        </>}
      </aside>
      {makingGroup && <GroupNameDialog devices={groupDevices} onClose={() => setMakingGroup(false)} onSave={createGroup} />}
      {removing && <FormOver label="Remove session" className="remove-session-dialog" onClose={() => setRemoving(undefined)} onSubmit={() => {
        setRemoving(undefined)
        void changeVisibility(removing.key, 'removed')
      }}>
        <h3>Remove session</h3>
        <p>Remove “{removing.title}” from Tasks on this device? The agent’s conversation stays on its device.</p>
        <div className="row">
          <button type="button" className="small" onClick={() => setRemoving(undefined)}>Cancel</button>
          <button type="submit" className="danger small">Remove from Togle</button>
        </div>
      </FormOver>}
      <ResizeHandle
        label="Resize the task list"
        className="list-handle"
        size={() => {
          const whole = tasksBox.current?.getBoundingClientRect().width ?? 900
          return { width: panes.listHidden ? 0 : listBox.current?.getBoundingClientRect().width ?? LIST_MIN, min: LIST_MIN, max: Math.max(LIST_MIN, Math.min(LIST_MAX, whole - DETAIL_MIN)) }
        }}
        // Squeezed narrower than its names need it hides, and dragged out again it is back: it has no button for it.
        collapseBelow={LIST_COLLAPSE_BELOW}
        onSize={(width) => setPanes({ list: Math.round(width), listHidden: false })}
        collapsed={panes.listHidden === true}
        onCollapsed={(hidden) => setPanes({ listHidden: hidden })}
      />
      <section className={section==='todo' ? 'tasks-detail tw-detail' : 'tasks-detail'} aria-label={review ? 'Task conversation' : undefined}>
        {!!resultKeys?.length && <section className="notification-results" aria-label="Task results">
          <header><h3>Task results</h3><button className="ghost small" onClick={closeResults}>Dismiss</button></header>
          {resultKeys.map(key => {
            const task = tasks.find(item => item.key === key)
            return task ? <button key={key} className="link" onClick={() => openResult(key)}>{task.title}</button>
              : <span key={key} className="muted">{loaded ? 'Task no longer available' : 'Loading task…'}</span>
          })}
        </section>}
        {error && (
          <p className="error" role="alert">
            {error}
          </p>
        )}
        {review && !selected ? <PersonalTask key={review.row.id} review={review}
          loading={!!review.row.link && (review.row.link.startsWith(REMOTE) ? !listedRemote && reach?.available!==false : !loaded)}/> : remoteSelected ? (
          <RemotePanel
            key={selected}
            review={review} linked={!!linked}
            terminal={section === 'agents'}
            onSection={terminal => terminal ? openAgent(selected!) : openChat()}
            device={remoteSelected.device}
            task={remoteSelected.task}
            now={now}
            sessionMenu={manage(remoteKey(remoteSelected.device.device, remoteSelected.task.key), remoteSelected.task.title)}
            queued={queued?.filter(reply => reply.device === remoteSelected.device.device && reply.task === remoteSelected.task.key) ?? null}
            confirmation={replyOutbox?.confirmations.find(reply => reply.device === remoteSelected.device.device && reply.task === remoteSelected.task.key)}
            connected={remoteConnected}
            onBack={() => setSelected(undefined)}
            act={remoteAct => api.reachAct(remoteSelected.device.device, remoteAct)}
          />
        ) : selected?.startsWith(REMOTE) ? (
          <div className="tasks-empty">
            <p>{listedRemote ? 'That task is no longer shared by its device.' : 'Looking for the shared task…'}</p>
          </div>
        ) : detail ? (
          <TaskPanel
            key={detail.task.key}
            review={review} linked={!!linked}
            requestedId={focus?.key===detail.task.key ? focus.destination?.request : undefined}
            detail={detail}
            installed={installed}
            now={now}
            sessionMenu={onExport => manage(detail.task.key, detail.task.title, onExport)}
            onBack={() => setSelected(undefined)}
            onAnswer={(requestId, decision) => act(() => api.answerRunnerTask(detail.task.key, requestId, decision))}
            onYolo={(enabled, version) => act(() => api.setRunnerYolo(detail.task.key, enabled, version))}
            onReply={async (requestId, text, inlineError) => {
              let failed: string | null = null
              await act(async () => {
                try { await api.replyRunnerTask(detail.task.key, requestId, text) }
                catch (caught) {
                  if (!inlineError) throw caught
                  failed = errorText(caught)
                }
              }, detail.task.key)
              return failed
            }}
            onSend={async (text, inlineError) => {
              let failed: string | null = null
              await act(async () => {
                try {
                  if (!detail.task.mine && profileAgent(detail.task.runner) === 'codex') await api.openRunnerTask(detail.task.key)
                  await api.sendToRunnerTask(detail.task.key, text)
                } catch (caught) {
                  failed = errorText(caught)
                  // A regular Chat message already shows its own delivery status and actions.
                  if (!inlineError) throw caught
                }
              })
              return failed
            }}
            onHeld={(action, index) => act(() => api.heldRunnerReply(detail.task.key, action, index))}
            onInterrupt={async (text) => {
              let sent = true
              await act(async () => {
                try { await api.interruptRunnerTask(detail.task.key, text) } catch (caught) { sent = false; throw caught }
              })
              return sent
            }}
            onTakeBack={async () => {
              let words: string[] = []
              await act(async () => { words = await api.takeBackRunnerQueue(detail.task.key) })
              return words
            }}
            onStop={() => act(() => api.stopRunnerTask(detail.task.key))}
            onEndCommands={() => act(() => api.endRunnerCommands(detail.task.key))}
            onOpen={() => act(() => api.openRunnerTask(detail.task.key))}
            view={section === 'agents' ? 'session' : 'cards'}
            onView={view => view === 'session' ? openAgent(detail.task.key) : openChat()}
            onTakeOver={() => act(() => api.takeOverRunnerTask(detail.task.key))}
            takeOverAsked={takingOver === detail.task.key}
            onHandBack={() => act(async () => setHandedBack({ key: detail.task.key, ...(await api.handBackRunnerTask(detail.task.key)) }))}
            handedBack={handedBack?.key === detail.task.key ? handedBack : undefined}
            logRead={logRead}
            place={placeOf.get(detail.task.key)}
          />
        ) : selected && (!loaded || lookingFor === selected) ? (
          <div className="tasks-empty tasks-opening">
            <WaitLine waiting label="Opening the task" words="Opening the task…" />
          </div>
        ) : (
          <div className="tasks-empty tasks-start">
            <Icon name={section === 'agents' ? 'terminal' : 'todo'} size={28}/>
            <h2>{section==='agents' ? 'Choose an agent session' : todo.tab==='Suggested' ? 'Suggested tasks' :
              todo.tab==='Scheduled' ? 'Scheduled tasks' : todo.rows.length ? 'Choose a task' : 'What would you like to do?'}</h2>
            <p>{section==='agents' ? 'Select a session to open its terminal.' :
              todo.tab==='Suggested' ? 'Choose a suggestion to review it or add it to Tasks.' :
              todo.tab==='Scheduled' ? 'Select a schedule to see its history.' :
              todo.rows.length ? 'Select a task to open its conversation.' : 'Keep a task here or start one with an agent.'}</p>
            {(section==='agents' || todo.tab==='All') && <button className="primary" onClick={createTask}><Icon name="plus" size={15}/>Start with an agent</button>}
          </div>
        )}
      </section>
      {todo.notice}
    </div>
  )
}

function NoAgents() {
  const windows = api.platform === 'win32'
  const [copied, setCopied] = useState('')
  const copy = (runner: string, line: string): void => {
    void navigator.clipboard.writeText(line).then(() => setCopied(runner), () => undefined)
  }
  return (
    <div className="no-agents">
      <p>No agent installed on this computer. Choose <b>New task</b> to install an agent and sign in, or install one yourself.</p>
      {AGENT_INSTALLS.map((agent) => (
        <div key={agent.runner} className="no-agents-row">
          <span className="no-agents-name">
            <strong><AgentMark runner={agent.runner} name={agent.name} /></strong> by {agent.maker} ·{' '}
            <button className="link" onClick={() => api.openExternal(agent.page)}>
              Its page
            </button>
          </span>
          <span className="no-agents-line">
            <code>{windows ? agent.windows : agent.unix}</code>
            <button className="small" onClick={() => copy(agent.runner, windows ? agent.windows : agent.unix)}>
              {copied === agent.runner ? 'Copied' : 'Copy'}
            </button>
          </span>
        </div>
      ))}
    </div>
  )
}

/** A session that runs in its own terminal, which Take over can move into Togle: Claude Code's only. */
const takesOver = (task: TaskView): boolean => !task.mine && !!task.pid && profileAgent(task.runner) === 'claude'

interface RowProps {
  task: TaskView | RemoteTask
  online?: boolean
  now: number
  old?: boolean
  selected: boolean
  /** Its group is not its folder's (the person moved it): the row names its folder. */
  withFolder: boolean
  dragging?: boolean
  onSelect: () => void
  onTakeOver?: () => void
  onDragStart?: (event: ReactDragEvent) => void
  onDragEnd?: () => void
  onPreview?: () => void
  /** Its own menu, where it was right-clicked (or its menu key pressed). */
  onMenu?: (at: Point) => void
}

function TaskRow({ task, online = true, now, old, selected, withFolder, dragging, onSelect, onTakeOver, onDragStart, onDragEnd, onPreview, onMenu }: RowProps) {
  const preview = useChatPreview(selected ? undefined : onPreview,onSelect)

  const local = 'runner' in task ? task : undefined
  const stoppedHere = task.mine && !task.terminal && (task.state === 'stopped' || task.state === 'failed')
  const elsewhere = !task.mine && !!(local ? local.pid : task.terminal)
  const { state, label } = sessionStatus(task, online)
  const detail = (): string => {
    const status = label.toLowerCase()
    if (!online || state === 'watching' || task.accountChanged) return status
    if (local?.signedOut) return local.fix ? `signed out · sign in with ${local.fix}` : status
    if (local?.setup) return status
    const upgrade = state === 'failed' && upgradeProblem(local?.runner ?? task.key.split(':')[0], task.line)
    if (upgrade) return upgrade
    if (state === 'failed') return stoppedHere && task.line ? `stopped by an error: ${task.line}` : 'stopped by an error'
    if (stoppedHere) return local?.screen ? 'stopped · open it to go on' : 'stopped · reply to go on'
    const standing = state === 'waiting' && task.waitingFor && !task.pending.length && !waitingOnQuestion(task) ? 'waiting on its screen'
      : state === 'idle' && old ? `idle · ${ago(task.updatedAt, now)}` : status
    const monitors = backgroundCount(task.monitors?.length ?? 0, 'monitor')
    const shells = backgroundCount(task.shells?.length ?? 0, 'shell')
    return [standing, monitors && `${monitors} active`, shells && `${shells} running`].filter(Boolean).join(' · ')
  }
  // A scheduled job's row is the job: its schedule, when it runs next (or that it runs now), and its last run when that failed.
  const job = local?.schedule ? [task.state === 'failed' ? 'last run failed' : '', local.schedule, task.state === 'working' ? 'running now' : local.nextRun ? `next ${nextTime(local.nextRun, now)}` : ''].filter(Boolean).join(' · ') : ''
  // Its project is the heading over it, so the line leaves out the folder, unless the person moved it to another group. The agent
  // is its mark (its name is the tooltip), first in the line.
  const line = job || (online && elsewhere ? 'terminal' : [withFolder ? baseName(projectFolderOf(task.folder)) : '', detail()].filter(Boolean).join(' · '))
  const fresh = local && isFresh(local)
  const agentName = local ? agentOf(local) : task.agent ?? 'Agent'
  const account = accountLabel(agentName)
  const time = task.updatedAt > 0 && task.updatedAt < 8.64e15 ? new Date(task.updatedAt) : undefined
  return (
    <div
      className={`task-item${dragging ? ' dragging' : ''}`}
      role="listitem"
      draggable={!!onDragStart}
      onDragStart={onDragStart}
      onDragEnd={onDragEnd}
      onContextMenu={onMenu && ((event) => {
        event.preventDefault()
        const box = event.currentTarget.getBoundingClientRect()
        // From the menu key there is no pointer: the menu opens by the row.
        onMenu(event.clientX || event.clientY ? { x: event.clientX, y: event.clientY } : { x: box.left + 24, y: box.bottom - 4 })
      })}
    >
      <button className={`task-row ${selected ? 'selected' : ''} ${onTakeOver ? 'with-action' : ''}`} data-state={state} data-needs={state === 'waiting' ? 'you' : undefined}
        aria-current={selected ? 'true' : undefined}
        {...preview}>
        <StateMark kind={chipMark(state, local?.schedule)} />
        <span className="task-copy">
          <bdi className="task-row-title" title={task.title}>
            <strong>{task.title}</strong>
            {account && <bdi className="task-account" aria-hidden="true" title={agentName}>{account}</bdi>}
          </bdi>
          <span>
            <AgentLead runner={local?.runner} name={agentName} rest={line} showAccount={false} />
            {/* Finished, and not opened since: new until it has been on screen. */}
            {fresh && <span className="task-new"> · new</span>}
          </span>
          {!job && !elsewhere && !old && state === 'idle' && time && <time className="task-row-age" dateTime={time.toISOString()}
            title={`Last updated ${time.toLocaleString()}`}>{ago(task.updatedAt, now)}</time>}
        </span>
      </button>
      {onTakeOver && <button className="small task-row-action" onClick={onTakeOver}>Take over</button>}
    </div>
  )
}

/**
 * After Hand back: the line that goes on in the person's own terminal, to run in the folder the task worked in, and what they
 * had sent from Chat that waited to go in and now does not (its words, to type there).
 */
function HandedBack({ command, folder, held }: { command: string; folder: string; held?: string }) {
  const [copied, setCopied] = useState(false)
  const windowsProfile = command.startsWith('& { $previous = $env:')
  const profile = windowsProfile || command.startsWith('env -u ')
  return (
    <div className="task-banner handed-back" role="note">
      <span>
        {profile ? <>
          Copy the command and run it in {windowsProfile ? 'PowerShell' : 'your terminal'} in <code>{folder}</code>.
          It uses this agent profile and temporarily clears provider overrides.
          <details><summary>View command</summary><code>{command}</code></details>
        </> : <>To open it in your terminal, run <code>{command}</code> in <code>{folder}</code>.</>}
        {held && <> What you sent and was waiting did not go in: <q className="held-back">{held}</q></>}
      </span>
      <button className="small" onClick={() => void navigator.clipboard.writeText(command).then(() => setCopied(true), () => undefined)}>
        {copied ? 'Copied' : 'Copy'}
      </button>
    </div>
  )
}

/** Offer the same account action in a local conversation as in New task. */
function SignedOut({ task }: { task: TaskView }) {
  const [copied, setCopied] = useState(false)
  const [agent, setAgent] = useState<RunnerStatus>()
  const [opening, setOpening] = useState(false)
  const [problem, setProblem] = useState('')
  const provider = profileAgent(task.runner)
  useEffect(() => {
    if (!setupAgent(provider)) return
    let live = true
    let version = 0
    const refresh = () => {
      const read = ++version
      void api.runnerStatus(task.folder, true).then(rows => {
        if (live && read === version) setAgent(rows.find(row => row.runner === task.runner && row.installed))
      }, () => {})
    }
    refresh()
    const changed = api.onRunnersChanged(refresh)
    return () => { live = false; changed() }
  }, [provider, task.runner, task.folder])
  if (agent?.login?.state === 'signed-out') {
    const signIn = async () => {
      setOpening(true)
      setProblem('')
      try {
        await api.signInAgent(task.runner, { profile: agent.profile ? 'resume' : 'default' })
        const rows = await api.runnerStatus(task.folder, true)
        setAgent(rows.find(row => row.runner === task.runner))
      } catch (error) { setProblem(errorText(error)) }
      finally { setOpening(false) }
    }
    return <div className="task-banner signed-out" role="status">
      <span>{problem || (opening || agent.signingIn ? `Finish signing in to ${agent.name} in your browser.`
        : `${agent.name} is signed out on this computer.`)}</span>
      {!opening && !agent.signingIn && <button type="button" className="primary small" onClick={() => void signIn()}>
        Sign in with Claude
      </button>}
    </div>
  }
  if (task.accountChanged && (!task.signedOut || agent?.login?.tag)) return <div className="task-banner" role="note">
    <span>Check the original sign-in for {task.agent || task.runner}. Togle paused message delivery to this session.</span>
  </div>
  const copy = (): void => {
    if (task.fix) void navigator.clipboard.writeText(task.fix).then(() => setCopied(true), () => undefined)
  }
  // A task that is the agent's own screen is replied to on its card view or typed to on its screen.
  const goOn = task.screen ? 'reply here or on its screen to go on' : 'reply here to go on'
  return (
    <div className="task-banner signed-out" role="note">
      <span>
        {agentOf(task)} is signed out.{' '}
        {task.fix ? (
          <>
            Run <code>{task.fix}</code> in a terminal, then {goOn}.
          </>
        ) : (
          `Sign it in as its own instructions say, then ${goOn}.`
        )}
      </span>
      {task.fix && (
        <button className="small" onClick={copy}>
          {copied ? 'Copied' : 'Copy'}
        </button>
      )}
    </div>
  )
}

function TaskSetupNotice({ issue, agent, device, request, onTerminal }: {
  issue: AgentSetupIssue; agent: string; device?: string; request?: string; onTerminal?: () => void
}) {
  const [copied, setCopied] = useState(false)
  const where = device || 'this computer'
  return (
    <div className="task-banner agent-setup" role="alert" aria-label="Agent setup needed">
      <span>
        {issue === 'model-provider' ? (
          <>{agent} needs a model provider on {where}.{' '}
            {onTerminal ? <>Open Terminal and enter <code>/model</code> to connect one.</>
              : <>Run <code>hermes model</code> on {where} to connect one.</>}
            {' '}Send your request again after setup.</>
        ) : (
          <>{agent} could not build its terminal on {where}. Install a Hermes distribution with a prebuilt terminal, then start a new task.</>
        )}
      </span>
      <span className="row">
        {issue === 'model-provider' && onTerminal && <button type="button" className="primary small" onClick={onTerminal}>Open Terminal</button>}
        {issue === 'terminal-build' && <button type="button" className="small"
          onClick={() => api.openExternal('https://hermes-agent.nousresearch.com/docs/user-guide/tui#external-prebuild')}>Hermes setup guide</button>}
        {request && <button type="button" className="small"
          onClick={() => void navigator.clipboard.writeText(request).then(() => setCopied(true), () => setCopied(false))}>
          {copied ? 'Request copied' : 'Copy request'}
        </button>}
      </span>
    </div>
  )
}

function SessionMenu({ hidden, onVisibility, onRemove, onExport }: { hidden: boolean; onVisibility: () => void; onRemove?: () => void; onExport?: () => void }) {
  const [at, setAt] = useState<Point>()
  const close = useCallback(() => setAt(undefined), [])
  const items = [{ label: hidden ? 'Restore to Agents' : 'Archive session', onSelect: onVisibility }]
  if (onExport) items.push({ label: 'Export draft and receipts', onSelect: onExport })
  if (onRemove) items.push({ label: 'Remove from Togle', onSelect: onRemove })
  return <>
    <button type="button" className="ghost small" aria-label="Manage session" aria-haspopup="menu" aria-expanded={!!at} onClick={event => {
      if (at) { close(); return }
      const rect = event.currentTarget.getBoundingClientRect()
      setAt({ x: rect.right - 140, y: rect.bottom + 4 })
    }}>⋯</button>
    {at && <PointMenu at={at} label="Manage session" items={items} onClose={close} />}
  </>
}

interface PanelProps {
  review?:TaskReview
  linked:boolean
  requestedId?:string
  installed: RunnerStatus[]
  detail: TaskDetail
  now: number
  onBack: () => void
  sessionMenu: (onExport?: () => void) => ReactNode
  onAnswer: (requestId: string, decision: 'allow-once' | 'allow-always' | 'refuse') => void
  onReply: (requestId: string, text: string, inlineError?: boolean) => Promise<string | null>
  /** Sends words to the agent: null when they went in, else why they did not. */
  onSend: (text: string, inlineError?: boolean) => Promise<string | null>
  /** What waits to go in from Chat: sent now, sent now with the agent stopped first, or taken back (all of it, or one message). */
  onHeld: (action: 'send' | 'drop' | 'interrupt', index?: number) => Promise<void>
  /** Stops what the agent does and sends these words as soon as it has: true when they went in. */
  onInterrupt: (text: string) => Promise<boolean>
  /** Takes what waits in the agent's own queue back out of it: the words, in the order they were queued (none when it could not). */
  onTakeBack: () => Promise<string[]>
  onStop: () => Promise<void>
  onYolo: (enabled: boolean, version: string) => Promise<void>
  onEndCommands: () => Promise<void>
  onOpen: () => Promise<void>
  /** The view the task is shown in, and a pick of the other. */
  view: View
  onView: (view: View) => void
  onTakeOver: () => Promise<void>
  /** Take over was pressed on the task's row: the question that confirms it shows at once. */
  takeOverAsked: boolean
  onHandBack: () => Promise<void>
  /** The task was just handed back: the line that goes on in the person's own terminal, and what waited from Chat. */
  handedBack?: { command: string; folder: string; held?: string }
  /** Whether Togle's own log of the task has been read (a task it does not run has none). */
  logRead: boolean
  /** The group the list shows it in: the header shows the same. */
  place?: TaskGroup
}

/**
 * A press that goes through main and changes the task (a screen opened, the task taken over or handed back, its command ended):
 * the button says what it does while it does it, and the panel takes no second such press, until the task changes or, once main
 * has answered and nothing changed (it refused, and says why), a moment after.
 */
function usePressed(task: TaskView): [string | undefined, (name: string, work: () => Promise<void>) => () => void] {
  const [pressed, setPressed] = useState<string>()
  const changed = `${task.state} ${task.terminal ? 'screen' : ''} ${task.mine ? 'mine' : ''} ${task.screenId ?? ''} ${task.commandsRunning ? 'running' : ''}`
  useEffect(() => setPressed(undefined), [changed])
  const press = (name: string, work: () => Promise<void>) => () => {
    if (pressed) return
    setPressed(name)
    void work().finally(() => setTimeout(() => setPressed((now) => (now === name ? undefined : now)), 1_500))
  }
  return [pressed, press]
}

function TaskPanel({ detail, review, linked, requestedId, installed, onBack, sessionMenu, onAnswer, onReply, onSend, onHeld, onInterrupt, onTakeBack, onStop, onYolo, onEndCommands, onOpen, view: preferredView, onView, onTakeOver, takeOverAsked, onHandBack, handedBack, logRead, place }: PanelProps) {
  const { task, log } = detail
  const codex = profileAgent(task.runner) === 'codex'
  const agent = installed.find(row => row.runner === task.runner)
  const paused = codex && codexPaused(task, agent)
  // Keep Terminal available for a local /login. Once a different account
  // appears, let the person read the history before they decide to share it.
  const reviewInChat = paused && (!task.mine || task.accountChanged && agent?.login?.state !== 'signed-out')
  const view = preferredView
  const talkKey = useHotkeys().find((key) => key.id === 'dictate')?.keys || 'F9'
  // A saved conversation keeps its existing Continue or Take over step. Opening
  // Terminal never takes over somebody else's process without that decision.
  const terminalOnly = !!task.terminal && !task.screen && !task.folderTerminal
  const twoViews = !!(task.screen || task.terminal || task.folderTerminal || !task.mine)
  const resumeFirst = !task.mine && twoViews && view === 'session'
  const sessionShown = view === 'session' && !reviewInChat && !!(task.terminal || task.folderTerminal)
  // What is typed for a task stays with it, when another task or another place is shown and then this one again. A secret (what an
  // agent asks for in a password box) is never kept: it has a box of its own, which goes with the place, and the words typed before
  // are still there when the question is over.
  const secretAsked = task.pending.some((request) => request.kind === 'question' && !!request.questions?.[0]?.secret)
  const [typed, setTyped] = useKeptState(`reply:${task.key}`, '')
  const [hidden, setHidden] = useState('')
  useEffect(() => { if (!secretAsked) setHidden('') }, [secretAsked])
  const text = secretAsked ? hidden : typed
  const recall = useRef<ReplyRecall | null>(null)
  const setText = (value: string): void => {
    recall.current = null
    if (secretAsked) setHidden(value)
    else setTyped(value)
  }
  // A part of a message the person is answering (Quote over a selection): it goes with their next reply, and with no other.
  const [quoted, setQuoted] = useKeptState<string | null>(`quote:${task.key}`, null)
  const thread = useRef<HTMLDivElement>(null)
  const replyText = useRef<HTMLTextAreaElement>(null)
  // Pictures pasted into the reply box go with the words, as files (ReplyPictures.tsx).
  const { pictures, attach, again: attachAgain, paste, remove: removePicture, clear: clearPictures } = useAttached(task.key, releaseChannel === 'dev', false)
  const [pasteNote, setPasteNote] = useState<string | null>(null)
  useEffect(() => setPasteNote(null), [task.key])
  const attachFiles = (files: File[]): void => { void attach(files).then(setPasteNote) }
  const pasteIn = (event: ClipboardEvent<HTMLTextAreaElement>): void => {
    const saved = paste(event, setText)
    if (!saved) return
    setPasteNote(null)
    void saved.then(error => setPasteNote(error ? `The picture was not pasted. ${error}` : null))
  }
  // The reply part floats over the foot of the conversation (.task-dock): the conversation keeps room for it at its end.
  const dock = useRef<HTMLDivElement>(null)
  const [dockHeight, setDockHeight] = useState(0)
  // Stop, and the presses that open or move the task's screen: each says what it does until the task changes.
  const [pressed, press] = usePressed(task)
  const [confirmTakeOver, setConfirmTakeOver] = useState(takeOverAsked)
  useEffect(() => { if (takeOverAsked) setConfirmTakeOver(true) }, [takeOverAsked])
  const logBox = useRef<HTMLDivElement>(null)
  const logContent = useRef<HTMLDivElement>(null)
  // A turn runs, or the agent asks: what Stop and Interrupt are for. A task that reads Working only because it waits on a monitor (its turn is
  // over, `turnOver`) has no turn to stop: Chat shows it as it shows one between turns, and what is typed goes in as a new turn.
  const running = hasActiveTurn(task)
  // The conversation as its agent keeps it, also of what was said before Togle opened the task; else what happened while Togle watched.
  // Read only while Chat is what shows: the agent's screen (open, or closed with Terminal picked) needs none of it.
  const webShown = view === 'cards' && !terminalOnly
  const { history, loaded: historyLoaded, all, showEarlier } = useHistory(task, webShown)
  const model = useModel(task)
  const modelWords = modelLine(model)
  // Until the agent's record is read (the first time), nothing is shown rather than Togle's own log for a moment: the record is
  // what stays. With no record to read, Togle's own log is the conversation.
  const shown = history ? history.entries : historyLoaded ? log : []
  // What the person just sent from here: drawn at the end of the conversation the moment it is sent (the agent's record has it a moment later),
  // with the ticks of how far it got, until the agent's record, its own queue or what Togle holds for it has it (shared/sent-messages.ts).
  const [sent, setSent] = useKeptState<LocalSentMessage[]>(`sent:${task.key}`, NO_SENT)
  const held = task.held ?? NO_WORDS
  const queuedByAgent = useMemo(() => agentQueueWords(history) ?? NO_WORDS, [history])
  const placed = placeSent(sent, shown, queuedByAgent, held)
  const [sentClock, setSentClock] = useState(0)
  useEffect(() => {
    if (!sent.length) return
    const timer = setInterval(() => setSentClock((count) => count + 1), 15_000)
    return () => clearInterval(timer)
  }, [sent.length])
  // A message is done with once the conversation has it. One seen in a queue that is then nowhere was taken back, not lost. One the agent
  // never showed (it was taken in somewhere the window cannot see) is let go of once the task has been still for a while.
  useEffect(() => {
    if (!webShown) return
    const now = Date.now()
    setSent((was) => {
      const next: LocalSentMessage[] = []
      placeSent(was, shown, queuedByAgent, held).forEach(({ message, place, entry }) => {
        if (place === 'thread') {
          // The host can withdraw this temporary row if submitting it fails.
          if (message.state === 'sending' && entry?.delivery === 'sent') next.push(message)
          return
        }
        if (place === 'queued' || place === 'held') {
          next.push(message.seen === place ? message : { ...message, seen: place })
          return
        }
        if (message.seen) return
        if (message.state === 'sent' && !running && now - message.at > SENT_GIVE_UP_MS) return
        next.push(message)
      })
      return next.length === was.length && next.every((one, at) => one === was[at]) ? was : next
    })
  }, [webShown, shown, queuedByAgent, held, running, sentClock, setSent])
  const tailMessages = placed.filter((one) => one.place === 'tail').map((one) => one.message)
  const [copyStatus, setCopyStatus] = useState('')
  const [copyBusy, setCopyBusy] = useState(false)
  const copySource = releaseChannel === 'dev' && !secretAsked && nativeChatSource(task)
  const saveWindowCopy = copySource && !copyBusy ? async () => {
    setCopyBusy(true)
    setCopyStatus('')
    try {
      // A pending send may have reached the provider while this window was in Terminal.
      const latest = await api.runnerHistory(task.key).catch(() => null)
      const queue = latest ? agentQueueWords(latest) ?? NO_WORDS : queuedByAgent
      const recent = latest?.entries ?? shown
      const unplaced = placeSent(sent, recent, queue, held)
        .filter(({ place }) => place === 'tail')
        .map(({ message }) => message)
      const { copy, paths } = nativeChatWindowCopy(copySource, typed, held, queue, recent, unplaced)
      if (paths.length > 16) throw new Error('A window copy can contain up to 16 pending messages.')
      const selected = new Map(sent.flatMap(message => message.copyFiles ?? []).map(file => [file.path, file]))
      const images = await readSelectedAttachments(pictures)
      const pendingImages: FileInput[][] = []
      let bytes = images.reduce((total, file) => total + file.bytes.length, 0)
      if (images.length > 4 || paths.some(files => files.length > 4))
        throw new Error('A copied message or draft can contain up to four images.')
      for (const [index, pathsForMessage] of paths.entries()) {
        const files: FileInput[] = []
        for (const path of pathsForMessage) {
          const name = path.split(/[\\/]/).pop() || 'Image'
          const known = selected.get(path) ?? (isChatPicture(path) ? { path, name } : undefined)
          const [file] = known ? await readSelectedAttachments([known]).catch(() => []) : []
          const type = file && rasterType(file.bytes)
          if (file && (type === 'image/png' || type === 'image/jpeg')) {
            bytes += file.bytes.length
            if (bytes > ATTACHMENT_BYTES) throw new Error('Choose up to 16 MB of images for the window copy.')
            files.push(file)
          } else copy.unsent[index].text += `\n[Attachment unavailable in this copy: ${name}]`
        }
        pendingImages.push(files)
      }
      if (await api.exportNativeChatWindow(task.key, copy, images, pendingImages)) setCopyStatus('Draft and receipts exported.')
    } catch (caught) { setCopyStatus(errorText(caught)) }
    finally { setCopyBusy(false) }
  } : undefined
  const sending = new Map<number, Sending>()
  const tailEntries: LogEntry[] = tailMessages.map((message) => {
    sending.set(-message.id, { delivery: tailDelivery(message), error: message.error,
      openTerminal: twoViews && !reviewInChat ? () => onView('session') : undefined,
      retry: paused ? undefined : () => resend(message.id), forget: () => forgetSent(message.id) })
    return { id: -message.id, at: message.at, kind: 'you', text: message.text }
  })
  // The conversation with those messages at its end (they have ids of their own, below 0: never the agent's).
  const upgrade = task.state === 'failed' ? upgradeProblem(task.runner,task.line) : undefined
  const lastRequest = shown.findLast(entry => entry.kind === 'you')
  const conversation = upgrade ? shown.filter(entry => entry.kind !== 'note' || !upgradeProblem(task.runner,entry.text)) : shown
  const withSent = tailEntries.length ? [...conversation, ...tailEntries] : conversation
  const readingConversation = webShown && (!historyLoaded || (!history && !logRead))
  // Of the turns shown only, so a count is not given for a conversation that has older turns left out.
  const changed = history?.more && !all ? 0 : changedFiles(shown)
  // The thread stays at its end while new words come, unless the person scrolled up to read: then a button brings the latest back.
  const stick = useRef(threadScrolls.get(task.key)?.stick ?? true)
  // Returning to Agents with the same task open restores the position once its conversation is long enough.
  const restore = useRef<number | null>(threadScrolls.get(task.key)?.stick === false ? threadScrolls.get(task.key)?.top ?? null : null)
  const [away, setAway] = useState(false)
  const toEnd = useCallback((): void => {
    const box = logBox.current
    if (box) box.scrollTop = box.scrollHeight
  }, [])
  // Also when a step ends where it stands, and when the task starts or stops working: the line that says what it does now comes and goes.
  const lastShown = shown[shown.length - 1]
  const tailKey = tailEntries.map((entry) => `${entry.id}`).join(',')
  // "Show earlier" brings turns in above what is in view, and what is in view stays where it is: the first part of the
  // conversation, and where it was in the window, are kept until the earlier turns are in.
  const kept = useRef<{ part: Element; top: number; height: number; scroll: number } | null>(null)
  const earlierInFlight = useRef(false)
  const [earlierState, setEarlierState] = useState<'reading' | 'failed'>()
  const hasEarlier = !!history?.earlier || (!!history?.more && !all)
  const showEarlierTurns = (): void => {
    if (earlierInFlight.current) return
    const box = logBox.current
    const part = box?.querySelector('.turn')
    if (box && part) kept.current = { part, top: part.getBoundingClientRect().top, height: box.scrollHeight, scroll: box.scrollTop }
    if (!history?.earlier) { void showEarlier(); return }
    earlierInFlight.current = true
    setEarlierState('reading')
    void showEarlier().then(() => setEarlierState(undefined), () => {
      kept.current = null
      setEarlierState('failed')
    }).finally(() => { earlierInFlight.current = false })
  }
  useLayoutEffect(() => {
    const box = logBox.current
    if (box && restore.current !== null) {
      if (box.scrollHeight - box.clientHeight >= restore.current) { box.scrollTop = restore.current; restore.current = null }
      // The conversation is all read in and is not that long any more: the end is where it goes.
      else if (historyLoaded) { restore.current = null; stick.current = true; toEnd() }
      return
    }
    if (box && kept.current) {
      if (earlierState === 'reading') return
      stick.current = false
      if (kept.current.part.isConnected) box.scrollTop += kept.current.part.getBoundingClientRect().top - kept.current.top
      else box.scrollTop = kept.current.scroll + box.scrollHeight - kept.current.height
      kept.current = null
    } else if (stick.current) toEnd()
  }, [shown.length, lastShown?.id, lastShown?.status, tailKey, task.pending.length, running, task.state, toEnd, historyLoaded, webShown, earlierState])
  // The questions asked, from the same entries the thread draws (with the messages just sent): a rail beside the conversation from the third on.
  const prompts = useMemo(() => promptsOf(withSent), [withSent])
  const railShown = prompts.length >= 3
  // The entries drawn before, from the same reading (the agent's record, all of it or its last turns, or Togle's own log): an
  // entry not among them comes in with a little motion, once. A reading of its own draws all it has at once, still.
  const reading = `${history ? 'record' : 'log'}${all ? ' all' : ''}`
  const drawn = useRef<{ reading: string; ids: Set<number> } | null>(null)
  // What a message just sent is when the agent's record has it comes in without the motion: it was drawn already.
  const matchedIds = placed.flatMap((one) => (one.entry ? [one.entry.id] : []))
  const known = drawn.current?.reading === reading ? (matchedIds.length ? new Set([...drawn.current.ids, ...matchedIds]) : drawn.current.ids) : null
  useEffect(() => {
    if (!historyLoaded && !shown.length) return
    const ids = drawn.current?.reading === reading ? drawn.current.ids : new Set<number>()
    for (const entry of shown) ids.add(entry.id)
    drawn.current = { reading, ids }
  })
  // The agent's own checklist for the turn at hand, by the reply box.
  const plan = currentPlan(shown)
  const dockShown = review?.row.item.done ? false : paused ? held.length > 0 : task.mine || task.pending.length > 0 || !!history?.questions?.length || !!plan
  useLayoutEffect(() => {
    const element = dock.current
    if (!element) {
      setDockHeight(0)
      return
    }
    const measure = (): void => setDockHeight(Math.ceil(element.getBoundingClientRect().height))
    measure()
    if (typeof ResizeObserver === 'undefined') return
    const watch = new ResizeObserver(measure)
    watch.observe(element)
    return () => watch.disconnect()
  }, [dockShown, webShown])
  // What makes the dock taller or shorter (a line more in the box, a card, a picture) moves the end of the conversation: if it was at the end, it stays there.
  useLayoutEffect(() => {
    if (stick.current) toEnd()
  }, [dockHeight, toEnd])
  const followResize = useCallback((box: HTMLDivElement): void => {
    if (stick.current && !kept.current) box.scrollTop = box.scrollHeight
  }, [])
  useChatResize(logBox, logContent, webShown, followResize)
  // A question the agent asks is answered from the reply box; anything else typed there goes to the task.
  const appRequest = !paused && task.state === 'waiting' ? task.pending.find(request => request.appSignIn) : undefined
  const terminalDecision = task.mine && needsTerminalDecision(task, !!task.pending.length || !!history?.questions?.length)
  // Only screen-backed agents whose input the runner holds can queue while a
  // terminal prompt is active. A regular send would look like an answer.
  const queueAvailable = terminalDecision && !!task.screen && profileAgent(task.runner) !== 'codex'
  const [queueFor, showQueue] = useState<string>()
  const queueOpen = queueAvailable && queueFor === task.key
  useEffect(() => {
    if (!queueAvailable) showQueue(undefined)
    else if (queueOpen) replyText.current?.focus()
  }, [queueAvailable, queueOpen])
  const decline = task.pending.find(request => request.codexInputId && !request.questions?.[0]?.free && declineOnly(request.questions?.[0]?.options))
  const promptBlocksReply = !!review?.row.item.done || paused || !!appRequest || !!decline || terminalDecision && !queueOpen
  const followups = task.pending.filter(request => request.codexFollowup && request.questions?.length)
  const followup = followups[0]?.questions?.[0]
  const question = task.pending.find(request => request.kind === 'question' && !request.appSignIn && !request.codexFollowup && request !== decline)
  // What is typed while the agent asks a question answers it, as the agent asks for it: a quote is not part of that.
  useEffect(() => { if (question) setQuoted(null) }, [question])
  // What goes with the words: the path of each picture in the box, as a terminal takes a file dropped on it. A command of the agent's own
  // (it starts with / or !) goes alone. Pictures only start with a word, so that a path that begins with "/" is not taken for a command.
  const takesPictures = (message: string): boolean => pictures.length > 0 && !/^[/!]/.test(message)
  const goes = (message: string): string => {
    if (!takesPictures(message)) return message
    return attachmentMessage(message, pictures)
  }
  /** A message just sent is drawn at the end of the conversation, with how far it got; a command of the agent's own is not a message and has no card. */
  const newSent = (body: string, copyFiles: Attached[]): LocalSentMessage => ({
    id: sentCounter++, text: body, at: Date.now(), known: knownWith(shown, body), state: 'sending',
    ...(releaseChannel === 'dev' && copyFiles.length
      ? { copyFiles: copyFiles.map(({ path, name, file }) => ({ path, name, file })) }
      : {})
  })
  const settle = (one: LocalSentMessage, failed: string | null): LocalSentMessage =>
    failed === null ? { ...one, state: 'sent', error: undefined } : { ...one, state: 'failed', error: failed }
  const goSend = async (id: number, body: string): Promise<void> => {
    const failed = await onSend(body, true)
    setSent((was) => was.map((one) => (one.id === id ? settle(one, failed) : one)))
  }
  const sendTracked = (body: string, copyFiles: Attached[]): void => {
    if (/^[/!]/.test(body)) {
      void onSend(body)
      return
    }
    const message = newSent(body, copyFiles)
    setSent((was) => [...was, message])
    void goSend(message.id, body)
  }
  const resend = (id: number): void => {
    if (paused) return
    const message = sent.find((one) => one.id === id)
    if (!message) return
    setSent((was) => was.map((one) => (one.id === id ? { ...one, state: 'sending', seen: undefined, error: undefined } : one)))
    void goSend(id, message.text)
  }
  const forgetSent = (id: number): void => setSent((was) => was.filter((one) => one.id !== id))
  const say = (message: string): void => {
    if (promptBlocksReply) return
    // What the person sends is the newest thing in the conversation, and it shows, wherever they were reading (a reply that
    // quotes a part of an older message is sent from there).
    stick.current = true
    toEnd()
    const full = goes(message)
    const copyFiles = takesPictures(message) ? pictures : []
    if (question) onReply(question.id, full)
    // A command of the agent's own (it starts with / or !) goes alone, and the quote waits for a reply that is words.
    else if (quoted && !/^[/!]/.test(message)) {
      sendTracked(withQuote(quoted, full), copyFiles)
      setQuoted(null)
    } else sendTracked(full, copyFiles)
    setText('')
    if (takesPictures(message)) clearPictures()
  }
  const send = (event: FormEvent): void => {
    event.preventDefault()
    const message = text.trim()
    if (message || pictures.length) say(message)
  }
  // Interrupt: stop what the agent does and send these words as soon as it has stopped. They stay in the box until they have
  // gone in, and stay if they could not. (What is queued waits for the end of the turn they start.)
  const [interrupting, setInterrupting] = useState(false)
  // Something to send: words or a picture. While the agent works and there is nothing to send, the round button is Stop.
  const sendable = !!text.trim() || pictures.length > 0
  const stopsHere = task.mine && running && !sendable && !queueOpen
  const interruptible = running && !promptBlocksReply && !question && sendable
  const interrupt = async (): Promise<void> => {
    const message = text.trim()
    if ((!message && !pictures.length) || interrupting || !interruptible) return
    const withIt = !!quoted && !/^[/!]/.test(message)
    stick.current = true
    toEnd()
    setInterrupting(true)
    const full = goes(message)
    const said = withIt && quoted ? withQuote(quoted, full) : full
    // The message is drawn at once, as any is, while the agent is stopped (that takes a moment); if it could not go in, the words stay in the box
    // and the card is let go of.
    const card = /^[/!]/.test(said) ? undefined : newSent(said, takesPictures(message) ? pictures : [])
    if (card) setSent((was) => [...was, card])
    // A Claude Code task is stopped as Esc stops it on its screen: what it had queued starts as its next turns, and these words come after.
    const went = await onInterrupt(said)
    setInterrupting(false)
    if (card) setSent((was) => (went ? was.map((one) => (one.id === card.id ? settle(one, null) : one)) : was.filter((one) => one.id !== card.id)))
    if (!went) return
    setText('')
    if (withIt) setQuoted(null)
    if (takesPictures(message)) clearPictures()
  }
  // The agent's own commands, listed over the reply box while a "/" and the start of a name are typed, and its models
  // after "/model ". What the agent offers is asked when the task opens, and again when a "/" starts the reply.
  const [offers, setOffers] = useState<TaskOffers>(NO_OFFERS)
  const slashed = text.startsWith('/')
  // Terminal picked and its screen is closed: what waits is answered on a card until the screen is opened.
  const closedSession = task.mine && !!task.screen && view === 'session' && !task.terminal && !reviewInChat
  const cardsView = webShown
  const answers = task.mine && cardsView && !promptBlocksReply
  // The views of a task stay in the page once they have been shown (see .task-views): the one that is not shown is out of sight, in the same place and at the
  // same size, so that what it holds (what is scrolled, opened or selected, what is typed) is there when the person comes back. A view is drawn the first
  // time it is shown, not before. The agent's screen is let go of when it is closed: another one that opens starts afresh.
  const mounted = useRef({ terminal: false, chat: false })
  if (!task.terminal && !task.folderTerminal) mounted.current.terminal = false
  else if (sessionShown) mounted.current.terminal = true
  if (webShown) mounted.current.chat = true
  // The part of one message the person has selected in the conversation, for a Quote button over it.
  const spot = useQuoteSpot(thread, answers && !question)
  const quote = (words: string): void => {
    setQuoted(words)
    window.getSelection()?.removeAllRanges()
    replyText.current?.focus()
  }
  // A message right-clicked, the person's own or the agent's: a short menu to reply to it (the part of it that is selected, else all of it)
  // or copy it. What is quoted is cut as any quote is; what is copied is not.
  const [messageMenu, setMessageMenu] = useState<{ at: Point; selected: boolean; quote: string; copy: string } | null>(null)
  const rightClicked = (event: ReactMouseEvent<HTMLDivElement>): void => {
    if (!answers || question) return
    const message = messageOf(event.target as Node)
    if (!message || !event.currentTarget.contains(message)) return
    const chosen = selectionIn(message)
    const words = chosen ?? wordsOfMessage(message)
    const copy = chosen ?? message.getAttribute('data-copy-text') ?? words
    const forQuote = cleanQuote(words)
    // A picture or a step has no words to reply to: the right click is left as it was.
    if (!forQuote) return
    event.preventDefault()
    const box = message.getBoundingClientRect()
    // From the menu key there is no pointer: the menu opens by the message.
    setMessageMenu({ at: event.clientX || event.clientY ? { x: event.clientX, y: event.clientY } : { x: box.left + 24, y: box.top + 24 }, selected: !!chosen, quote: forQuote, copy })
  }
  // An agent that can only be written to on its screen and takes no words while it works (an agent the person added, in a terminal) takes
  // them when its turn has ended: what is sent while it works waits, and goes in then. The box takes words all the while.
  // Claude Code and Hermes take words while they work (Claude Code's own queue holds them and takes them in as it goes, Hermes puts them in the
  // turn at its next tool, as for words typed on their screens): they go in at once. Only something that waits on the screen holds them, since
  // they would answer it.
  const takesWhileWorking = (profileAgent(task.runner) === 'claude' || task.runner === 'hermes') && task.state === 'working' && !task.waitingFor && task.pending.length === 0
  const holdsReply = !!task.screen && profileAgent(task.runner) !== 'codex' && !takesWhileWorking && (task.state === 'working' || task.state === 'waiting' || !!task.waitingFor) && !task.pending.some((request) => request.kind === 'question')
  const replyHint = review ? 'Reply to task' : holdsReply ? `Reply: it goes in when ${agentOf(task)} finishes` : 'Reply, or hold ' + talkKey + ' and talk'
  // What waits to go in, and why it has not: it goes in by itself when the turn ends, unless the task stopped or it did not go in (`held`, above).
  // What the agent has in its own queue and has not taken in (it is the queue its screen shows: typed there or sent from here). Stop does not end it:
  // Claude Code starts what it holds as its next turns, as Esc does on its screen.
  const inQueue = running ? queuedByAgent : NO_WORDS
  const queueLength = inQueue.length + held.length
  // What is in the agent's own queue (Claude Code's) can be taken back to change: all of it comes back to the box, as the Up arrow brings it back to
  // the prompt on its screen. What Togle holds has its own Edit and cross, a message at a time.
  // (Not while it waits on its screen for a question or a permission: the arrow would move that choice.)
  const canTakeBack = task.mine && profileAgent(task.runner) === 'claude' && !!task.screen && inQueue.length > 0 && task.state !== 'waiting' && !task.waitingFor && task.pending.length === 0
  const takeBack = async (): Promise<void> => {
    const words = await onTakeBack()
    if (!words.length) return
    const back = words.join('\n')
    setText(text.trim() ? `${text.trimEnd()}\n\n${back}` : back)
    replyText.current?.focus()
  }
  // A message Togle holds, back in the box to change (the box is empty): its quote and its pictures come with it.
  const editHeld = (index: number): void => {
    const words = held[index]
    if (words === undefined) return
    const split = splitQuote(words)
    const said = splitPictures(split ? split.reply : words)
    if (split) setQuoted(split.quote)
    setText(said.words)
    for (const file of said.files) void attachAgain(file)
    void onHeld('drop', index)
    replyText.current?.focus()
  }
  // The Up arrow in the empty box edits what waits to go in, as it does on the agent's own screen: all of Claude Code's own queue (as its
  // screen gives it back), or else the last message Togle holds. There is no button: the queue's foot says "Hit ↑ to edit".
  const canEditByKey = !paused && !text && !pictures.length && (canTakeBack || held.length > 0)
  const editByKey = (): void => {
    if (canTakeBack) press('take-back', takeBack)()
    else editHeld(held.length - 1)
  }
  const heldWaitsForYou = !!task.heldPaused || task.state === 'stopped' || task.state === 'failed'
  const heldLine = paused ? 'Queued messages won’t transfer to another account.' :
    task.heldNote ? `It did not go in: ${task.heldNote}` : heldWaitsForYou ? 'Not sent: the task stopped.' : `Goes in when ${agentOf(task)} finishes this turn.`
  useEffect(() => {
    if (!answers) { setOffers(NO_OFFERS); return }
    let live = true
    void api.runnerOffers(task.key).then((told) => { if (live && told?.commands) setOffers(told) }, () => undefined)
    return () => { live = false }
  }, [task.key, answers, slashed])
  const [picked, setPicked] = useState(0)
  // Esc closes the list until what is typed changes.
  const [closed, setClosed] = useState(false)
  useEffect(() => { setPicked(0); setClosed(false) }, [text])
  const listed = !question && !closed ? slashList(text, offers) : null
  const at = listed ? Math.min(picked, listed.items.length - 1) : 0
  const pickedRow = useRef<HTMLButtonElement>(null)
  useEffect(() => { pickedRow.current?.scrollIntoView?.({ block: 'nearest' }) }, [at, listed?.kind])
  // Where the list has room: over the reply box, up to the task's state line; under the box when that is too little.
  const replyPlace = useRef<HTMLDivElement>(null)
  const [room, setRoom] = useState({ under: false, height: SLASH_LIST_HEIGHT })
  const rows = listed?.items.length ?? 0
  useLayoutEffect(() => {
    const place = replyPlace.current
    if (!rows || !place) return
    const box = place.getBoundingClientRect()
    const top = place.closest('.task-panel')?.querySelector('.task-status')?.getBoundingClientRect().bottom ?? 0
    const above = box.top - top - 8
    const below = window.innerHeight - box.bottom - 12
    const needed = Math.min(SLASH_LIST_HEIGHT, rows * 28 + 10)
    const under = above < needed && below > above
    setRoom({ under, height: Math.max(56, Math.min(SLASH_LIST_HEIGHT, under ? below : above)) })
  }, [rows])
  /** Enter on a listed row, or a click: a command is sent as it is, "/model" lists the models, a model is switched to. */
  const choose = (row: number): void => {
    if (!listed) return
    if (listed.kind === 'models') {
      const model = listed.items[row]
      if (model) say(`/model ${model.id}`)
      return
    }
    const command = listed.items[row]
    if (!command) return
    if (command.name === 'model' && offers.models.length) setText('/model ')
    else say(`/${command.name}`)
  }
  // Up browses the person's replies from newest to oldest and wraps. Down past the newest brings the draft back.
  const recallReply = (box: HTMLTextAreaElement, older: boolean): boolean => {
    if (question || box.selectionStart !== box.selectionEnd) return false
    if (!recall.current) {
      if (!older || box.selectionStart !== 0) return false
      const replies = repliesNewestFirst(withSent)
      const earlierThan = history?.more ? history.entries[0]?.id : undefined
      if (!replies.length && earlierThan === undefined) return false
      recall.current = { draft: text, replies, at: -1, earlierThan }
    }
    const cursor = recall.current
    if (!older) {
      if (--cursor.at < 0) setText(cursor.draft)
      else setTyped(cursor.replies[cursor.at])
      return true
    }
    const previousReply = (): void => {
      if (!cursor.replies.length) { recall.current = null; return }
      cursor.at = (cursor.at + 1) % cursor.replies.length
      setTyped(cursor.replies[cursor.at])
    }
    const before = cursor.earlierThan
    if (cursor.at + 1 === cursor.replies.length && before !== undefined) {
      if (cursor.loading) return true
      cursor.loading = true
      const at = cursor.at
      // Read the earlier turns without moving or expanding the transcript.
      void api.runnerHistory(task.key, true).catch(() => null).then(earlier => {
        if (recall.current !== cursor) return
        cursor.loading = false
        cursor.earlierThan = undefined
        const boundary = earlier?.entries.findIndex(entry => entry.id === before) ?? -1
        if (earlier && boundary > 0) cursor.replies.push(...repliesNewestFirst(earlier.entries.slice(0, boundary)))
        if (cursor.at === at && document.activeElement === box) previousReply()
      })
    } else previousReply()
    return true
  }
  const keyed = (event: KeyboardEvent<HTMLInputElement | HTMLTextAreaElement>): void => {
    // Words still being put together (Korean, Japanese, Chinese): Enter picks them there, and sends nothing.
    if (event.nativeEvent.isComposing || event.keyCode === 229) return
    if (!listed) {
      // In the box of several lines, Enter sends and Shift+Enter starts a new line. (A password's box sends as any form does.)
      if (event.key === 'Enter' && (event.ctrlKey || event.metaKey) && interruptible && event.currentTarget instanceof HTMLTextAreaElement) {
        // Ctrl+Enter interrupts: it stops what the agent does and sends these words now.
        event.preventDefault()
        void interrupt()
      } else if (event.key === 'Enter' && !event.shiftKey && event.currentTarget instanceof HTMLTextAreaElement) {
        event.preventDefault()
        const message = text.trim()
        if (message || pictures.length) say(message)
      } else if (event.key === 'Escape' && quoted) {
        // Esc lets go of the quote, as it closes the list of commands.
        event.preventDefault()
        event.stopPropagation()
        setQuoted(null)
      } else if ((event.key === 'ArrowUp' || event.key === 'ArrowDown') && !event.shiftKey && !event.ctrlKey && !event.altKey && !event.metaKey && event.currentTarget instanceof HTMLTextAreaElement) {
        const older = event.key === 'ArrowUp'
        // Up in the empty box brings the queue back first, as the queue's foot says.
        if (older && canEditByKey && !question && !recall.current) {
          event.preventDefault()
          if (!pressed) editByKey()
        } else if (recallReply(event.currentTarget, older)) event.preventDefault()
      }
      return
    }
    const count = listed.items.length
    if (event.key === 'ArrowDown') { event.preventDefault(); setPicked((at + 1) % count) }
    else if (event.key === 'ArrowUp') { event.preventDefault(); setPicked((at + count - 1) % count) }
    else if (event.key === 'Escape') { event.preventDefault(); event.stopPropagation(); setClosed(true) }
    // Tab completes the name, to go on typing what follows it.
    else if (event.key === 'Tab') { event.preventDefault(); setText(listed.kind === 'models' ? `/model ${listed.items[at].id}` : `/${listed.items[at].name} `) }
    else if (event.key === 'Enter') { event.preventDefault(); choose(at) }
  }
  // A notification can target a question from a session with no saved task.
  // Keep the decision reachable in Agents without mounting a second chat.
  const requestCards = !paused && task.pending.filter(request => !request.appSignIn && !request.codexFollowup &&
    (!sessionShown || request.terminalApproval || (!linked && request.id===requestedId))).map(request => (
    <RequestCard key={request.id} request={request} onAllow={() => onAnswer(request.id, 'allow-once')} onAlways={() => onAnswer(request.id, 'allow-always')} onRefuse={() => onAnswer(request.id, 'refuse')} onReply={(answer) => onReply(request.id, answer)} />
  ))
  const followupCard = !paused && followup && (webShown || (!linked && (!sessionShown || followups[0].id===requestedId))) &&
    <CodexQuestionCard key={followup.id} taskKey={task.key} requestId={followups[0].id}
      question={{ id: followup.id, title: followup.text, options: followup.options }} count={followups.length}
      onSend={answer => onReply(followups[0].id, answer, true)} />
  const hasDecision = !!followupCard || !!(requestCards && requestCards.length)
  // Where it is, as the list has it: its box, and the heading it is under there.
  const where = place ? place.name : kindOf(task) === 'project' ? baseName(projectFolderOf(task.folder)) : kindOf(task) === 'scheduled' ? 'Scheduled' : 'Everyday'
  const heading = place?.subjects.find((subject) => subject.tasks.some((one) => one.key === task.key))?.name
  return (
    <div className="task-panel" {...(webShown && !question && !review?.row.item.done ? fileDrop(attachFiles) : {})}>
      {review ? <ReviewHeader review={review} openAgent={()=>onView('session')}/> : <>
      <header className="task-header">
        <button className="ghost small tasks-back" onClick={onBack} aria-label="Back to the list">
          <Icon name="back" size={14} />
        </button>
        {/* From its box to it, on one line: the box's mark and name as in the list, the heading it is under, then its name. */}
        <div className="task-title">
          <span className="crumb crumb-place" title={task.folder || undefined}>
            {place && <GroupMark group={place} size="small" />}
            <span className="crumb-words">{where}</span>
          </span>
          <CrumbGap />
          {heading && (
            <>
              <span className="crumb crumb-heading" title={heading}><span className="crumb-words">{heading}</span></span>
              <CrumbGap />
            </>
          )}
          <h2 title={task.title}>{task.title}</h2>
        </div>
        <div className="task-actions">
          {sessionMenu(saveWindowCopy)}
          {/* No Stop in the header, in either view. In Chat it is the reply box's round button (it is Send while words are typed). In Terminal
              the agent's own screen is shown, and it is stopped there, with Esc (Ctrl+C in Hermes), as in any terminal. */}
          {task.mine && task.commandsRunning && task.state === 'stopped' && (
            <button className="small" disabled={!!pressed} onClick={press('end', onEndCommands)} title="Stop ended the agent's turn. The command it started is still running.">
              {pressed === 'end' ? 'Ending…' : 'End the running command'}
            </button>
          )}
          {task.mine && task.screen && !paused && (
            <button className="small" disabled={!!pressed} onClick={press('hand back', onHandBack)} title="Closes its screen here and gives you the line to open it in your own terminal. The task goes on.">
              {pressed === 'hand back' ? 'Handing back…' : 'Hand back'}
            </button>
          )}
        </div>
      </header>
      {copyStatus && <p className="hint" role="status">{copyStatus}</p>}
      <div className="task-status">
        <TaskStateChip task={paused && !task.accountChanged && !running ? { ...task, signedOut: true } : task} />
        <span className="task-agent-name"><AgentMark runner={task.runner} name={agentOf(task)} /></span>
        {/* Which model it works with and how hard it thinks, right after its name, as its own record says it (an agent that tells neither has none). */}
        {modelWords && <span className="hint status-model" title={modelTitle(model)}>{modelWords}</span>}
        <TaskBackgroundHints task={task} />
        {!linked && !task.background && <LinkTask source={{kind:'session',id:task.key}} create={false}/>}
        {/* The files changed are always the last thing before the session controls, whatever else the line says. */}
        {changed > 0 && <span className="hint files-hint">{`${changed} ${changed === 1 ? 'file' : 'files'} changed`}</span>}
        <TaskSessionControls task={task} blocked={!!pressed || paused} onYolo={onYolo} terminal={view === 'session'}
          onView={linked ? () => onView('cards') : undefined} />
        <span className="task-agent-usage" role="group" aria-label={`${agentOf(task)} usage`}>
          <span className="usage-session"><span className="usage-caption"><Icon name="usage" size={13} />This session</span><AgentUsage key={task.key} runner={task.runner} sessionId={task.sessionId ?? task.id} /></span>
          <AccountLimits runner={task.runner} />
        </span>
      </div>
      </>}

      {!task.setup && !paused && !task.signedOut && !task.accountChanged && <UpgradeRecovery session={task.key} issue={upgrade}
        plan={offerFor(task.runner,installed.map(row => row.upgrade))} active={running || task.state === 'waiting'}
        review={answers && !secretAsked && !text && !quoted && !pictures.length && !tailEntries.length &&
          lastRequest?.text && !lastRequest.attachments?.length && !lastRequest.queued && lastRequest.text.length <= 4000
          ? () => { setText(lastRequest.text); replyText.current?.focus() } : undefined} />}
      {codex ? <LocalCodexSignIn task={task} agent={agent} onStop={onStop} onContinue={() => onView('cards')} />
        : (task.accountChanged || (task.mine && task.signedOut)) && <SignedOut key={task.key} task={task} />}

      {!review && handedBack && !paused && !task.terminal && <HandedBack command={handedBack.command} folder={handedBack.folder} held={handedBack.held} />}

      {!review && !task.mine && !paused && (
        <div className="task-banner" role="note">
          {resumeFirst && !task.pid && !task.job ? <>
            <span>Continue {task.title} in {task.folder || 'its original folder'} to open Terminal.</span>
            <button className="primary small" disabled={!!pressed} onClick={press('open', onOpen)}>
              {pressed === 'open' ? 'Opening…' : 'Continue here'}
            </button>
          </> : takesOver(task) ? (
            confirmTakeOver ? (
              <>
                <span>This ends the {agentOf(task)} running in its terminal and moves the same conversation into the background, with its screen here.</span>
                <span className="row">
                  <button className="primary small" disabled={!!pressed} onClick={press('take over', onTakeOver)}>
                    {pressed === 'take over' ? 'Taking over…' : 'End it and take over'}
                  </button>
                  <button className="ghost small" onClick={() => setConfirmTakeOver(false)}>
                    Cancel
                  </button>
                </span>
              </>
            ) : (
              <>
                <span>It runs in a terminal. Take over moves it into the background and opens its screen here, so you can answer it here too.</span>
                <button className="small" onClick={() => setConfirmTakeOver(true)}>
                  Take over
                </button>
              </>
            )
          ) : task.job ? (
            <>
              <span>It runs in the background{task.waitingFor ? `, and waits: ${task.waitingFor}` : ''}. Open its screen here to see it and answer it.</span>
              <button className="primary small" disabled={!!pressed} onClick={press('open', onOpen)}>
                {pressed === 'open' ? 'Opening…' : 'Open here'}
              </button>
            </>
          ) : task.pid ? (
            <span>It runs in its own window, where it is answered.</span>
          ) : (
            <>
              <span>{task.runner in KNOWN_AGENTS ? `Togle is not running this task. Continue it here: it opens as ${agentOf(task)}'s own screen, to answer there.` : 'Togle is not running this task. Continue it here to answer it and reply to it.'}</span>
              <button className="primary small" disabled={!!pressed} onClick={press('open', onOpen)}>
                {pressed === 'open' ? 'Opening…' : 'Continue here'}
              </button>
            </>
          )}
        </div>
      )}

      {/* The two views of a task stay in the page once they have been shown, one of them out of sight (in the same place, at the same size):
          what is in them (what is opened, where each is scrolled to, what is selected, what is typed) is all still there when the person
          comes back to it. Only a screen that was closed is let go of: a new one starts afresh. */}
      <div className="task-views">
      {view === 'cards' && terminalOnly && review && <div className="tw-scroll">
        <article>
          <ReviewIntro review={review}/>
          <p className="tw-note">Open the agent to reply in its terminal.</p>
          <ReviewActions review={review}/>
        </article>
      </div>}
        {view === 'session' && !sessionShown && !closedSession && !resumeFirst && !paused &&
          (hasDecision
            ? <div className="task-view">{followupCard}{requestCards}</div>
            : <div className="tasks-empty"><p>{linked ? 'This agent has no terminal. Open the task to read and reply.' : 'This agent has no terminal.'}</p></div>)}
      {mounted.current.terminal && (
        <div className={`task-view${sessionShown ? '' : ' away'}`} inert={!sessionShown} aria-hidden={!sessionShown}>
          <TerminalPanel task={task} ending={pressed === 'end'} onEnd={press('end', onEndCommands)} active={!!sessionShown} />
            {sessionShown && hasDecision && <div className="terminal-requests">{followupCard}{requestCards}</div>}
        </div>
      )}
      {closedSession && (
        <div className="task-view">
          {/* Terminal is picked and its screen is closed: what waits is answered here, or on the screen once it is opened. */}
          {followupCard}{requestCards}
          <div className="task-banner screen-closed" role="note">
            <span>
              {task.screenClosed ?? 'Its screen is closed, and the task goes on.'}
              {task.waitingFor && !task.pending.length ? ` It waits on its screen: ${task.waitingFor}.` : ''}
            </span>
            <button className="primary small" disabled={!!pressed} onClick={press('open', onOpen)}>
              {pressed === 'open' ? 'Opening…' : 'Open the screen'}
            </button>
          </div>
        </div>
      )}
      {mounted.current.chat && (
      <div className={`task-view${webShown ? '' : ' away'}`} inert={!webShown} aria-hidden={!webShown}>
      {task.setup && <TaskSetupNotice key={task.setup} issue={task.setup} agent={agentOf(task)}
        request={shown.findLast(entry => entry.kind === 'you')?.text ?? log.findLast(entry => entry.kind === 'you')?.text}
        onTerminal={twoViews ? () => onView('session') : undefined} />}
      {/* The conversation, and over its foot what is asked of the person: a card for what the agent asks, its checklist, what is queued and the
          reply box. They are in the conversation, as the agent's own screen has its prompt in it, and the conversation scrolls under them. */}
      <div className="thread-place" ref={thread} style={{ '--dock-h': dockShown ? `${dockHeight + DOCK_FOOT}px` : '0px' } as CSSProperties}>
        <WaitLine waiting={readingConversation} label="Reading the conversation" words="Reading the conversation…" />
        <div
          className={`task-log thread${railShown ? ' has-rail' : ''}`}
          role="log"
          aria-label="The conversation"
          ref={logBox}
          onContextMenu={rightClicked}
          onScroll={(event) => {
            const box = event.currentTarget
            const left = box.scrollHeight - box.scrollTop - box.clientHeight
            // In a compact thread the first message can be less than a few
            // lines above the end. Preserve an intentional scroll back to it.
            stick.current = left < 24 && (box.scrollTop > 0 || left <= 1)
            restore.current = null
            threadScrolls.set(task.key, { top: box.scrollTop, stick: stick.current })
            setAway(left > 160)
            // Scrolled while earlier turns were on their way: the place they were asked from is not gone back to.
            if (kept.current && Math.abs(box.scrollTop - kept.current.scroll) > 1) kept.current = null
          }}
        >
          <div className="thread-messages" ref={logContent}>
            {hasEarlier && <button type="button" className="link task-earlier-turns" disabled={earlierState === 'reading'} onClick={showEarlierTurns}>
              {earlierState === 'reading' ? 'Reading earlier messages…' : 'Show earlier'}</button>}
            {hasEarlier && earlierState === 'failed' && <p className="hint" role="status">Earlier messages are unavailable. Try again.</p>}
            {withSent.length === 0 && !running && !readingConversation && !task.pending.length && task.mine && <p className="hint">{task.screen ? 'Nothing said yet. Choose Open agent to see the terminal.' : 'Nothing yet.'}</p>}
            {withSent.length === 0 && !running && !readingConversation && !task.mine && <p className="hint">Togle shows what happens in a task once it runs it.</p>}
            <Thread review={review} hasEarlier={hasEarlier} entries={withSent} agent={agentOf(task)} progress={history?.progress ?? detail.progress} state={task.turnOver ? 'idle' : task.state} active={webShown}
              onQuote={answers && !question ? quote : undefined}
              taskKey={task.key} known={known} stepsRun={running || task.commandsRunning} sending={sending} pending={task.pending} />
            {review && !task.mine && !paused && !review.row.item.done && <p className="tw-note">Read only. Open the agent to continue this session.</p>}
          </div>
        </div>
        {spot && <QuoteFloat spot={spot} onQuote={() => quote(spot.text)} />}
        {messageMenu && (
          <PointMenu
            at={messageMenu.at}
            label="This message"
            items={[
              { label: messageMenu.selected ? 'Reply to selection' : 'Reply', onSelect: () => quote(messageMenu.quote) },
              { label: messageMenu.selected ? 'Copy selection' : 'Copy', onSelect: () => void navigator.clipboard.writeText(messageMenu.copy).catch(() => undefined) }
            ]}
            onClose={() => setMessageMenu(null)}
          />
        )}
        {railShown && <ThreadRail key={task.key} prompts={prompts} log={logBox} onEarlier={hasEarlier ? showEarlierTurns : undefined} onLeaveEnd={() => { stick.current = false }} />}
        {away && (
          <button
            type="button"
            className="thread-jump"
            aria-label="Go to the latest"
            onClick={() => {
              stick.current = true
              const still = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches
              logBox.current?.scrollTo({ top: logBox.current.scrollHeight, behavior: still ? 'auto' : 'smooth' })
            }}
          >
            <Icon name="down" size={13} />
            Latest
          </button>
        )}

        {dockShown && (
          <div className="task-dock" ref={dock}>
                {webShown && followupCard}
            {!paused && !followup && !!history?.questions?.length && <CodexQuestions taskKey={task.key} questions={history.questions} onSend={onSend} />}
            {webShown && requestCards}

            {terminalDecision && (
              <div className="task-banner signed-out terminal-decision" role="status">
                <span>{task.screen ? terminalDecisionText(agentOf(task), task.waitingFor, !review && task.yolo?.enabled)
                  : `${agentOf(task)} needs your input on its own screen.`}</span>
                <span className="row">
                  {task.screen && <button className="primary small" onClick={() => onView('session')}>Open agent</button>}
                  {queueAvailable && <button type="button" className="small" aria-expanded={queueOpen}
                    onClick={() => showQueue(queueOpen ? undefined : task.key)}>{queueOpen ? 'Hide queue box' : 'Queue for later'}</button>}
                  {running && <button type="button" className="small" disabled={!!pressed} onClick={press('stop', onStop)}>Stop</button>}
                </span>
              </div>
            )}
            {task.mine && task.screen && !task.terminal && task.screenClosed && <p className="hint">{task.screenClosed}</p>}

            {/* The agent's own checklist for the turn at hand, on top of the reply box. */}
            {plan && <PlanCard compact={!!review} key={`${task.key} ${lastTurnKey(shown) ?? ''}`} keep={`${task.key} ${lastTurnKey(shown) ?? ''}`} plan={plan} />}

            {/* What waits to go in: in the agent's own queue (typed on its screen, or sent from here: one queue, as its screen shows it, which
                takes it in as it works) and, for an agent that takes words only when its turn has ended, what Togle holds for it, as it will
                be said, with when it goes in. */}
            {task.mine && queueLength > 0 && (
              <div className="held-reply" role="status" aria-label="Queued messages">
                <div className="held-head">
                  <span className="held-title">Queued</span>
                  <span className="held-count" aria-label={`${queueLength} ${queueLength === 1 ? 'message' : 'messages'}`}>{queueLength}</span>
                </div>
                <ol className="held-words">
                  {inQueue.map((words, index) => {
                    const split = splitQuote(words)
                    const said = splitPictures(split ? split.reply : words)
                    return (
                      <li key={`queued-${index}`} className="held-row">
                        <span className="held-text">{split && <QuoteBlock text={split.quote} />}{said.words}{!!said.files.length && <span className="held-pictures">{said.words ? ' · ' : ''}{attachmentCount(said.files)}</span>}</span>
                        {/* The agent has it, and takes it in as it works. */}
                        <Ticks state="delivered" />
                      </li>
                    )
                  })}
                  {held.map((words, index) => {
                    const split = splitQuote(words)
                    // The pictures that went with it are said as a count: they come back as chips when it is put back in the box.
                    const said = splitPictures(split ? split.reply : words)
                    return (
                      <li key={index} className="held-row">
                        <span className="held-text">{split && <QuoteBlock text={split.quote} />}{said.words}{!!said.files.length && <span className="held-pictures">{said.words ? ' · ' : ''}{attachmentCount(said.files)}</span>}</span>
                        {/* Togle holds it: the agent does not have it yet. */}
                        <Ticks state="sending" title={`Waiting: it goes in when ${agentOf(task)} can take it`} />
                        <span className="held-row-actions">
                          {/* Back in the box to change, when the box is empty. */}
                        {!paused && !text && (
                            <button type="button" className="ghost small held-edit" aria-label={`Edit queued message ${index + 1}`} title="Put it back in the box to change it" onClick={() => editHeld(index)}>Edit</button>
                          )}
                          <button type="button" className="ghost small held-remove" aria-label={`Remove queued message ${index + 1}`} title="Take it back" onClick={() => void onHeld('drop', index)}><Icon name="close" size={12} /></button>
                        </span>
                      </li>
                    )
                  })}
                </ol>
                <div className="held-foot">
                  {held.length > 0 ? (
                    <>
                      <span className={task.heldNote ? 'held-line bad' : 'held-line'}>{heldLine}{canEditByKey ? ' Hit ↑ to edit.' : ''}</span>
                      <span className="held-actions">
                        {!paused && (heldWaitsForYou
                          ? <button type="button" className="small" disabled={!!pressed} onClick={press('held-send', () => onHeld('send'))}>{pressed === 'held-send' ? 'Sending…' : 'Send now'}</button>
                          : <button type="button" className="small" disabled={!!pressed} onClick={press('held-interrupt', () => onHeld('interrupt'))} title={`Stops what ${agentOf(task)} is doing and sends what is queued now`}>{pressed === 'held-interrupt' ? 'Interrupting…' : 'Interrupt and send'}</button>)}
                        {held.length > 1 && <button type="button" className="ghost small" onClick={() => void onHeld('drop')}>Remove all</button>}
                      </span>
                    </>
                  ) : (
                    <span className="held-line">{agentOf(task)} takes {inQueue.length === 1 ? 'it' : 'these'} in as it works.{canEditByKey ? ' Hit ↑ to edit.' : ''}</span>
                  )}
                </div>
              </div>
            )}

            {task.mine && !promptBlocksReply && (
              <div className="task-reply-place" ref={replyPlace}>
                {listed && (
                  <div className={room.under ? 'slash-list under' : 'slash-list'} style={{ maxHeight: room.height }} id="slash-list" role="listbox" aria-label={listed.kind === 'models' ? `${agentOf(task)}'s models` : `${agentOf(task)}'s commands`}>
                    {listed.kind === 'models'
                      ? listed.items.map((model, row) => (
                          <button type="button" role="option" id={`slash-${row}`} aria-selected={row === at} className={row === at ? 'on' : ''} ref={row === at ? pickedRow : undefined} key={model.id} title={model.description || undefined} onMouseDown={(event) => event.preventDefault()} onMouseMove={() => setPicked(row)} onClick={() => choose(row)}>
                            <b>{model.name}</b>
                            <small>{model.description}</small>
                          </button>
                        ))
                      : listed.items.map((command, row) => (
                          <button type="button" role="option" id={`slash-${row}`} aria-selected={row === at} className={row === at ? 'on' : ''} ref={row === at ? pickedRow : undefined} key={command.name} title={`/${command.name}${command.hint ? ` ${command.hint}` : ''}${command.description ? `\n${command.description}` : ''}`} onMouseDown={(event) => event.preventDefault()} onMouseMove={() => setPicked(row)} onClick={() => choose(row)}>
                            <b>/{command.name}{command.hint && <span> {command.hint}</span>}</b>
                            <small>{command.description}</small>
                          </button>
                        ))}
                  </div>
                )}
                {quoted && !question && <QuoteBar quote={quoted} onRemove={() => { setQuoted(null); replyText.current?.focus() }} />}
                <form className="task-reply" onSubmit={send}>
                  {pasteNote && <p className="reply-note" role="alert">{pasteNote}</p>}
                  <PictureChips pictures={pictures} onRemove={(path) => { removePicture(path); replyText.current?.focus() }} />
                  <div className="reply-row">
                    {!question && <AttachButton onFiles={attachFiles} />}
                    {/* A box that grows with what is typed: Enter sends, Shift+Enter starts a new line. A password is one line, and not shown. */}
                    {question?.questions?.[0]?.secret ? (
                      <input value={text} onChange={(event) => setText(event.target.value)} onKeyDown={keyed} placeholder={replyHint} aria-label="Reply to the agent" type="password" />
                    ) : (
                      <textarea ref={replyText} rows={1} value={text} onChange={(event) => setText(event.target.value)} onKeyDown={keyed} onPaste={pasteIn} placeholder={replyHint} aria-label="Reply to the agent" aria-autocomplete="list" aria-controls={listed ? 'slash-list' : undefined} aria-activedescendant={listed ? `slash-${at}` : undefined} />
                    )}
                  {review && !secretAsked && !text && webShown && <ReplyMic field={replyText} shortcut={talkKey}/>}
                    {interruptible && (
                      <button type="button" className="reply-interrupt small" disabled={interrupting} onClick={() => void interrupt()} title={`Stops what ${agentOf(task)} is doing and sends this now (Ctrl+Enter)`}>
                        <Icon name="stop" size={11} />
                        {interrupting ? 'Interrupting…' : 'Interrupt'}
                      </button>
                    )}
                    {stopsHere ? (
                      <button type="button" className="reply-send stop" disabled={!!pressed} aria-label={pressed === 'stop' ? 'Stopping' : 'Stop'} title={task.screen ? 'Stops what the agent is doing, as Esc does on its screen (Ctrl+C in Hermes)' : 'Stops what the agent is doing'} onClick={press('stop', onStop)}>
                        {pressed === 'stop' ? <i className="row-spin" /> : <Icon name="stop" size={12} />}
                      </button>
                    ) : (
                      <button className={sendable ? 'reply-send primary' : 'reply-send'} disabled={!sendable} aria-label={holdsReply ? 'Send when it finishes' : 'Send'} title={holdsReply ? `It goes in when ${agentOf(task)} finishes` : undefined}>
                        <Icon name="arrowUp" size={17} />
                      </button>
                    )}
                  </div>
                </form>
              </div>
            )}
          </div>
        )}
      </div>
      </div>
      )}
      </div>
      {appRequest?.appSignIn && <ConnectorSignIn key={appRequest.codexInputId} url={appRequest.appSignIn} yolo={!review && task.yolo?.enabled}
        disabled={!!pressed} choose={index => press('sign-in', async () => { await onReply(appRequest.id, signInChoices[index]) })()} />}
    </div>
  )
}

function TaskSessionControls({ task, blocked, onYolo, terminal, onView }: {
  task: TaskView | RemoteTask
  blocked: boolean
  onYolo: (enabled: boolean, version: string) => Promise<void>
  terminal: boolean
  onView?: (terminal: boolean) => void
}) {
  const mode = task.yolo
  const local = 'runner' in task
  const version = mode && ('version' in mode ? mode.version : mode.token)
  const reason = version ? undefined : mode || (!local && task.mine && task.remoteTerminal !== true)
    ? 'This device needs Terminal access to change YOLO.'
    : !task.mine || task.state === 'stopped' || task.state === 'failed' ? 'Continue this session in Togle to enable YOLO.'
      : 'This session handles permission requests in the agent’s own terminal.'
  return <div className="task-status-controls">
    {!task.setup && !task.background && <YoloControl enabled={mode?.enabled === true} version={version} blocked={blocked} reason={reason} onChange={onYolo} />}
    {onView && <TaskDestinationButton terminal={terminal} onChange={onView} />}
  </div>
}

function YoloControl({ enabled, version, blocked, reason, onChange }: { enabled: boolean; version?: string; blocked: boolean; reason?: string; onChange: (enabled: boolean, version: string) => Promise<void> }) {
  const [confirming, setConfirming] = useState<string>()
  const [pending, setPending] = useState(false)
  const change = (on: boolean): void => {
    if (pending || blocked || !version) return
    setConfirming(undefined)
    setPending(true)
    void onChange(on, version).finally(() => setPending(false))
  }
  return <>
    <button type="button" className={enabled ? 'small yolo-control danger' : 'small yolo-control'} aria-label="YOLO mode" aria-pressed={enabled}
      title={reason ?? 'YOLO approves eligible actions. Sign-ins and questions still need you.'} aria-description={reason} disabled={blocked || pending || !version}
      onClick={() => enabled ? change(false) : setConfirming(version)}>{pending ? 'Updating YOLO…' : enabled ? 'YOLO on' : 'YOLO off'}</button>
    {version && confirming === version && !enabled && !blocked && <FormOver className="yolo-confirmation" label="Enable YOLO mode" onClose={() => setConfirming(undefined)} onSubmit={() => change(true)}>
      <h3>Enable YOLO for this session?</h3>
      <p>Togle will approve eligible commands, file access, and Claude Code connector calls in this session, including requests already waiting.</p>
      <p>You’ll still handle sign-ins, questions and prompts that require a person.</p>
      <div className="row">
        <button type="button" className="small" onClick={() => setConfirming(undefined)}>Cancel</button>
        <button type="submit" className="small danger">Enable YOLO</button>
      </div>
    </FormOver>}
  </>
}

function TaskDestinationButton({ terminal, onChange }: { terminal: boolean; onChange: (terminal: boolean) => void }) {
  return <button type="button" className="small task-destination" onClick={() => onChange(!terminal)}
    title={terminal ? 'Open this conversation in Tasks' : 'Open this session’s terminal in Agents'}>
    <Icon name={terminal ? 'todo' : 'terminal'} size={15}/>
    {terminal ? 'Open task' : 'Open agent'}
  </button>
}

/**
 * A task whose agent has no ACP: it runs in a terminal of Togle's own, which the person reads and types into. Togle cannot
 * see what it asks, so the terminal is where it is answered. Words its command had no place for wait to be typed in.
 */
function TerminalPanel({ task, ending, onEnd, active }: { task: TaskView; ending: boolean; onEnd: () => void; active: boolean }) {
  const running = task.state === 'working' || task.state === 'waiting'
  return (
    <TerminalView waiting={task.state === 'waiting' && !task.pending.length} taskKey={task.key} title={task.setup ? undefined : task.folderTerminal ? 'Shell' : agentOf(task)} folderTerminal={task.folderTerminal} shellEnded={task.shellEnded} paneKeys={task.paneKeys} screenId={task.screenId} guard={task.screen && !task.setup ? task.runner : undefined} active={active}>
      {/* The agent's own screen needs no words about itself: it is the screen the person knows. */}
      {!task.screen && !task.folderTerminal && (
        <div className="task-banner" role="note">
          <span>{running ? `${agentOf(task)} runs in this terminal. It asks here, and you answer here, as in any terminal.` : `${agentOf(task)} has ended. What it printed stays here.`}</span>
          {running && task.mine && (
            <button className="small" disabled={ending} onClick={onEnd} title="Ends the agent and what it started">
              {ending ? 'Ending…' : 'End it'}
            </button>
          )}
        </div>
      )}
      {running && task.words && (
        <div className="task-banner task-words" role="note">
          <span>
            When {agentOf(task)} is ready, type your words in and press Enter: <q>{task.words}</q>
          </span>
          <button className="primary small" onClick={() => void api.typeTerminalWords(task.key).catch(() => undefined)}>
            Type them in
          </button>
        </div>
      )}
    </TerminalView>
  )
}

/** A task on another of the person's devices, in the same one line as a task here. */
function groupsOnDevice(device: DeviceTasks): (RemoteTaskGroup & { rows: RemoteTask[] })[] {
  const left = new Map(device.tasks.map(task => [task.key, task]))
  const groups = (device.groups ?? []).map(group => ({
    ...group, rows: group.tasks.flatMap(key => {
      const task = left.get(key)
      left.delete(key)
      return task ? [task] : []
    })
  }))
  const other = new Map<string, RemoteTask[]>()
  for (const task of left.values()) {
    const name = task.folder || 'Everyday'
    const rows = other.get(name)
    if (rows) rows.push(task)
    else other.set(name, [task])
  }
  return [...groups, ...[...other].map(([name, rows]) => ({
    id: 'older:' + name, name, kind: (name === 'Everyday' ? 'everyday' : 'project') as GroupKind, tasks: rows.map(task => task.key), rows
  }))]
}

function RemoteDeviceGroups({ device, now, selected, connected, filtering, canLoadEarlier, folded, toggleFold, select, problem }: {
  device: DeviceTasks; now: number; selected?: string; connected: boolean; filtering: boolean; canLoadEarlier: boolean; folded: Set<string>;
  toggleFold: (key: string) => void; select: (key: string) => void; problem: (message: string) => void
}) {
  const [menu, setMenu] = useState<{ at: Point; group?: string; task?: string }>()
  const [editing, setEditing] = useState<RemoteTaskGroup>()
  const [loadingEarlier, setLoadingEarlier] = useState(false)
  const foldKey = `device:${device.device}`
  const isFolded = folded.has(foldKey)
  const listId = `device-tasks-${device.device}`
  const groups = groupsOnDevice(device)
  const reachable = connected && device.online
  const offline = useOfflineAfter(reachable)
  const canStart = reachable && !!device.start
  const canArrange = canStart && !!device.groups
  const needsSetup = device.role === 'server' && device.online && device.at && !device.desktopReports
  const status = device.updateRequired ? 'Update required' : reachable ? (device.canAct === false ? 'Online · View only' : 'Online')
    : !device.at || offline && connected ? 'Offline' : 'Reconnecting'
  const row = (task: RemoteTask, withFolder: boolean) => (
    <TaskRow key={task.key} task={task} now={now} online={reachable} selected={remoteKey(device.device, task.key) === selected}
      withFolder={withFolder} onSelect={() => select(remoteKey(device.device, task.key))}
      onPreview={reachable ? () => warmSharedConversation(device, task) : undefined}
      onMenu={canArrange ? at => setMenu({ at, task: task.key }) : undefined} />
  )
  const choose = (event: ReactMouseEvent, target: { group?: string; task?: string }): void => {
    if (!canArrange) return
    event.preventDefault()
    const box = event.currentTarget.getBoundingClientRect()
    setMenu({ at: event.clientX || event.clientY ? { x: event.clientX, y: event.clientY } : { x: box.left, y: box.bottom }, ...target })
  }
  const newTask = (group?: string): void => {
    void api.openTaskBox({ device: device.device, ...(group ? { group } : {}) }).catch(error => problem(errorText(error)))
  }
  const change = (request: RemoteGroupChange): void => { void api.reachChangeGroup(device.device, request).catch(error => problem(errorText(error))) }
  const chosenGroup = groups.find(group => group.id === menu?.group)
  const chosenTask = device.tasks.find(task => task.key === menu?.task)
  const menuItems = chosenGroup ? [
    { label: 'Rename group', onSelect: () => setEditing(chosenGroup) },
    ...(chosenGroup.kind === 'made' ? [{ label: 'Delete group', danger: true, onSelect: () => change({ kind: 'remove', group: chosenGroup.id }) }] : [])
  ] : chosenTask ? (device.groups ?? []).filter(group => group.kind !== 'scheduled' && !group.tasks.includes(chosenTask.key))
    .map(group => ({ label: `Move to ${group.name}`, onSelect: () => change({ kind: 'place', task: chosenTask.key, group: group.id }) })) : []

  return (
    <section className="task-device task-remote-device" aria-label={`Agent tasks on ${device.name}`}>
      <DeviceTaskHeading name={device.name + (device.role === 'server' ? ' · server' : '')} role={device.role} updatedAt={device.at}
        status={status}
        content={listId} folded={isFolded} onFold={() => toggleFold(foldKey)} />
      <div id={listId} className="device-task-content" hidden={isFolded}>
        {!isFolded && <>
        {!filtering && <SharedAgentUsageList device={device.device} available={device.agentUsage === true} online={reachable} now={now} />}
        {device.updateRequired && <p className="empty">
          {deviceUpdateInstructions(device.role, desktopProduct)}{' '}
          {device.role === 'server' && <button type="button" className="link" onClick={() => api.openExternal(desktopProduct.serverLink)}>{desktopProduct.serverLabel}</button>}
        </p>}
        {filtering ? !!device.tasks.length && <div className="task-list" role="list">{device.tasks.map(task => row(task, true))}</div>
        : groups.length ? <div className="task-groups">
          {groups.map(group => {
            const key = `${foldKey}:group:${group.id}`
            const collapsed = folded.has(key)
            const hasOpen = collapsed && group.rows.some(task => remoteKey(device.device, task.key) === selected)
            const where = group.where ?? (group.kind === 'project' ? device.start?.folder || 'Shared folder' : '')
            return <TaskGroupCard key={group.id} group={{ ...group, key, where, folder: group.startIn || '', counts: countsOf(reachable ? group.rows : []) }}
              folded={collapsed} hasOpen={hasOpen} onFold={() => toggleFold(key)}
              onMenu={!canArrange || group.id.startsWith('older:') ? undefined : event => choose(event, { group: group.id })}
              start={device.start && group.startIn ? { disabled: !canStart, label: `New task in ${group.name} on ${device.name}`, run: () => newTask(group.id) } : undefined}>
              {group.rows.length ? <div className="task-list" role="list">
                {group.rows.map(task => row(task, group.kind !== 'project' || (group.startIn ?? group.name) !== task.folder))}
              </div> : <p className="group-empty">No tasks in this group yet.</p>}
            </TaskGroupCard>
          })}
        </div> : !device.updateRequired && !device.sessionCatalog?.more && <p className="empty">{needsSetup ? 'Finish setup in the server terminal to share a project folder.' : device.at ? 'No recent tasks on this device.' : 'No tasks shared yet.'}</p>}
        {canLoadEarlier && <button className="link task-earlier-toggle" type="button" disabled={loadingEarlier}
          onClick={() => {
            setLoadingEarlier(true)
            void api.reachLoadMoreSessions(device.device).catch(error => problem(errorText(error))).finally(() => setLoadingEarlier(false))
          }}>
          {loadingEarlier ? 'Loading…' : 'Show earlier sessions'}
        </button>}
        </>}
      </div>
      {canArrange && menu && !!menuItems.length && <PointMenu at={menu.at} label={chosenTask ? `Move ${chosenTask.title}` : `Change ${chosenGroup?.name}`}
        items={menuItems} onClose={() => setMenu(undefined)} />}
      {editing && <GroupNameDialog initial={editing.name} disabled={!canArrange} onClose={() => setEditing(undefined)}
        onSave={name => api.reachChangeGroup(device.device, { kind: 'rename', group: editing.id, name })} />}
    </section>
  )
}

function useOfflineAfter(online: boolean): boolean {
  const [offline, setOffline] = useState(false)
  useEffect(() => {
    if (online) { setOffline(false); return }
    const timer = window.setTimeout(() => setOffline(true), 6_000)
    return () => window.clearTimeout(timer)
  }, [online])
  return !online && offline
}

type RemoteSend = Extract<RemoteAct, { what: 'send-message' }>
type RemoteControl = Exclude<RemoteAct, RemoteSend>
type RemoteReply = SentMessage & { action: RemoteSend; receipt?: PhoneDelivery; files?: Attached[] }
const NO_REMOTE_REPLIES: RemoteReply[] = []
const EMPTY_REPLY_OUTBOX: ReplyOutboxSnapshot = { queued: [], confirmations: [] }
const remoteSends = new Map<string, Promise<void>>()

function useReplyOutbox(member: boolean): ReplyOutboxSnapshot | null {
  const [outbox, setOutbox] = useState<ReplyOutboxSnapshot | null>(null)
  useEffect(() => {
    if (!member) { setOutbox(null); return }
    let read = 0
    const refresh = async () => {
      const turn = ++read
      const snapshot = await api.queuedReachReplies().catch(() => EMPTY_REPLY_OUTBOX)
      if (turn === read) setOutbox(snapshot)
    }
    void refresh()
    const stop = api.onReachChanged(() => void refresh())
    return () => { read++; stop() }
  }, [member])
  return member ? outbox : null
}

function ReplyQueue({ replies, waiting, problem }: { replies: QueuedRemoteReply[]; waiting: (reply: QueuedRemoteReply) => string; problem: (error: string) => void }) {
  return <div className="remote-outbox" aria-label="Queued replies" role="region">
    {replies.map(reply => <div key={reply.id} className="remote-outbox-reply">
      <div><b>{reply.state === 'failed' ? 'Reply needs attention' : reply.state === 'sending' ? 'Sending' : waiting(reply)}</b>
        <p>{reply.text}</p>{reply.error && <p role="status">{reply.error}</p>}</div>
      <button type="button" className="ghost small" disabled={reply.state === 'sending'} onClick={() =>
        void api.cancelQueuedReachReply(reply.device, reply.id).catch(failure => problem(errorText(failure)))}>Remove</button>
    </div>)}
  </div>
}

/** A shared task, its current request, and the actions the host offers. */
function RemotePanel({ terminal, review, linked, onSection, device, task, now, connected, onBack, sessionMenu, queued, confirmation, act }: { terminal: boolean; review?: TaskReview; linked: boolean; onSection: (terminal:boolean) => void; device: DeviceTasks; task: RemoteTask; now: number; connected: boolean; onBack: () => void; sessionMenu: ReactNode; queued: QueuedRemoteReply[] | null; confirmation?: RemoteReplyConfirmation; act: (remote: RemoteAct) => Promise<RemoteReplyResult | undefined> }) {
  const inFlight = useRef(false)
  const key = remoteKey(device.device, task.key)
  const [busy, setBusy] = useKeptState<RemoteControl | null>(`busy:${key}`, null)
  const [answered, setAnswered] = useState<{ request: string; approval?: string; choice?: ApprovalChoice }>()
  const [confirmHandoff, setConfirmHandoff] = useState<string>()
  const [reviewToken, setReviewToken] = useState<string>()
  const [error, setError] = useState('')
  const [draft, setDraft] = useKeptState(`reply:${key}`, '')
  const [quoted, setQuoted] = useKeptState<string | null>(`quote:${key}`, null)
  const [sent, setSent] = useKeptState(`sent:${key}`, NO_REMOTE_REPLIES)
  const [queueing, setQueueing] = useState(false)
  const savingQueue = useRef(false)
  const replyText = useRef<HTMLTextAreaElement>(null)
  const attached = useAttached(key, true)
  const attachFiles = (files: File[]): void => { void attached.attach(files).then(problem => setError(problem ?? '')) }
  const talkKey = useHotkeys().find(item => item.id === 'dictate')?.keys || 'F9'
  const reachable = connected && device.online
  const running = reachable && hasActiveTurn(task)
  const offline = useOfflineAfter(reachable)
  const here = task.mine && !task.terminal
  const canAct = reachable && device.canAct !== false && here
  const terminalHistory = !task.mine && task.canRead === true
  const runner = task.key.split(':')[0]
  const profile = device.start?.agents.find(agent => agent.runner === runner)
  const serverCodex = device.role === 'server' && profileAgent(runner) === 'codex'
  const signedOut = profile?.login?.state === 'signed-out'
  const savedCodex = serverCodex && canReopenChat(task) && (!task.handoff || task.handoff.kind === 'saved')
  const signIn = reachable && !task.setup && canSignIn(device, runner) && (savedCodex || task.mine || terminalHistory)
  const shared = sharesConversation(device, task)
  const canRead = reachable && shared
  const appRequest = reachable && task.state === 'waiting' && here && !signIn
    ? task.pending.find(request => request.appSignIn) : undefined
  const terminalDecision = reachable && here && !signIn && needsTerminalDecision(task, !!task.pending.length)
  const decline = reachable && task.state === 'waiting' && task.pending.some(request => declineOnly(request.choices))
  const canCompose = !appRequest && !decline && !terminalDecision && !signIn && !device.updateRequired && shared && here && device.canAct === true && task.canSend === true
  const queueBeforeSend = !reachable || queued?.some(reply => reply.state !== 'failed') === true
  const canSend = !review?.row.item.done && canRead && canCompose && queued !== null && !queueBeforeSend
  const canAttach = canCompose && device.attachments === true
  const canQueue = canCompose && queueBeforeSend && !attached.pictures.length && !!draft.trim()
  const hasReply = !!draft.trim() || (canAttach && attached.pictures.length > 0)
  const canUseTerminal = task.mine && task.remoteTerminal === true
  const terminalGuard = task.setup || task.panes?.mainShell ? undefined : task.agent === 'Claude Code' ? 'claude'
    : task.agent === 'Codex' || task.agent === 'Hermes' ? task.agent.toLowerCase() : undefined
  const setView = (view:'chat'|'terminal') => onSection(view === 'terminal')
  const showTerminal = canUseTerminal && terminal
  const terminalHelp = terminal && !canUseTerminal && !signIn && !terminalHistory
  const openedTerminal = useRef(false)
  openedTerminal.current = canUseTerminal && (openedTerminal.current || showTerminal)
  const handoff = signIn || (savedCodex && (signedOut || task.accountChanged)) ? undefined : desktopHandoff(device, task)
  const takeOverToken = reachable ? handoff?.token : undefined
  const folderReview = handoff?.reviewClaudeFolder && reviewToken === takeOverToken ? reviewToken : undefined
  const confirmWorking = !!takeOverToken && handoff?.interrupts && confirmHandoff === takeOverToken
  // The host may have changed turns while away. Require a fresh review before interrupting work.
  useEffect(() => {
    if (!reachable) {
      setConfirmHandoff(undefined)
      setReviewToken(undefined)
    }
  }, [reachable])
  const { report, clockProblem, retry, loadEarlier } = useSharedConversation(device.device, task, shared, reachable,
    !terminal, confirmation?.id, device.chatFollow === true)
  const latest = task.line?.trim()
  const failure = task.state === 'failed' ? latest : undefined
  const upgrade = upgradeProblem(runner,failure)
  const codexFailure = reachable && here && !task.setup && serverCodex && task.state === 'failed' &&
    (task.signedOut || (!device.start?.codexDeviceLogin && failure === 'Codex is signed out.'))
  const differentLogin = task.accountChanged && !!profile?.login?.tag
  const manual = codexFailure && !device.start?.codexDeviceLogin
  const codexInUse = savedCodex && error === CODEX_THREAD_IN_USE && !!takeOverToken
  const newCodexTask = savedCodex && !codexInUse && reachable && device.canAct === true && !device.updateRequired &&
    profile && !task.accountChanged && !signIn && (!handoff || !!error)
  const [reviewLogin, setReviewLogin] = useState<false | 'review' | 'ready'>(false)
  useEffect(() => {
    if (signIn) setReviewLogin(was => (task.signedOut && task.state === 'failed') || was === 'review' ? 'review' : 'ready')
    else if ((!savedCodex && task.state !== 'idle') || (task.accountChanged && profile?.login?.tag)) setReviewLogin(false)
  }, [task.signedOut, savedCodex, signIn, task.state, task.accountChanged, profile?.login?.tag])
  const connectedAgain = reviewLogin && !signIn && task.mine && !!profile?.login?.tag && !task.accountChanged
  useEffect(() => {
    if (!connectedAgain || reviewLogin === 'review') return
    const timer = setTimeout(() => setReviewLogin(false), 8000)
    return () => clearTimeout(timer)
  }, [connectedAgain, reviewLogin])
  const repeatsQuestion = task.pending.some(request => request.question && (latest === request.question || latest === `Asks: ${request.question}`))
  const activity = report?.activity
  const entries = useMemo(() => sharedEntries(activity ?? (latest && !failure && !repeatsQuestion ? [{ kind: 'agent', text: latest }] : [])),
    [activity, latest, failure, repeatsQuestion])
  const recorded = useMemo(() => {
    if (!shared) return new Map<number, number>()
    const settled = sent.filter(message => message.state !== 'sending')
    return new Map(placeSent(settled, entries, NO_WORDS, NO_WORDS, hideSecrets)
      .flatMap(({ message, entry }) => entry ? [[message.id, entry.id] as const] : []))
  }, [shared, sent, entries])
  const sending = new Map<number, Sending>()
  const queuedIds = queued?.length ? new Set(queued.map(reply => reply.id)) : undefined
  const visibleSent = shared ? sent.filter(message => !recorded.has(message.id) && !queuedIds?.has(message.action.id)) : []
  const withSent = visibleSent.length ? [...entries, ...visibleSent.map((message): LogEntry => {
    sending.set(-message.id, { delivery: tailDelivery(message), error: message.error,
      openTerminal: canUseTerminal && reachable ? () => setView('terminal') : undefined,
      retry: canSend && message.state === 'failed' ? () => sendReply(message) : undefined,
      forget: message.state === 'failed' ? () => setSent(was => was.filter(item => item.id !== message.id)) : undefined })
    return { id: -message.id, at: message.at, kind: 'you', text: message.text, attachments: message.attachments }
  })] : entries
  const preview = !visibleSent.length ? promptPreview(report) : undefined
  const displayed = preview ? [{ ...preview, id: Number.MIN_SAFE_INTEGER, at: preview.at ?? 0, kind: 'you' as const }, ...withSent] : withSent
  const recover = entries.findLast(entry => entry.kind === 'you')
  const previous = reviewLogin === 'review' && task.state === 'idle' && canSend && profile?.login?.tag && !task.accountChanged &&
    !draft && !quoted && !attached.pictures.length && withSent.findLast(entry => entry.kind === 'you')
  useEffect(() => {
    if (!recorded.size) return
    const used = new Set(recorded.values())
    const matchedEntries = entries.filter(entry => used.has(entry.id))
    // Identical replies each need a distinct entry in the agent's record.
    setSent(was => {
      const pending = was.filter(message => !recorded.has(message.id))
      if (pending.length === was.length) return was
      if (!pending.length) return NO_REMOTE_REPLIES
      return pending.map(message => {
        const matched = knownWith(matchedEntries, message.text, message.attachments, hideSecrets)
        return matched.length ? { ...message, known: [...new Set([...message.known, ...matched])] } : message
      })
    })
  }, [entries, recorded, setSent])

  async function perform(action: RemoteControl): Promise<void> {
    if ((action.what === 'take-over' ? !takeOverToken || action.token !== takeOverToken : !canAct) || busy || inFlight.current) return
    inFlight.current = true
    setBusy(action)
    setError('')
    try {
      await act(action)
      if (action.what === 'reply-choice') setAnswered({ request: action.request })
      if (action.what === 'allow-once' || action.what === 'refuse-approval')
        setAnswered({ request: action.request, approval: action.token, choice: action.what })
      retry()
    } catch (failure) {
      const message = errorText(failure)
      if (action.what === 'take-over' && handoff?.kind === 'saved' && message === CLAUDE_FOLDER_TRUST_REQUIRED) {
        if (handoff.reviewClaudeFolder) setReviewToken(action.token)
        else setError(`Approve this folder in Claude Code on ${device.name}, then choose Continue again.`)
      } else setError(message)
    } finally {
      inFlight.current = false
      setBusy(null)
    }
  }

  function sendReply(message: RemoteReply): void {
    if (!canSend) return
    let accepted = false
    setSent(was => {
      const existing = was.find(item => item.id === message.id)
      if (message.state === 'failed' ? existing?.state !== 'failed' : !!existing) return was
      accepted = true
      const pending: RemoteReply = { ...(existing ?? message), state: 'sending', error: undefined }
      if (existing) return was.map(item => item.id === message.id ? pending : item)
      const oldReceipts = new Set(was.filter(item => item.state === 'sent').slice(0, -23))
      return [...was.filter(item => !oldReceipts.has(item)), pending]
    })
    if (!accepted) return

    // The host processes one reply at a time. Keep that order when the panel unmounts and reopens.
    const next = (remoteSends.get(key) ?? Promise.resolve()).then(async () => {
      try {
        const receipt = message.files?.length
          ? await api.reachSendFiles(device.device, message.action, await readSelectedAttachments(message.files))
          : await act(message.action)
        if (!receipt) throw new Error('Check the conversation for your message.')
        if (receipt === 'waiting') setSent(was => was.filter(item => item.id !== message.id))
        else setSent(was => was.map(item => item.id === message.id ? { ...item, state: 'sent', receipt, files: undefined } : item))
      } catch (failure) {
        setSent(was => was.map(item => item.id === message.id ? { ...item, state: 'failed', error: errorText(failure) } : item))
      }
      retry()
    })
    remoteSends.set(key, next)
    const finished = () => { if (remoteSends.get(key) === next) remoteSends.delete(key) }
    void next.then(finished, finished)
  }

  function send(): void {
    const text = draft.trim()
    const files = canAttach ? attached.pictures : []
    if ((!canSend && !canQueue) || (!text && !files.length) || savingQueue.current) return
    const id = Array.from(crypto.getRandomValues(new Uint8Array(12)), byte => byte.toString(16).padStart(2, '0')).join('')
    const at = Date.now()
    const action: RemoteSend = { what: 'send-message', task: task.key, id, createdAt: at, text,
      ...(task.origin ? { ifLogin: task.origin } : {}), ...(quoted ? { quote: quoted } : {}) }
    if (!canSend) {
      savingQueue.current = true
      setQueueing(true)
      setError('')
      void api.queueReachReply(device.device, action).then(() => {
        setDraft(current => current === draft ? '' : current)
        setQuoted(current => current === quoted ? null : current)
      }, failure => setError(errorText(failure))).finally(() => {
        savingQueue.current = false
        setQueueing(false)
      })
      return
    }
    const body = replyWords(action)
    const attachments = files.length ? files.map(file => ({ name: attachmentName(file.name) })) : undefined
    setDraft('')
    setQuoted(null)
    if (files.length) attached.clear()
    replyText.current?.focus()
    followSharedConversation(key)
    sendReply({ id: sentCounter++, text: body, at, action, attachments, files, known: knownWith(entries, body, attachments, hideSecrets), state: 'sending' })
  }
  const remoteRequests = reachable && task.pending.filter(request => !request.appSignIn).map(request => {
    const approval = task.state === 'waiting' && canReviewApproval(request) ? request.approval : undefined
    if (showTerminal && !approval) return null
    if (approval && answered?.request === request.id && answered.approval === approval) return null
    const connector = request.kind === 'command' ? request.connector : undefined
    const choices = request.kind === 'question' && Array.isArray(request.choices)
      && request.choices.length <= 10 && request.choices.every(label => typeof label === 'string' && label.trim() && label.length <= 200)
      ? request.choices : []
    const openInTerminal = canUseTerminal && !choices.length && !approval
    const canRefuse = here && request.kind !== 'question' && task.canRefuse !== false && (!request.approval || !!approval)
    return (
      <section key={request.id} className={`task-request remote-review ${request.danger ? 'danger' : ''}`} aria-label={connector ? 'Connector approval' : request.kind === 'question' ? 'The agent asks' : request.kind === 'edit' ? 'The agent wants to change files' : 'The agent wants to run a command'}>
        <div className="approval-host"><Icon name={deviceIcon(device.role)} size={13} />On <bdi>{device.name}</bdi></div>
        <h3 title={connector}>
          {approval ? approvalTitle(request) : connector ? connectorTitle(connector) : request.kind === 'question' ? 'Asks' : request.kind === 'edit' ? 'Wants to change' : 'Wants to run'}
          {request.danger && <span className="task-danger">Dangerous</span>}
        </h3>
        {request.folder && <p className="hint task-request-folder">{request.folder}</p>}
        {request.kind === 'command' && (connector ? (approval && (
          <details className="task-request-arguments" open>
            <summary>Arguments</summary>
            <pre className="task-command" tabIndex={0}>{request.command?.slice(connector.length + 1)}</pre>
          </details>
        )) : <pre className="task-command">{request.command}</pre>)}
        {request.kind === 'edit' && <ul className="task-files">{(request.files ?? []).map(file => <li key={file}>{file}</li>)}</ul>}
        {request.kind === 'question' && <p>{request.question}</p>}
        {choices.length > 0 && (
          <div className="row remote-choices" role="group" aria-label="Listed answers">
            {choices.map((label, choice) => (
              <button key={choice} type="button" className="small" disabled={!canAct || !!busy || answered?.request === request.id} onClick={() => void perform({ what: 'reply-choice', task: task.key, request: request.id, choice })}>
                {busy?.what === 'reply-choice' && busy.request === request.id && busy.choice === choice ? 'Answering…' : label}
              </button>
            ))}
          </div>
        )}
        {request.danger && <p className="task-why">{request.danger}</p>}
        {(canRefuse || openInTerminal) && (
          <div className="row">
            {canRefuse && approval && <button type="button" className="primary small" disabled={!canAct || !!busy} onClick={() => void perform({ what: 'allow-once', task: task.key, request: request.id, token: approval })}>
              {busy?.what === 'allow-once' && busy.token === approval ? 'Approving…' : 'Approve once'}
            </button>}
            {openInTerminal && <button type="button" className="small" disabled={!reachable} onClick={() => setView('terminal')}>
              {request.kind === 'question' ? 'Answer in Terminal' : 'Review in Terminal'}
            </button>}
            {canRefuse && <button className="small" disabled={!canAct || !!busy} onClick={() => void perform(approval
              ? { what: 'refuse-approval', task: task.key, request: request.id, token: approval }
              : { what: 'refuse', task: task.key, request: request.id })}>
              {(busy?.what === 'refuse' && busy.request === request.id) || (busy?.what === 'refuse-approval' && busy.token === approval) ? 'Denying…' : 'Deny'}
            </button>}
          </div>
        )}
        {!choices.length && !approval && !openInTerminal && <p className="hint">{request.kind === 'question' ? `Answer it on ${device.name}.` : `Allow it on ${device.name}.`}</p>}
      </section>
    )
  })
  return (
    <div className="task-panel" {...(!terminal && !review?.row.item.done && canAttach ? fileDrop(attachFiles) : {})}>
      {review ? <ReviewHeader review={review} openAgent={()=>onSection(true)}/> : <>
      <header className="task-header">
        <button className="ghost small tasks-back" onClick={onBack} aria-label="Back to the list">
          <Icon name="back" size={14} />
        </button>
        {/* From the device to it, as for a task here: the device, the folder it works in, then its name. */}
        <div className="task-title">
          <span className="crumb crumb-place remote-host" title={device.name}>
            <span className="project-mark small device-mark" aria-hidden="true"><Icon name={deviceIcon(device.role)} size={13} /></span>
            <span className="crumb-words">{device.name}</span>
          </span>
          <CrumbGap />
          {!task.terminal && task.folder && (
            <>
              <span className="crumb crumb-heading" title={task.folder}><span className="crumb-words">{task.folder}</span></span>
              <CrumbGap />
            </>
          )}
          <h2 title={task.title}>{task.title}</h2>
        </div>
        <div className="task-actions">
          {sessionMenu}
          {handoff && !folderReview && !savedCodex && <button className="small" disabled={!reachable || !!busy || !takeOverToken} onClick={() => {
            if (!takeOverToken) return
            if (handoff.interrupts) setConfirmHandoff(takeOverToken)
            else void perform({ what: 'take-over', task: task.key, token: takeOverToken })
          }}>
            {busy?.what === 'take-over' ? 'Opening…' : handoff.kind === 'saved' ? 'Continue' : 'Take control'}
          </button>}
          {here && running && !canCompose && task.canStop !== false && <button className="small" disabled={!canAct || !!busy} onClick={() => void perform({ what: 'stop', task: task.key })}>
            {busy?.what === 'stop' ? 'Stopping…' : 'Stop'}
          </button>}
          {reachable && here && task.commandsRunning && task.state === 'stopped' && task.canEndCommands !== false && (
            <button className="small" disabled={!canAct || !!busy} onClick={() => void perform({ what: 'end-commands', task: task.key })} title="Stop ended the agent's turn. The command it started is still running.">
              {busy?.what === 'end-commands' ? 'Ending command…' : 'End the running command'}
            </button>
          )}
        </div>
      </header>
      <div className="task-status">
        <TaskStateChip task={task} lastReported={!reachable} />
        <span className="task-agent-name"><AgentMark name={task.agent} /></span>
        {report?.model && <span className="hint status-model">{report.model}</span>}
        {reachable && <TaskBackgroundHints task={task} />}
        {!linked && !task.background && <LinkTask source={{kind:'session',id:remoteKey(device.device,task.key)}} create={false}/>}
        {task.updatedAt > 0 && <span className="hint task-updated" title={new Date(task.updatedAt).toLocaleString()}>Updated {ago(task.updatedAt, now)}</span>}
        {!reachable && <span className="hint remote-connection" role="status">{device.updateRequired ? deviceUpdateInstructions(device.role, desktopProduct) : connected && offline ? 'Offline · showing last update' : 'Reconnecting'}</span>}
        <TaskSessionControls task={task} blocked={!canAct || !!busy} terminal={terminal}
          onYolo={(enabled, token) => perform({ what: 'set-yolo', task: task.key, enabled, token })}
          onView={linked ? onSection : undefined} />
        {report && <SharedUsage usage={report.usage} runner={report.runner ?? task.agent} now={now} />}
      </div>
      </>}
      {review && !reachable && <span className="hint remote-connection" role="status">{device.updateRequired ? deviceUpdateInstructions(device.role, desktopProduct) : connected && offline ? 'Offline · showing last update' : 'Reconnecting'}</span>}

      {!signIn && !terminal && !task.setup && !task.accountChanged && <UpgradeRecovery session={key} issue={upgrade}
        host={{device:device.device,name:device.name,token:device.start?.token}} blocked={!reachable || !!busy}
        plan={offerFor(runner,device.start?.setup?.upgrades)} active={running || task.state === 'waiting'}
        review={canSend && !draft && !quoted && !attached.pictures.length && !visibleSent.length &&
          recover?.text && !recover.attachments?.length && !recover.queued && recover.text.length <= 4000
          ? () => { setDraft(recover.text); replyText.current?.focus() } : undefined} />}
      {terminalHelp && <div className="task-banner" role="note">
        <span>{!reachable ? `Reconnect to ${device.name} to open Terminal.`
          : !task.mine ? `Continue this session on ${device.name} to open Terminal.`
          : device.role === 'server' ? `Check that ${device.name} shares this folder and allows Terminal on this desktop.`
          : `On ${device.name}, open Settings → Devices and allow remote Terminal for this project folder.`}</span>
      </div>}
      {signIn && <div className={showTerminal ? 'task-login-screen' : undefined}>
        <AgentSignIn device={device} runner={runner} />
      </div>}
      {manual && <div className="task-banner signed-out" role="note">
        <span>Codex is signed out on {device.name}. {canUseTerminal
          ? <>In Terminal, choose <b>Sign in with Device Code</b>. Press Esc first if you see a browser link.</>
          : device.start
            ? <>Update Togle on the host to sign in here, or run <code>codex login --device-auth</code> in the host’s Codex environment.</>
            : <>Use the managing desktop with Terminal access, or ask the server owner to sign in.</>}</span>
        {canUseTerminal && !terminal && <button type="button" className="primary small" onClick={() => setView('terminal')}>Open Terminal</button>}
      </div>}
      {previous && !previous.attachments?.length && previous.text && previous.text.length <= 4000 && !terminal &&
        <div className="task-banner" role="status">
          <span>Signed in on {device.name}. Your message hasn’t been resent.</span>
          <button type="button" className="small" onClick={() => {
            setDraft(previous.text)
            setReviewLogin(false)
            replyText.current?.focus()
          }}>Review message</button>
        </div>}
      {connectedAgain && (terminal || !previous) && <div className="task-banner task-login-success" role="status">
        <span>Signed in to {task.agent} on <b>{device.name}</b>.</span>
      </div>}
      {/* A saved session can be opened from either tab. Its confirmation and
          folder review need to stay interactive even while Chat is hidden. */}
      {confirmWorking && <div className="task-banner" role="group" aria-label="Confirm takeover">
        <span>Taking control stops the current turn on {device.name} and reopens the saved conversation in Togle.</span>
        <span className="row">
          <button type="button" className="primary small" disabled={!!busy} onClick={() => {
            setConfirmHandoff(undefined)
            void perform({ what: 'take-over', task: task.key, token: takeOverToken, interrupt: true })
          }}>Stop turn and take control</button>
          <button type="button" className="ghost small" onClick={() => setConfirmHandoff(undefined)}>Cancel</button>
        </span>
      </div>}
      {terminalHistory && !signIn && !(savedCodex && task.accountChanged) && !confirmWorking && !folderReview && <div className="task-banner" role={busy?.what === 'take-over' || codexInUse ? 'status' : 'note'}><span>{busy?.what === 'take-over'
        ? `Opening this conversation on ${device.name}…` : handoff
        ? !reachable ? 'The conversation will be ready to review again when the device reconnects.'
          : !takeOverToken ? 'You can take control after the current turn and its background commands finish.'
            : codexInUse ? `Another Codex session on ${device.name} has this conversation open. Close it there, then try again.`
            : savedCodex ? reviewLogin ? `Signed in on ${device.name}. Open this conversation without resending your message.`
              : 'Open this Codex conversation in Chat and Terminal.'
            : handoff.needsTerminal ? 'Open this conversation with its current Claude settings.'
              : 'Open this conversation to reply and use session controls.'
        : newCodexTask ? `This saved conversation is read-only. You can start a new Codex task on ${device.name}.`
        : `Read-only conversation. Continue this session on ${device.name}.`}</span>
        {savedCodex && takeOverToken && <button type="button" className="primary small" disabled={!!busy}
          onClick={() => void perform({ what: 'take-over', task: task.key, token: takeOverToken })}>
          {busy?.what === 'take-over' ? 'Opening…' : codexInUse ? 'Try again' : 'Continue'}
        </button>}
        {newCodexTask && <button className="small" type="button" onClick={() => {
          void api.openTaskBox({ device: device.device, runner, newTask: true }).catch(caught => setError(errorText(caught)))
        }}>New Codex task</button>}
      </div>}
      {folderReview && <form className="task-banner folder-trust-review" aria-label="Review Claude Code folder trust" onSubmit={event => {
        event.preventDefault()
        if (!reachable || busy) return
        setReviewToken(undefined)
        void perform({ what: 'take-over', task: task.key, token: folderReview })
      }}>
        <FolderTrustReview reviewKey={folderReview} folder={task.folder || 'this conversation'} continuing
          host={{ device: device.device, name: device.name, online: reachable }}
          busy={!!busy} ready={reachable} cancel={() => setReviewToken(undefined)} />
      </form>}
      {task.accountChanged && !signIn && !manual && <div className="task-banner" role="note"><span>{differentLogin
        ? <>{task.agent} is using a different account on {device.name}. Sign back in to the original account to continue this conversation.</>
        : <>Check the original sign-in for {task.agent} on {device.name}.</>}</span></div>}
      {error && !codexInUse && <p className="error" role="alert">{error}</p>}
      <div className={`task-views${showTerminal && signIn ? ' login-only' : ''}`}>
      {openedTerminal.current && !signIn && <div className={`task-view${showTerminal ? '' : ' away'}`} inert={!showTerminal} aria-hidden={!showTerminal}>
        <TerminalView waiting={task.state === 'waiting' && !task.pending.length} taskKey={task.key} title={task.setup ? undefined : task.panes?.mainShell ? 'Shell' : task.agent} remote={device} remoteDevice={device.device} remoteOnline={reachable} canUpload={device.fileActions === true}
          guard={terminalGuard} active={showTerminal} managedCodexLogin={profileAgent(runner) === 'codex' && device.start?.codexBrowserLogin} />
        {showTerminal && remoteRequests && remoteRequests.some(Boolean) && <div className="terminal-requests">{remoteRequests}</div>}
      </div>}
        {terminal && !showTerminal && !linked && !signIn && remoteRequests && remoteRequests.some(Boolean) &&
          <div className="task-view">{remoteRequests}</div>}
      <div className={`task-view${terminal ? ' away' : ''}`} inert={terminal} aria-hidden={terminal}>
      {task.setup ? <TaskSetupNotice key={task.setup} issue={task.setup} agent={task.agent} device={device.name}
        request={withSent.findLast(entry => entry.kind === 'you')?.text}
        onTerminal={canUseTerminal && reachable ? () => setView('terminal') : undefined} />
        : failure && !upgrade && !(signIn && (codexFailure || task.signedOut)) && !manual && !differentLogin && <p className="error" role="alert">{failure}</p>}
      {reachable && device.canAct === false && !terminalHistory && <div className="task-banner" role="note"><span>Remote actions are off on {device.name}.</span></div>}
      {!terminalHistory && task.terminal && <div className="task-banner" role="note"><span>This task runs in a terminal on {device.name}. It is watched from here and answered only there.</span></div>}
      {!terminalHistory && !task.mine && !task.terminal && !signIn && <div className="task-banner" role="note"><span>Togle doesn’t run this task on {device.name}, so it is answered there.</span></div>}

      <SharedConversation review={review} device={device.device} task={task.key} taskKey={key} entries={displayed} agent={task.agent}
        progress={report?.progress}
        state={task.turnOver ? 'idle' : task.state} active={reachable && !terminal} sending={sending} online={canRead}
        hasEarlier={!!report?.history?.earlier} onEarlier={loadEarlier}
        status={clockProblem || report === null ? <p className="hint" role="status">{clockProblem ?? 'Conversation unavailable.'} <button type="button" className="link" onClick={retry}>Try again</button></p>
          : canRead && report === undefined ? <WaitLine waiting words="Reading the conversation…" label="Reading the conversation" />
          : report && !running && !withSent.length && !signIn && !terminalHistory && !task.accountChanged ? <p className="hint">Nothing yet.</p> : undefined}
        onQuote={canCompose && !terminal ? text => { setQuoted(cleanQuote(text).slice(0, 500)); replyText.current?.focus() } : undefined}
        dock={review?.row.item.done ? undefined : terminalDecision || answered || (reachable && task.pending.length) || canCompose || queued?.length ? <>
      {terminalDecision && <div className="task-banner signed-out terminal-decision" role="status">
        <span>{terminalDecisionText(task.agent, task.waitingFor, !review && task.yolo?.enabled)}{!canUseTerminal && ` Continue on ${device.name} or enable Terminal access there.`}</span>
        {canUseTerminal && <button type="button" className="primary small" onClick={() => setView('terminal')}>Open agent</button>}
      </div>}
      {answered && (!task.pending.length || task.pending.some(item => item.id === answered.request && item.approval === answered.approval)) &&
        <p className="hint remote-answer" role="status">
          {answered.choice ? approvalConfirmation(answered.choice, device.name) : `Answer sent to ${device.name}.`}
        </p>}
      {!terminal && remoteRequests}
      {!!queued?.length && <ReplyQueue replies={queued} waiting={() => `Queued for ${device.name}`} problem={setError} />}
      {shared && confirmation && <p className="hint remote-answer" role="status">
        {confirmation.delivery === 'queued' ? `Reply queued on ${device.name}.` : `Queued reply sent to ${device.name}.`}
      </p>}
      {canCompose && (
        <div className="task-reply-place">
          {visibleSent.some(message => message.receipt === 'queued') && <p className="hint remote-answer" role="status">Message queued on {device.name}.</p>}
          {queueBeforeSend && attached.pictures.length > 0 && <p className="hint remote-answer">
            {reachable ? 'Attachments can be sent after the queued replies.' : 'Attachments can be sent when the device reconnects.'}
          </p>}
          {quoted && <QuoteBar quote={quoted} onRemove={() => { setQuoted(null); replyText.current?.focus() }} />}
          <PictureChips pictures={attached.pictures} onRemove={attached.remove} />
          <form className="task-reply" onSubmit={event => { event.preventDefault(); send() }}>
            <div className="reply-row">
              {canAttach && <AttachButton onFiles={attachFiles} />}
              <textarea
                ref={replyText}
                rows={1}
                value={draft}
                maxLength={4_000}
                placeholder="Reply to task"
                aria-label="Reply to the agent"
                onChange={event => setDraft(event.target.value)}
                onPaste={canAttach ? event => { void attached.paste(event, setDraft)?.then(problem => setError(problem ?? '')) } : undefined}
                onKeyDown={event => {
                  if (event.nativeEvent.isComposing || event.keyCode === 229) return
                  if (event.key === 'Enter' && !event.shiftKey) {
                    event.preventDefault()
                    send()
                  } else if (event.key === 'Escape' && quoted) {
                    event.preventDefault()
                    event.stopPropagation()
                    setQuoted(null)
                  }
                }}
              />
              {review && !draft && !terminal && <ReplyMic field={replyText} shortcut={talkKey}/>}
              {running && !hasReply && task.canStop !== false ? (
                <button type="button" className="reply-send stop" disabled={!canAct || !!busy} aria-label={busy?.what === 'stop' ? 'Stopping' : 'Stop'} onClick={() => void perform({ what: 'stop', task: task.key })}>
                  {busy?.what === 'stop' ? <i className="row-spin" /> : <Icon name="stop" size={12} />}
                </button>
              ) : (
                <button className={queueBeforeSend ? 'reply-send primary queue-reply' : hasReply ? 'reply-send primary' : 'reply-send'}
                  disabled={queueing || (queueBeforeSend ? !canQueue : !canSend || !hasReply)} aria-label={queueBeforeSend ? 'Queue reply' : 'Send'}>
                  {!queueBeforeSend ? <Icon name="arrowUp" size={17} /> : queueing ? 'Saving…' : 'Queue'}
                </button>
              )}
            </div>
          </form>
        </div>
      )}
      </> : undefined} />
      </div>
      </div>
      {appRequest?.appSignIn && <ConnectorSignIn key={appRequest.id} url={appRequest.appSignIn} yolo={!review && task.yolo?.enabled}
        disabled={!canAct || !!busy || answered?.request === appRequest.id}
        choose={choice => void perform({ what: 'reply-choice', task: task.key, request: appRequest.id, choice })} />}
    </div>
  )
}
