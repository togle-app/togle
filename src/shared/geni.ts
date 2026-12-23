import { teamSkills, type TeamAgent, type TeamSave } from './geni-team'
import type { AgentProfile, ProfileAgent } from './agent-account'
import type { AgentLogin } from './agent-account'
/** Public, serializable Geni contract. No provider credentials, device capabilities
 * such as approval tokens, or live meeting material travel in a workspace snapshot. */
import type { RunnerUsage, UsageWindow } from './runner-usage'
import type { TaskState } from './runner'
import type { TodoItem, TodoRef } from './todo'

export type GeniMode = 'agents' | 'meeting'
export type GeniRequestItem = {
  id: string
  kind: 'question' | 'command' | 'edit'
  text: string
  folder?: string
  danger?: string
  choices?: string[]
  canAnswer?: boolean
  canDecide?: boolean
  canRefuse?: boolean
}
export interface GeniSession {
  accountChanged?: boolean
  origin?: string
  profile?: string
  /** Same stable key as Tasks. Remote keys use remoteTaskKey. */
  id: string
  key: string
  device: string
  host: string
  runner: string
  agent: string
  project: string
  title: string
  state: TaskState | 'watching'
  online: boolean
  status: string
  line: string
  at: number
  version: string
  requests: GeniRequestItem[]
  read: boolean
  send: boolean
  files?: boolean
  stop: boolean
  terminal?: true
  yolo?: { enabled: boolean; change: boolean; until?: number }
  /** Opaque, device-specific project and exact current instruction identities. */
  projectId?: string
  instructionId?: string
  progress?: boolean
  fresh?: boolean
  queue?: number
  /** During inbox work only a structured decision summary can enter Geni. */
  inbox?: true
}
export interface GeniEvidence {
  id: string
  version: string
  at: number
  text: string
  kind: 'agent' | 'user' | 'status'
}
export type GeniTarget = { id: string; version: string }
export type GeniDecision = GeniTarget & (
  | { action: 'send'; text: string; quote?: string; goalId?: string }
  | { action: 'reply'; request: string; text: string }
  | { action: 'choose'; request: string; choice: number }
  | { action: 'decide'; request: string; allow: boolean }
  | { action: 'stop'; keep?: GeniTarget }
  | { action: 'yolo'; enabled: boolean }
)
export type GeniTodo = { action: 'add'; text: string } |
  { action: 'done'; ref: TodoRef; done: boolean } |
  { action: 'edit'; ref: TodoRef; text: string } |
  { action: 'remove'; ref: TodoRef } |
  { action: 'link'; ref: TodoRef; task: string | null }

export interface GeniWorker {
  /** Opaque grant target for an exact, verified device profile and scope. */
  meetingKey?: string
  teamOnly?: boolean
  login?: AgentLogin
  profile?: string
  /** A label is for display. Identical labels do not establish identity. */
  pool?: string
  usageId?: string
  /** User-declared shared usage across independent device sign-ins. */
  sharedUsage?: string
  accountChanged?: boolean
  confirmed?: boolean
  id: string
  device: string
  host: string
  runner: string
  name: string
  online: boolean
  /** Whether the host offers a normal start in the current scope. */
  start: boolean
  folder?: string
  /** Stable fingerprint of the reviewed worker, grants and folder. */
  scope?: string
  root?: string
  /** Set by the owner, never inferred from two similar percentages. */
  account?: string
  usage?: RunnerUsage
  windows: UsageWindow[]
  busy: number
  measuredAt?: number
  auto: boolean
  mailbox: boolean
  project?: string
  /** Opaque identity of an explicitly approved cross-device project. */
  projectId?: string
}
export interface WorkerPolicy {
  teamOnly?: boolean
  manager?: string
  login?: string
  pool?: string
  id: string
  root?: string
  folder: string
  account?: string
  auto: boolean
  mailbox: boolean
  project?: string
}
export type GeniJobKind = 'release' | 'inbox' | 'custom'
export type GeniCall = {
  team?: Pick<TeamAgent, 'id' | 'role'>
  kind: GeniJobKind
  /** A fixed worker, or a choice from the exact reviewed set for a release check. */
  target: string
  candidates?: string[]
  scopes?: Record<string, string>
  sourceVersions?: Record<string, string>
  folder?: string
  instructions?: string
  sources: string[]
  /** Re-evaluate the local-time weekday schedule one date at a time across DST. */
  timing: 'now' | 'once' | 'weekdays' | 'daily'
  when?: number
  event?: string
}
export type GeniJob = {
  editable?: boolean
  misses?: number
  id: string
  version: number
  call: GeniCall
  due: number
  paused: boolean
  finished?: boolean
  last?: { at: number; status: 'skipped' | 'reused' | 'started' | 'pending'; detail: string; run?: string }
}
export type GeniFinding = { thread?: string; title: string; next: string; due?: string; sender?: string; source?: string; related?: string; draft?: string; urgent?: boolean }
export interface GeniRun {
  discussion?: { thread?: string }
  teamId?: string
  reviewedService?: boolean
  id: string
  kind: GeniJobKind
  title: string
  worker: string
  agent: string
  host: string
  at: number
  /** Sending is durably recorded before crossing the process or device boundary. */
  status: 'sending' | 'working' | 'waiting' | 'done' | 'stopped' | 'failed' | 'unknown'
  session?: string
  job?: string
  sources: string[]
  result?: string
  findings?: GeniFinding[]
  seen?: boolean
  stale?: boolean
}
export type GeniSkill = { id: string; version: number; name: string; key: string; instructions: string }
export type GeniCalendar = 'google' | 'outlook'
export type AgentCalendarId = `agent-${string}`
export type CalendarSource = GeniCalendar | AgentCalendarId
export const isAgentCalendar = (id: unknown): id is AgentCalendarId =>
  typeof id === 'string' && /^agent-[a-f0-9]{24}$/.test(id)
