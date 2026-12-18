import type { AgentLogin } from './agent-account'
// Reach in Togle's window: this device among the person's devices, adding one by its code, and the tasks on the others.
// Reach is part of Togle Studio and stays out of every release until an outside review has tried to break it.
import type { Connection, DeviceKind } from './courier-protocol'
import type { PhoneDelivery } from './phone-report'
import type { AgentSetupIssue, BackgroundShell, TaskState } from './runner'
import type { TodoRef } from './todo'
import type { FileOffer } from './remote-attachments'
import type { BackgroundWait } from './session-status'
import type { HostUpdateStatus } from './updates'

export type PhoneAccessLevel = 'view' | 'control' | 'chat'
export type HostPhoneAccess = { device: string; access: PhoneAccessLevel; terminal?: boolean }

export function isPhoneAccessLevel(value: unknown): value is PhoneAccessLevel {
  return value === 'view' || value === 'control' || value === 'chat'
}

/** A device of the person's, as Togle's settings list it. */
export interface ReachDevice {
  device: string
  name: string
  role: DeviceKind
  /** This device. */
  me: boolean
  online: boolean
  /** This paired device needs a build that supports fresh connection keys. */
  updateRequired?: boolean
  /** It is connected without ML-KEM in its encryption, because its Togle is older than that. */
  olderEncryption?: boolean
  /** The Linux host's own build and its signed update offer. */
  update?: HostUpdateStatus
  /** Phone access on this host, available locally and to its authorized managing computer. */
  phoneAccess?: HostPhoneAccess[]
  /** Whether this managing computer shows approval notifications for the paired host. */
  notifications?: boolean
  /** Whether this device can act when remote control is enabled on the host. */
  remoteControl?: boolean
  /** Whether this host permits Chat replies from the paired device when remote control is enabled. */
  chatReplies?: boolean
  /** Whether this host shares provider totals and limits with this phone. */
  agentUsage?: boolean
  /** A phone may type to agents and start tasks (set when it was added). */
  starts?: boolean
  /** On the managing computer: the devices added from this one with its access. Removing it removes them too. */
  alsoRemoves?: string[]
}

/** A request on another device's task, as that device shares it: the command always whole. */
export interface RemoteRequest {
  id: string
  /** Public app page only. The host consumes a single live choice. */
  appSignIn?: string
  kind: 'command' | 'edit' | 'question'
  command?: string
  /** The connector tool's name. If approval is offered, command also includes the exact arguments. */
  connector?: string
  files?: string[]
  /** Where the command runs or the change applies, when offered for remote approval. */
  folder?: string
  /** Binds the decision to the request shared with this device. */
  approval?: string
  /** A question's words, with text that looks like a key or a password hidden. */
  question?: string
  /** The listed answers to a live Codex question this device may answer. */
  choices?: string[]
  /** Why the command looks dangerous, in plain words. */
  danger?: string
}

/** A task on another device: the least this device needs to see it and answer it. */
export interface RemoteTask {
  background?: true
  origin?: string
  accountChanged?: boolean
  key: string
  title: string
  agent: string
  /** The folder's own name ("infra"), not its whole path. */
  folder: string
  state: TaskState
  setup?: AgentSetupIssue
  signedOut?: true
  /** What it is doing or waiting for, in one line, with text that looks like a key or a password hidden. */
  line: string
  pending: RemoteRequest[]
  /** What a managed agent needs answered in its own terminal. */
  waitingFor?: string
  /** Background work reported by the host, with labels safe to show on another device. */
  monitors?: Pick<BackgroundShell, 'label'>[]
  shells?: Pick<BackgroundShell, 'label'>[]
  /** A background wait shared with phones, which only need counts. */
  waitingOn?: BackgroundWait
  /** The conversation can accept the next message while its background work continues. */
  turnOver?: boolean
  /** Togle runs it there, so it can be refused and stopped from here. */
  mine: boolean
  /** It runs in a terminal there: it is watched from here and answered only there. */
  terminal?: boolean
  /** A command may still run after Stop, so a second press is offered. */
  commandsRunning: boolean
  /** The host shares read-only conversation history for this observed session. */
  canRead?: boolean
  handoff?: SessionHandoff
  /** Older desktops can confirm a handoff of an idle terminal process. */
  takeOverToken?: string
  /** This desktop can open the live terminal of the session. */
  remoteTerminal?: boolean
  /** Additional independently granted agent screens on this desktop host. */
  terminalPanes?: true
  /** Project shells on this session. Absent on older or watch-only hosts. */
  panes?: { token: string; keys: string[]; mainShell?: true }
  /** For desktops with full history and Terminal access to this exact shared root. */
  work?: { instruction: string; progress: boolean }
  /** The host’s session mode. A token is present for desktops allowed to change it. */
  yolo?: { enabled: boolean; token?: string; timed?: true }
  /** The recipient can send text to, or stop, this managed session. */
  canSend?: boolean
  canStop?: boolean
  canRefuse?: false
  canEndCommands?: false
  updatedAt: number
}