export type AgentCalendarInfo = {
  worker: string
  checking: boolean
  automatic: boolean
  canSchedule: boolean
  profileVerified: boolean
  through?: number
}
export type GeniCalendarInfo = { id: CalendarSource; agent?: AgentCalendarInfo; connected: boolean; configured: boolean; account?: string; verified?: boolean; hidden?: boolean; access?: { revision: string; profiles: string[] }; syncedAt?: number; error?: string }
export type GeniEventDraft = {
  title: string
  start?: number
  minutes: number
  guests: string[]
  calendar: 'local' | CalendarSource
}
export type GeniEvent = GeniEventDraft & {
  /** A saved preparation conversation in the current account. */
  hasChat?: boolean
  id: string
  version: number
  sources: string[]
  /** Inbox report references are independent of the CLI session limit. */
  reports?: string[]
  /** Only the capturing desktop receives the last live selection. */
  callSelection?: GeniTarget[]
  approved?: GeniTarget[]
  brief?: { text: string; at: number; stale: boolean }
  recap?: { text: string; at: number }
  prepared?: boolean
  cancelled?: boolean
  readOnly?: boolean
  /** A local Quick notes entry follows the recording's lifetime until a recap is shared. */
  quick?: true
  /** External event links and provider-side revision tokens are retained on the host. */
  past?: boolean
  /** A phone can offer shared preparation without receiving the desktop call ID. */
  live?: true
  call?: string
  endedAt?: number
}
export type GeniActivity = { id: string; at: number; label: string; detail: string; session?: string; run?: string; event?: string }
export type GeniInsight = {
  id: string
  kind: 'duplicate' | 'blocked' | 'failure' | 'waiting' | 'question' | 'result' | 'schedule' | 'capacity' | 'overlap' | 'meeting' | 'suggestion'
  title: string
  detail: string
  sources: string[]
  priority: number
  run?: string
  job?: string
  event?: string
  /** An optional next step, never an executed action. */
  proposal?: GeniProposal
}
/** Only descriptive metadata is shared. Never include a prompt, tool arguments or meeting content. */
export type GeniWorkKind = 'updates' | 'local' | 'analysis' | 'chat' | 'prep' | 'reply' | 'recap' | 'compare' | 'vision' | 'suggestion'
/** Short-lived descriptions of authorized reads. Never include tool arguments or worker messages. */
export type GeniStage = 'sessions' | 'usage' | 'meetings' | 'tasks' | 'settings' | 'calls'
export type GeniWork = {
  kind: GeniWorkKind
  at: number
  model?: string
  connection?: string
  stage?: GeniStage
  planning?: boolean
  /** Live session scope only. Excludes prompts, task titles and sign-in information. */
  scope?: string
}
export interface GeniPresence {
  active: GeniWork[]
  latest?: GeniWork & { ended: number; outcome: 'completed' | 'stopped' | 'failed' }
  suggestions: 'off' | 'ready' | 'limited' | 'unavailable' | 'quiet'
  lastCheck?: number
}

export interface GeniRoute {
  name: string
  /** Model selected for this job. Older desktops may only report a connection. */
  model?: string
  available: boolean
  windows: UsageWindow[]
  saving?: boolean
  limitedUntil?: number
}

export interface GeniConnection extends GeniRoute {
  /** A previously usable ChatGPT session was rejected during renewal. */
  expired?: true
  /** Set only when the host supports a separate selection for Geni. */
  chatModel?: string | null
  tools: boolean
  /** Jobs which use a different model or connection from the main chat. */
  routes?: Partial<Record<'background' | 'quick' | 'vision', GeniRoute>>
  /** Budget of requests billed to Geni for the current local day, when reported. */
  tokens: { input: number; cached: number; output: number; requests: number }
}
export interface GeniBadge { status: 'online' | 'paused' | 'offline'; count: number }

export interface GeniGoal {
  id: string
  title: string
  sources: string[]
  missing: number
}

export type CheckFrequency = 'hourly' | 'daily' | 'off'
export interface GeniChecks {
  frequency: CheckFrequency
  version: number
  next?: number
  at?: number
  note?: string
  queued: number[]
  worker?: string
}
export interface GeniSnapshot {
  /** Opaque to the renderer and valid only for this running desktop. */
  draftScope?: string
  work?: import('./work').WorkView
  team?: TeamAgent[]
  checks?: GeniChecks
  /** Older hosts omit this. A host with no active goal returns null. */
  goal?: GeniGoal | null
  assistant?: string
  presence?: GeniPresence
  memory?: import('./geni-memory').GeniMemory
  spaces?: import('./geni-space').SpaceLabel[]
  setup?: import('./geni-space').SpaceSetup
  revision: number
  /** Opaque for this host and sign-in. Binds passive reads during account switches. */
  context?: string
  historyVersion?: string
  /** Unread in this workspace. Older hosts only provide the underlying insights. */
  notices?: { count: number; version: string }
  now: number
  zone: string
  host: string
  paused: boolean
  pausedAt?: number
  catchUp?: { from: number; to: number }
  enabled: boolean
  proactive: boolean
  reserve: number
  /** Changes on connection or permission changes, including pause and resume. */
  epoch: string
  connection: GeniConnection
  sessions: GeniSession[]
  workers: GeniWorker[]
  insights: GeniInsight[]
  activity: GeniActivity[]
  schedules: GeniJob[]
  runs: GeniRun[]
  reused: number
  events: GeniEvent[]
  calendars: GeniCalendarInfo[]
  localHidden?: boolean
  skills: GeniSkill[]
  todos: TodoItem[]
  /** Only the desktop owner receives the grant editor. */
  profiles?: readonly AgentProfile[]
  phones?: { id: string; name: string; allowed: boolean; eligible: boolean }[]
  note?: string
}

export type GeniProposal =
  | { kind: 'session'; decision: GeniDecision }
  | { kind: 'call'; call: GeniCall }
  | { kind: 'todo'; change: GeniTodo }
  | { kind: 'meeting'; draft: GeniEventDraft; id?: string; version?: number }
  | { kind: 'open'; id: string }
  | { kind: 'native'; operation: string; fields: Record<string, string | number | boolean> }