export type SessionHandoff = {
  kind: 'terminal' | 'background' | 'saved'
  interrupts?: true
  /** Reopening a registered background job uses the agent's saved options. */
  needsTerminal?: true
  /** The desktop can open Claude's folder approval if resuming this saved session needs it. */
  reviewClaudeFolder?: true
  /** Present when the session can be handed off now. */
  token?: string
}

type ChatSession = Pick<RemoteTask, 'state' | 'mine' | 'waitingOn'> & { pending: readonly unknown[]; commandsRunning?: boolean }

/** A delayed offer cannot make a live session, question, or running command safe to reopen. */
export function canReopenChat(task: ChatSession): boolean {
  return !task.mine && !task.pending.length && !task.commandsRunning && !task.waitingOn &&
    (task.state === 'idle' || task.state === 'stopped' || task.state === 'failed')
}

/** A Chat-only handoff reopens saved history with standard permissions. It cannot take a live terminal. */
export function chatContinueToken(value: unknown): string | undefined {
  if (!value || typeof value !== 'object') return
  const { kind, token, needsTerminal, interrupts, reviewClaudeFolder } = value as Partial<SessionHandoff>
  if (kind === 'saved' && needsTerminal === undefined && interrupts === undefined && reviewClaudeFolder === undefined &&
      typeof token === 'string' && /^[A-Za-z0-9_-]{43}$/.test(token)) return token
}

/** The main process and the window must agree which offers a desktop may use. */
export function desktopHandoff(host: Pick<DeviceTasks, 'role' | 'canAct'>, task: RemoteTask): SessionHandoff | undefined {
  if (host.canAct !== true || task.mine) return
  if (host.role === 'server') return task.handoff ?? (task.takeOverToken ? { kind: 'terminal', token: task.takeOverToken } : undefined)
  if (host.role !== 'computer' || !task.canRead || !canReopenChat(task)) return
  const token = chatContinueToken(task.handoff)
  if (token) return { kind: 'saved', token }
}

/** One device's tasks, as it last shared them. */
export interface RemoteStartOffer {
  token: string
  /** Stable identity across reconnects. A different root requires a new review. */
  workspace?: string
  folder: string
  agents: { runner: string; name: string; login?: AgentLogin; profile?: string }[]
  browseFolders?: true
  createFolders?: true
  reviewClaudeFolder?: true
  /** Only a server's managing desktop with Terminal access can initiate this flow. */
  codexDeviceLogin?: true
  codexBrowserLogin?: true
  codexLoginResult?: import('./codex-login').CodexLoginResult
  setup?: import('./agent-setup').AgentSetupOffer
  startReceipts?: true
}

/** A page of directories directly inside a shared-folder-relative path. */
export interface RemoteFolders {
  path: string
  names: string[]
  next?: number
}

export const remoteFolderName = (value: unknown): value is string => typeof value === 'string' &&
  value.length > 0 && value.length <= 255 && value !== '.' && value !== '..' && !/[\\/\x00-\x1f\x7f]/.test(value)
export const remoteFolderPath = (value: unknown): value is string => typeof value === 'string' &&
  value.length <= 2_000 && (value === '' || value.split('/').every(remoteFolderName))

export function remoteChildFolder(parent: unknown, name: unknown): string | undefined {
  if (!remoteFolderPath(parent) || !remoteFolderName(name) || !name.trim()) return
  const folder = parent ? `${parent}/${name}` : name
  if (remoteFolderPath(folder)) return folder
}

export interface RemoteTaskGroup {
  id: string
  name: string
  kind: 'made' | 'project' | 'everyday' | 'scheduled'
  tasks: string[]
  /** Display name of a folder eligible for starting a task in this group. */
  startIn?: string
  startFolder?: string
  where?: string
}

export type RemoteGroupChange = { kind: 'make'; id: string; name: string } |
  { kind: 'rename'; group: string; name: string } |
  { kind: 'place'; task: string; group: string } |
  { kind: 'remove'; group: string }

export type RemoteAssignment = { device: string; id: string; prompt: string; context?: { todo?: TodoRef; remoteCall?: string } } & (
  { kind: 'existing'; task: string } | { kind: 'new'; runner: string; token: string; expectedLogin?: string; group?: string; folder?: string }
)

export type RemoteStartCheck = Pick<RemoteAssignment, 'device' | 'id' | 'context'> & { kind: 'check-start' }
export type RemoteAssignmentResult = { todoProblem?: string; startPending?: true }

export const remoteTaskKey = (device: string, task: string): string => `remote:${device}:${task}`