export interface GeniMessage {
  /** Labels from the active local conversation. Never persisted or supplied by a model. */
  quickReplies?: string[]
  /** Only the adjacent unanswered local question can confirm an operation. */
  confirmSchedule?: 'Schedule' | 'Save changes' | 'Remove'
  openWork?: string
  /** Opaque, owner-reviewed evidence scope used to isolate meeting history. */
  calendar?: import('./calendar').CalendarAnswer
  meetingScope?: string
  phase?: 'live' | 'after'
  /** An agent answer is private until the owner explicitly includes it for this call. */
  checked?: GeniTarget
  /** An explicit navigation request to an existing background agent. */
  inbox?: string
  ui?: import('./geni-navigation').GeniUICommand
  serviceRun?: string
  place?: import('./geni-navigation').GeniPlace
  goalId?: string
  /** The speaker and route at the time of this answer, even after settings change. */
  author?: string
  work?: GeniWork
  id: string
  at: number
  role: 'user' | 'assistant'
  text: string
  sources?: string[]
  proposals?: GeniProposal[]
  /** Only the latest agent report follows new evidence in the UI.
   * Keep the saved response unchanged as the record of what the user saw. */
  progress?: { query: string; session?: string; total: number; rows: { version: string; text: string }[] }
  epoch?: string
}
export interface GeniPrompt {
  /** Exact call-scoped selection. An empty list is transcript-only. */
  selected?: GeniTarget[]
  checkAgent?: GeniTarget
  acceptedChecks?: string[]
  /** Explicit preparation refresh. */
  brief?: boolean
  answerTo?: string
  /** The current local question that offered this exact reply. */
  choiceOf?: string
  screen?: import('./geni-navigation').GeniPlace | 'chat'
  id: string
  text: string
  mode: GeniMode
  /** Meeting preparation is keyed separately from agent chat and the live call. */
  event?: string
  session?: string
  skill?: string
  /** Desktop-only. The main process validates the active call before reading context. */
  live?: string
  /** A saved desktop meeting, with a different conversation from preparation and live help. */
  after?: string
  /** Additional sessions selected on this desktop for the call or its follow-up. */
  additional?: string[]
  /** Private questions live only in the current window, never in synced history. */
  context?: Pick<GeniMessage, 'role' | 'text'>[]
  intent?: 'reply' | 'recap' | 'impact' | 'draft' | 'updates' | 'goal'
  goalId?: string
  /** Reference to one user-reviewed image held in memory in the main process. */
  image?: string
  /** A final, remote speaker turn selected for automatic private help. */
  turn?: string
}
export type GeniCommand =
  | import('./work').WorkChange
  | { op: 'team-run'; id: string }
  | { op: 'todo-checks'; version: number; frequency: CheckFrequency; batch?: { worker: string; scope: string; items: TodoRef[] } }
  | { op: 'model'; model: string | null; previous: string | null }
  | { op: 'goal'; previous?: string; title?: string; sources: GeniTarget[] }
  | { op: 'assistant-name'; name: string }
  | import('./geni-memory').MemoryChange
  | { op: 'space-switch'; id: string }
  | { op: 'reschedule'; id: string; version: number; call: GeniCall }
  | { op: 'pause'; paused: boolean }
  | { op: 'catch-up' }
  | { op: 'reserve'; percent: number }
  | { op: 'dismiss'; id: string }
  | { op: 'seen'; id: string }
  | { op: 'read-notices'; version: string }
  | { op: 'session'; decision: GeniDecision }
  | { op: 'answers'; decisions: GeniDecision[] }
  | { op: 'todo'; change: GeniTodo }
  | { op: 'call'; call: GeniCall }
  | { op: 'schedule'; id: string; version: number; action: 'pause' | 'resume' | 'remove' }
  | { op: 'save-skill'; id?: string; version?: number; name: string; key: string; instructions: string }
  | { op: 'delete-skill'; id: string; version: number }
  | { op: 'save-event'; id?: string; version?: number; draft: GeniEventDraft; notifyGuests?: true }
  | { op: 'cancel-event'; id: string; version: number; notifyGuests?: true }
  | { op: 'sources'; id: string; version: number; ids: string[]; reports?: string[]; reviewed?: GeniTarget[] }
  | { op: 'calendar-visibility'; calendar: GeniEventDraft['calendar']; hidden: boolean }
  | { op: 'clear'; event?: string; mode?: GeniMode }
  | { op: 'cancel'; id: string }
  | { op: 'sync'; calendar: CalendarSource }

export type GeniDesktopCommand =
  | { op: 'assignment'; action: 'focus' | 'close' }
  | { op: 'create-folder'; device: string; workspace: string; parent: string; name: string }

export type GeniOwnerCommand =
  | TeamSave
  | { op: 'team-remove'; id: string }
  | { op: 'team-schedule'; id: string; when: number; edit?: { id: string; version: number } }
  | GeniDesktopCommand
  | import('./geni-space').SpaceChange
  | { op: 'enable-live'; call: string }
  | { op: 'disable-live'; call: string }
  | { op: 'meeting-setup'; call: string; replies: boolean; screen?: string }
  | { op: 'profile-add'; agent: ProfileAgent; name: string; directory?: string }
  | { op: 'profile-remove' | 'profile-signin'; id: string }
  | { op: 'enable'; enabled: boolean }
  | { op: 'proactive'; enabled: boolean }
  | { op: 'allow-phone'; id: string; allowed: boolean }
  | { op: 'worker'; worker: WorkerPolicy }
  | { op: 'meeting-recap'; id: string; version: number; call: string; text: string; followUps: string[] }
  | { op: 'calendar-agent'; action: 'connect'; worker: string; scope: string }
  | { op: 'calendar-agent'; action: 'disconnect' | 'manual' | 'automatic'; calendar: AgentCalendarId }
  | { op: 'calendar-access'; calendar: CalendarSource; revision: string; profiles: string[] }
  | { op: 'calendar'; calendar: GeniCalendar; action: 'connect' | 'disconnect' | 'cancel'; clientId?: string; clientSecret?: string }

export type GeniWrite = { id: string; epoch: string; change: GeniCommand | GeniOwnerCommand }
export type GeniResult = { message: string; id?: string; session?: string; reused?: boolean; failed?: string[] }
export type GeniRead =
  | ({ op: 'discussion'; context: string } & import('./work').InboxTarget)
  | { op: 'models'; epoch: string }
  | { op: 'snapshot'; refresh?: boolean }
  | { op: 'updates'; context?: string; ids?: string[] }
  | { op: 'history'; context?: string; event?: string; mode?: GeniMode; call?: string }
export type GeniQuery = GeniRead | { op: 'ask'; prompt: GeniPrompt; epoch: string } | { op: 'change'; request: GeniWrite }
export type GeniResponse =
  | { op: 'discussion'; data: import('./work').DiscussionTurn[] }
  | { op: 'models'; data: { id: string; label: string; tools: boolean }[] }
  | { op: 'snapshot'; data: GeniSnapshot }
  | { op: 'history'; data: GeniMessage[] }
  | { op: 'updates'; data: GeniEvidence[] }
  | { op: 'ask'; data: GeniMessage }
  | { op: 'change'; data: GeniResult }

export const GENI_LOCAL = 'local'
export const GENI_RESERVES = [5, 10, 20, 30] as const
export const GENI_CALL_KINDS = { release: 'Release readiness', inbox: 'Company inbox', custom: 'Custom task' } as const
export const GENI_CALENDARS = { local: 'Togle', google: 'Google Calendar', outlook: 'Outlook Calendar' } as const
export const calendarName = (id: GeniEventDraft['calendar']) => isAgentCalendar(id) ? 'Agent calendar' : GENI_CALENDARS[id]
export const GENI_WEEKDAYS = [1, 2, 3, 4, 5]
export const GENI_YOLO_MS = 10 * 60_000
export const GENI_SOURCE_LIMIT = 12
export const GENI_TEXT_LIMIT = 4000
export const GENI_SKILL_LIMIT = 60

export function geniRequestId(): string {
  // Both Electron and the mobile entry point provide crypto.getRandomValues.
  const random = (globalThis as unknown as { crypto: { getRandomValues(bytes: Uint8Array): Uint8Array } }).crypto
  const bytes = random.getRandomValues(new Uint8Array(16))
  return Array.from(bytes, byte => byte.toString(16).padStart(2, '0')).join('')
}
export const geniTarget = ({ id, version }: GeniSession): GeniTarget => ({ id, version })
export const geniWorkerId = (device: string, runner: string): string => device + '/' + runner
export const geniTaskName = (s: GeniSession): string => s.agent + ' · ' + s.host
export const geniWorkerName = (w: GeniWorker): string => w.name + ' · ' + w.host
export const geniJobTitle = (call: GeniCall): string =>
  call.team ? teamSkills[call.team.role].name + ' review' :
  call.kind === 'custom' ? call.instructions?.trim().split('\n')[0].slice(0, 100) || GENI_CALL_KINDS.custom : GENI_CALL_KINDS[call.kind]
export const geniError = (error: unknown): string =>
  (error instanceof Error ? error.message : String(error)).replace(/^Error invoking remote method '[^']+': (Error: )?/, '').slice(0, 600)
export const geniShort = (text: string, size = 150): string => {
  const compact = text.trim().replace(/\s+/g, ' ')
  return compact.length > size ? compact.slice(0, size - 1) + '…' : compact
}
export function geniDate(at: number, zone?: string): string {
  return new Date(at).toLocaleString(undefined, { timeZone: zone, weekday: 'short', day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' })
}