export interface DeviceTasks {
  device: string
  name: string
  role: DeviceKind
  online: boolean
  updateRequired?: boolean
  /** Whether the host accepts remote actions. Earlier hosts may omit this. */
  canAct?: boolean
  /** An opted-in host can send recent phone session activity and usage on request. */
  phoneReports?: boolean
  phoneAccess?: HostPhoneAccess[]
  /** This phone's access when the host lets the managing computer change it. */
  phoneAccessViaManager?: PhoneAccessLevel
  /** The host can refresh the phone's recent Chat page by cursor. */
  phoneChatChanges?: true
  /** The host can send updates for an open Chat between reads. */
  chatFollow?: true
  /** An opted-in host shares recent conversations with paired computers. */
  desktopReports?: boolean
  /** A desktop sharing its full session list can supply earlier rows on request. */
  sessionCatalog?: import('./session-pages').SessionCatalog
  attachments?: boolean
  fileActions?: boolean
  /** Whether this host shares provider-wide usage with this reader. */
  agentUsage?: boolean
  /** New work starts in the host's shared project, with a host-installed agent. */
  start?: RemoteStartOffer
  groups?: RemoteTaskGroup[]
  tasks: RemoteTask[]
  /** When the host shared its tasks, or zero while awaiting its first report. */
  at: number
}

export const LINUX_BETA_RELEASES = 'https://github.com/togle-app/togle/releases'

export function deviceUpdateInstructions(role: DeviceKind): string {
  return role === 'server' ? 'Install the latest Togle Beta on this server to reconnect.' : 'Update Togle on this device to reconnect.'
}

/** What another device may ask a computer to do with one of its tasks. */
export type RemoteAct = { ifUpdatedAt?: number; ifLogin?: string } & ({
  what: 'refuse' | 'stop' | 'end-commands'
  task: string
  request?: string
} | { what: 'reply-choice'; task: string; request: string; choice: number }
  | { what: 'allow-once' | 'refuse-approval'; task: string; request: string; token: string }
  | { what: 'change-pane'; task: string; token: string; close?: string }
  | { what: 'set-yolo'; task: string; enabled: boolean; token: string; lease?: string }
  | { what: 'send-message'; task: string; id: string; createdAt?: number; text: string; quote?: string; attachments?: FileOffer[] }
  | { what: 'manage-queue'; task: string; revision: string; action: 'send' | 'remove'; index?: number }
  | { what: 'take-over'; task: string; token: string; interrupt?: true })

export type RemoteStart = { what: 'start-task'; background?: true; expectedLogin?: string; id: string; runner: string; text: string; token: string; group?: string; folder?: string; attachments?: FileOffer[] }
export type RemoteFolderRead = { what: 'list-folders'; folder: string; offset: number; token: string }
export type RemoteFolderCreate = { what: 'create-folder'; parent: string; name: string; token: string }
export type RemoteGroupAction = { what: 'task-group'; token: string; change: RemoteGroupChange }

/** Something another device did on this computer, for the record this computer keeps. */
export interface ActedHere {
  at: number
  device: string
  name: string
  /** In words: "Stopped Fix the login redirect". */
  what: string
}

export interface ReachState {
  /** Whether device connections are enabled in this build. */
  available: boolean
  needsInvitation?: boolean
  joiningInvitation?: boolean
  waitingForRecovery?: boolean
  sharedFolder?: string
  shareSubfolders?: boolean
  shareTerminalSessions?: boolean
  shareTerminalHistory?: boolean
  terminalPeers?: string[]
  /** Signed in to Togle Studio on this computer. */
  account?: { email: string }
  link: 'off' | 'connecting' | 'guest' | 'member' | 'refused'
  /** For a device of the group: whether the connection is on, waiting for Pro, or switched off in the account. */
  connection?: Connection
  /** Whether this device is one of the person's devices, or was removed from them. */
  standing: 'alone' | 'member' | 'removed'
  canManageDevices?: boolean
  canPairDevices?: boolean
  canReconnectDevices?: boolean
  /** One-time phone pairing invitation, while shown by the managing computer. */
  invite?: { code: string; expiresAt: number; joined: boolean }
  accountPaused?: boolean
  /** Signed in to an account that has devices already: this computer is added from one of them, or starts again. */
  addFromAnother?: boolean
  me?: { device: string; name: string; role: DeviceKind }
  devices: ReachDevice[]
  /** A device waiting for this computer to approve it. */
  adding?: {
    stage: 'joining' | 'confirm' | 'adding' | 'added' | 'failed'
    device?: string
    name?: string
    role?: DeviceKind
    alreadyPaired?: boolean
    canShareAccess?: boolean
    message?: string
  }
  /** Other devices may act on this computer. */
  actOnThis: boolean
  /** What other devices did here lately, newest first. */
  acted: ActedHere[]
  /** Something went wrong that the person can do something about, in words. */
  problem?: string
}
/** A waiting reply has been saved on the sending device. */
export type RemoteReplyResult = PhoneDelivery | 'waiting'

/** A reply kept on the sending device while its host is unavailable. */
export interface QueuedRemoteReply {
  id: string
  device: string
  task: string
  text: string
  quote?: string
  at: number
  state: 'waiting' | 'sending' | 'failed'
  error?: string
}

/** The host confirmed a reply that was saved locally. */
export interface RemoteReplyConfirmation {
  id: string
  device: string
  task: string
  delivery: PhoneDelivery
  at: number
}

export interface ReplyOutboxSnapshot {
  queued: QueuedRemoteReply[]
  confirmations: RemoteReplyConfirmation[]
}
