import { profileAgent } from '@shared/agent-account'
import { agentTitle, sameUpgrade, upgradeChanged, upgradeMessage } from '@shared/agent-upgrade'
import { setupRequest, setupAgent, validSetupOffer, validSetupSelection, setupTimeout, type AgentSetupRequest } from '@shared/agent-setup'
import { ServerAgentSetup, type SetupActions } from './agent-setup'
import { claudeAuthorization } from '../runners/claude-login'
import { codexLoginRequest, codexLoginResult, validDeviceCode, type CodexLoginRequest } from '@shared/codex-login'
import { ServerCodexLogin, type CodexCallbackReply } from './codex-login'
import { DesktopCodexLogin } from './codex-browser'
import { isAgentLogin, changedLogin } from '@shared/agent-account'
import { GeniLinkHost, type GeniService } from '@shared/geni-link'
// Reach on this device: its keys, its place among the person's devices, its connection to Studio's courier, adding a
// device by its code, and what passes between devices. Everything between two devices is locked for the two of them;
// the courier carries it and reads only who it is from and for.
//
// Between devices pass: the book (who is in the group, renewed passes, removals), the tasks a computer shares, and acts
// on a task from another device. A desktop with Terminal access or a phone with Chat access can review a request in Chat.
//
// Hosted device access is limited to the beta accounts authorized by the relay.
import { EventEmitter } from 'node:events'
import { createHash, createHmac, randomBytes } from 'node:crypto'
import { realpathSync } from 'node:fs'
import { realpath } from 'node:fs/promises'
import path from 'node:path'
import { setTimeout as wait } from 'node:timers/promises'
import { isDeviceId, MAX_RESTORE_PASSES, type Box, type DeviceKind } from '@shared/courier-protocol'
import { ACTIVITY_LIMIT, readActivity, safeActivity } from './activity'
import { ActionReceipts, canRecoverActionReceipt, probeActionReceipt } from '@shared/action-receipts'
import { ATTACHMENT_HEADER_BYTES, canMail, readDeviceNote, receiveDeviceMail, type DeviceMail, type DeviceNote } from '@shared/device-note'
import { PairingApproval, type PairingApprovalNote } from '@shared/pairing-approval'
import { DeviceSessions, isSessionNote } from '@shared/device-sessions'
import type { AdmissionTiming, ConnectionTiming } from '@shared/reach-timing'
import { TaskReadinessTiming, type TasksReadyTiming } from '@shared/task-readiness'
import { REPLACEMENT_INVITATION, verifiesGroupRecovery, type GroupRecoveryProof } from '@shared/reach-recovery'
import { approveHandoff, handoffKey, listHandoffs, RECOVERY_WAITING, RECOVERY_WINDOW_MS, recoveryScope, RecoveryWaiting, requestHandoff, verifiesReturningPass } from '@shared/reach-handoff'
import { REQUEST_TIME_ERROR, requestIsFresh } from '@shared/reach-time'
import { isHostUpdateStatus, versionOf } from '@shared/update-release'
import type { HostUpdateMode, HostUpdateStatus } from '@shared/updates'
import { decodeSessionReport, isChatCursor, isHistoryCursor, isPhoneQuery, isSessionReport, isUsageReport, matchesHistoryPage, type ChatCursor, type ChatFollowEvent, type HistoryCursor, type PhoneDelivery, type PhoneQuery, type PhoneSessionReport, type PhoneUsageReport } from '@shared/phone-report'
import { isSessionCatalog, isSessionPage, SESSION_PAGE_SIZE, sessionOrder, SessionPages, type SessionPageQuery } from '@shared/session-pages'
import { canReopenChat, chatContinueToken, remoteChildFolder, remoteFolderName, remoteFolderPath, type ActedHere, type DeviceTasks, type ReachDevice, type ReachState, type RemoteAct, type RemoteFolderCreate, type RemoteFolderRead, type RemoteFolders, type RemoteGroupAction, type RemoteGroupChange, type RemoteReplyResult, type RemoteStart, type RemoteStartOffer, type RemoteTask, type ReplyOutboxSnapshot, type SessionHandoff } from '@shared/reach'
import { isPhoneAccessLevel, type HostPhoneAccess } from '@shared/reach'
import { canOpenRemoteTaskScreen, CLAUDE_FOLDER_TRUST_REQUIRED, type RunnerStatus, type StartRequest, type TaskView, type ViewRequest } from '@shared/runner'
import { NO_GROUPS, type GroupChange, type TaskGroups } from '@shared/task-groups'
import { TERMINAL_DISCONNECTED, TERMINAL_TIMED_OUT, terminalFrame, terminalId, terminalRequest, paneId, type RemoteTerminalFrame, type RemoteTerminalRequest, type TerminalSize } from '@shared/remote-terminal'
import { readChatPicture } from '@shared/attachment-read'
import { ATTACHMENT_BYTES, ATTACHMENT_CHUNK, ATTACHMENT_COUNT, ATTACHMENT_REQUESTS_AT_ONCE, LARGE_ATTACHMENT_CHUNK, attachmentId, attachmentName, fileOffers, pictureId, previewType, type AttachmentAction, type AttachmentScope, type FileInput, type FileOffer, type PictureChunk } from '@shared/remote-attachments'
import { withFilePaths } from '@shared/pasted-pictures'
import { deviceId, issuePass, lock, lockBytes, makeIdentity, pairKey, passHolds, signedBy, signWith, unlock, unlockBytes, type Identity, type Pass } from './crypto'
import { Book, isPass, type BookData } from './book'
import { DEVICE_ACCESS_KINDS, HostAccess, type DeviceAccess, type DeviceAccessKind, type HostFacts } from './access'
import { CourierError, CourierLink, type ConnectionResumeReason, type LinkAdmission, type LinkOptions } from './link'
import { formatRecoveryKey, makeRecoveryKey, parseRecoveryKey, recoveryPublicKey, signedRecoveryAnchor, type RecoveryKey } from './recovery'
import { Adding, Joining, isCandidate, type Candidate, type Welcome } from './pairing'
import { chatReadOptions } from '@shared/chat-cursor-token'
import { ChatFollower, isChatFollowId, type ChatFollowNote } from '@shared/chat-follow'
import { ChatHost } from './chat-follow'
import { PhoneMessageNotDispatched, phoneReport, ReportSessionChanged, type PhoneReportSources } from './phone-report'
import { answerableQuestion, canMessageFromPhone, hideSecrets, prepareTaskReport, recentTasks, remoteApproval, remotePaneToken, remoteYoloToken, sharePhoneSummaries, shareTask } from './share'
import type { StudioAccount } from './studio-account'
import { acceptRelayPass, issueRelayPass, requestCloudflareAdmissionDetails, requestCloudflareGroup, type RelayPass } from './cloudflare'
import { cloudflareInviteCode, isCloudflareInvite, publicDeviceKeys, readCloudflareInvite, readServerRegistration, relayHttp, RelayResponseError, requestCloudflareAdmissionDetails as admitCloudflare, requestCloudflarePair, type RelayAdmissionTiming } from '@shared/cloudflare-client'
import { expandTerminalFrame, DesktopTerminals, TerminalWatchers, type HostedTerminal } from './terminal'
import { receivedGroups, shareGroupList } from './groups'
import { createSharedFolder, FOLDER_PAGE_SIZE, readSharedFolders, resolveSharedFolder, sharedFolderRef } from './folders'
import { AttachmentInbox, fileDigest, readAttachmentPicture, type PictureData, type PictureSource, type StagedAttachments } from './attachments'
import { ReplyOutbox, RemoteActionUnconfirmed, RemoteReplyRefused } from '@shared/reply-outbox'
import { isReplyReceiptChecks, replyReceiptDigest, type ReplyReceiptCheck, type ReplyReceiptMatch } from '@shared/reply-receipts'
import { RemoteStartUnconfirmed, StartReceipts, startedTaskKey, type StartReceipt } from './start-receipts'
import { nodeRelayPost } from './relay-http'
import {
  applyTaskChanges, isTaskReportToken, isTaskResume, matchesTaskResume, TASK_REPORT_MAX_RETRY_MS, TASK_REPORT_RETRY_MS,
  TASK_REPORT_WAIT_MS, TASK_SYNC_FEATURES, taskChangeOptions, taskChanges, taskReportToken, taskResumeRequest, validTaskChanges,
  waitForTaskReport, type TaskChangeOptions, type TaskListCurrent, type TaskListDelta, type TaskListReport, type TaskListRequest,
  type TaskResume, type TaskResumeRequest
} from '@shared/task-changes'
import { isTaskList, taskReportTime } from '@shared/task-summaries'
import {
  isTaskDeliveryNote, TASK_DELIVERY_FEATURES, TaskDelivery,
  type DeliveryStamp, type TaskDeliveryNote, type TaskDeliveryOptions
} from '@shared/task-delivery'

/** Where Reach keeps what it must remember, encrypted by the system's keystore in the app. */
export interface ReachStore {
  read<T>(name: string): Promise<T | null>
  write(name: string, value: unknown | null): Promise<void>
}

/** What Reach needs of the agents on this computer. */
export interface ReachTasks {
  list(view?: 'managed'): Promise<TaskView[]>
  status?(): Promise<RunnerStatus[]>
  agentSetup?: SetupActions
  codexBrowserLogin?: true
  codexLogin?(runner: string, signal: AbortSignal, method: 'browser' | 'device'): Promise<import('../runners/codex-login').CodexChallenge>
  checkSessionAccount?(key: string, expected?: string): Promise<void>
  start?(request: StartRequest, checkAccess: () => void): Promise<TaskView>
  reviewFolder?(folder: string, checkAccess: () => void, runner?: string): Promise<HostedTerminal>
  groups?: { get(): TaskGroups; change(change: GroupChange): Promise<unknown> | unknown }
  answer(key: string, request: string, decision: 'refuse'): void
  decideApproval?(key: string, request: string, decision: 'allow-once' | 'refuse', matches: (request: ViewRequest) => boolean): void
  workIdentity?(key: string): RemoteTask['work']
  setYolo?(key: string, enabled: boolean, version: string, allowed: () => boolean, lease?: string): void
  replyChoice(key: string, inputId: string, choice: number): void | Promise<void>
  stop(key: string): Promise<void>
  endCommands(key: string): Promise<number>
  phone?: PhoneReportSources
  phoneMessage?(key: string, text: string, quote?: string, ifLogin?: string): Promise<PhoneDelivery>
  phoneQueue?(key: string, revision: string, action: 'send' | 'remove', index?: number): Promise<void>
  terminalHandoff?: {
    offer(task: TaskView, chatOnly: boolean): SessionHandoff | undefined | Promise<SessionHandoff | undefined>
    takeOver(task: TaskView, token: string, allowed: () => boolean, chatOnly: boolean): Promise<void>
  }
  terminal?(key: string, folder: string, size?: TerminalSize, pane?: string, allowed?: () => boolean): Promise<HostedTerminal>
  changePane?(key: string, folder: string, allowed: () => boolean, close?: string): Promise<void>
  /** A phone watches without resizing. Only a separate host grant supplies the input check. */
  watchTerminal?(key: string, folder: string, size?: TerminalSize, pane?: string, input?: () => boolean): Promise<HostedTerminal>
}

export interface ReachOptions {
  openAgentBrowser?(url: string): Promise<void>
  approveDeviceChange?: (operation: 'enable' | 'recover' | 'save') => Promise<void>
  courier: string
  deviceSessions?: false
  store: ReachStore
  /** What this install is: the app on a computer you sit at, or the connector on a server. */
  kind: DeviceKind
  /** This device's name, as the person's other devices list it. */
  name: () => string
  account?: StudioAccount
  tasks?: ReachTasks
  hostUpdates?: { status(): HostUpdateStatus; request(version: string, mode: HostUpdateMode, allowed: () => boolean): void }
  attachmentFolder?: string
  now?: () => number
  open?: LinkOptions['open']
  delays?: number[]
  presence?: LinkOptions['presence']
  timing?: (value: ConnectionTiming | AdmissionTiming | TasksReadyTiming) => void
}

/** What passes between two devices, inside a locked box. */
type CheckStart = { what: 'check-start'; id: string; token: string }
type UpdateHost = { what: 'update-host'; version: string; mode: HostUpdateMode }
type SetHostPhoneAccess = { what: 'host-phone-access' | 'host-phone-terminal'; phone: string; allow: boolean }
type PairingAccount = { who(): { user: string } | undefined; token(): Promise<string | undefined> }
type AttachmentData = string | Buffer
type CodexLoginAction = { what: 'codex-login' } & CodexLoginRequest
type CodexCallbackAction = { what: 'codex-login-callback' } & CodexCallbackReply
type AgentSetupAction = { what: 'agent-setup' } & AgentSetupRequest
type DeviceAction = AgentSetupAction | CodexLoginAction | CodexCallbackAction | RemoteAct | RemoteStart | CheckStart | UpdateHost | SetHostPhoneAccess | RemoteGroupAction | RemoteFolderRead | RemoteFolderCreate | AttachmentAction<AttachmentData>
type Note = DeviceNote<BookData, DeviceAction, ActResult>

/** An act counts only this soon after it was made, and only once. */
const ACT_FRESH_MS = 2 * 60_000
const TERMINAL_REQUEST_MS = 25_000
const PHONE_RETRY_MS = 24 * 60 * 60_000
const START_RECEIPT_MS = 24 * 60 * 60_000
const REPORT_QUEUE_LIMIT = 8
const REPORTS_AT_ONCE = 2
const CHAT_CURSOR_LIMIT = 128
const TASK_GREETING_WAIT_MS = 500
const RETAINED_TASK_LIST_LIMIT = 8
type QueuedReport = { pass: Pass; n: string; query: PhoneQuery; revision: number; expires: number }
type ReportQueue = { reads: QueuedReport[]; active: Set<string | undefined> }
type TaskSharing = { timer: ReturnType<typeof setTimeout>; again: boolean }
type BookRenewal = { book: Book; saving?: Promise<boolean> }
type SavedBook = { standing: ReachState['standing']; account: string | null; book?: BookData; relayPass?: unknown; sharingKey?: string; deviceAccessScope?: string | null; removedDevice?: string; serverRegistration?: string }
type TaskReportBase = { at: number; revision: number; metadata: string; tasks: RemoteTask[] }
type TaskPublication = TaskReportBase & { snapshot: string; confirmed?: true; resumeReply?: TaskListCurrent | TaskListDelta }
type TaskPeer = {
  changeOptions?: TaskChangeOptions
  chatFollow?: true
  canResume?: true
  waitingForResume?: ReturnType<typeof setTimeout>
  awaitingReport?: { resume?: TaskResume; timer: ReturnType<typeof setTimeout> }
  greeted?: true
  sent?: TaskPublication
  unconfirmed?: TaskPublication
  sending?: Promise<void>
  updatePending?: boolean
  requests?: Set<string>
  recovery?: { at: number; timer?: ReturnType<typeof setTimeout> }
}
type PhoneReceipt = { request: string; until: number; delivery?: PhoneDelivery }
function unavailablePhoneReceipt(): never {
  throw new Error('This computer could not verify the message receipt. Check the conversation before sending again.')
}
type ActResult = {
  setupRunner?: string
  claudeAuthUrl?: string
  codexCode?: string
  codexAuthUrl?: string
  delivery?: PhoneDelivery
  startedTask?: string
  folders?: RemoteFolders
  createdFolder?: string
  picture?: PictureChunk<AttachmentData> | null
  paths?: string[]
  attachmentTransfer?: string
  attachmentBinary?: true
  largeAttachmentChunks?: true
}
type StartedTask = { key: string; title?: string }
type RunningStart = {
  request: string
  until: number
  task: Promise<StartedTask>
}
type FolderReview = { folder: string; runner: string; until: number; checkAccess(): void }
type SharedPicture = { device: string; task: string; revision: number; expires: number; source: PictureSource }
type SharingSettings = { actOnThis?: boolean; sharedFolder?: string; shareSubfolders?: boolean; shareTerminalSessions?: boolean; shareTerminalHistory?: boolean; terminalHistoryScope?: string | null; terminalPeers?: string[]; terminalOwner?: string; terminalJoined?: Record<string, number> }

/** The times of joining a saved list keeps for its devices, when what was saved is such a record. */
function joinedTimes(value: unknown): Record<string, number> | undefined {
  if (!value || typeof value !== 'object' || Array.isArray(value)) return
  const entries = Object.entries(value)
  if (entries.length <= 120 && entries.every(([device, at]) => isDeviceId(device) && typeof at === 'number')) return value as Record<string, number>
}
export const DEVICE_ACCESS_FILES: Record<DeviceAccessKind, string> = {
  chat: 'reach-chat-access', control: 'reach-control-access', usage: 'reach-usage-access'
}
// Both local and delegated switches must drop Chat on revoke. Remove control first
// so that a failed write cannot leave a device with more access than intended.
const controlPermissions = (on: boolean): DeviceAccessKind[] => on ? ['chat', 'control'] : ['control', 'chat']
const CHAT_REPLIES_OFF = 'This host has turned off Chat replies from this device.'
const VIEW_ONLY = 'This device has view-only access on the host.'
/** A task Togle runs whose screen is open here, or can be opened. */
const hasTerminal = (task: TaskView): boolean =>
  task.mine && (!!task.terminal || (!!task.screen && canOpenRemoteTaskScreen(task.runner, task.state, task.setup)))
const HOST_PHONE_ACCESS_UNAVAILABLE = 'Phone access is unavailable on this device.'
const RENEW_EVERY_MS = 6 * 3600_000
const TASKS_WAIT_MS = 400
// Leave room on the relay for Chat, Terminal and other device messages.
const ATTACHMENT_REQUESTS_PER_SECOND = 20

const FILES = { identity: 'reach-identity', book: 'reach-book', settings: 'reach-settings', acted: 'reach-acted', muted: 'reach-muted-notifications' }

/** A binary attachment has a NUL, its JSON header, another NUL, and the raw chunk inside the authenticated box. */
function attachmentNoteBytes(note: unknown, data: Buffer): Buffer {
  const header = Buffer.from(`\0${JSON.stringify(note)}\0`)
  if (header.length > ATTACHMENT_HEADER_BYTES + 2 || !data.length || data.length > LARGE_ATTACHMENT_CHUNK)
    throw new Error('That attachment chunk is invalid.')
  return Buffer.concat([header, data])
}

function reachNoteBytes(note: Note): Buffer {
  if (note.kind === 'act' && note.act.what === 'attachment-chunk' && Buffer.isBuffer(note.act.data)) {
    const { data, ...act } = note.act
    return attachmentNoteBytes({ ...note, act }, data)
  }
  if (note.kind === 'acted' && note.ok && note.picture && Buffer.isBuffer(note.picture.data)) {
    const { data, ...picture } = note.picture
    return attachmentNoteBytes({ ...note, picture }, data)
  }
  return Buffer.from(JSON.stringify(note))
}

export function openReachNote(key: Uint8Array, box: Box): Note {
  return readDeviceNote<Note>(unlockBytes(key, box))
}

function startOfferValid(offer: RemoteStartOffer | undefined): offer is RemoteStartOffer {
  return !!offer && typeof offer.token === 'string' && /^[A-Za-z0-9_-]{43}$/.test(offer.token) &&
    typeof offer.folder === 'string' && offer.folder.length > 0 && offer.folder.length <= 180 &&
    (offer.codexDeviceLogin === undefined || offer.codexDeviceLogin === true) &&
    (offer.codexBrowserLogin === undefined || offer.codexBrowserLogin === true && offer.codexDeviceLogin === true) &&
    (offer.codexLoginResult === undefined || offer.codexDeviceLogin === true && codexLoginResult(offer.codexLoginResult, offer.token)) &&
    (offer.setup === undefined || validSetupOffer(offer.setup)) &&
    Array.isArray(offer.agents) && (offer.agents.length > 0 || !!offer.setup?.install.length) && offer.agents.length <= 40 &&
    offer.agents.every(agent => agent && typeof agent.runner === 'string' && /^[\w.-]{1,100}$/.test(agent.runner) &&
      typeof agent.name === 'string' && agent.name.length <= 120 && (agent.login === undefined || isAgentLogin(agent.login)) &&
      (agent.profile === undefined || typeof agent.profile === 'string' && agent.profile.length <= 100))
}

function withinFolder(workspace: string, folder: string): boolean {
  const relative = path.relative(workspace, folder)
  return relative !== '..' && !relative.startsWith('..' + path.sep) && !path.isAbsolute(relative)
}

function readHostPhoneAccess(value: unknown): HostPhoneAccess[] | undefined {
  if (!Array.isArray(value) || value.length > 60 || !value.every(item => isDeviceId(item?.device) && isPhoneAccessLevel(item.access)) ||
    new Set(value.map(item => item.device)).size !== value.length) return
  return value.map(({ device, access, terminal }) => ({ device, access, ...(typeof terminal === 'boolean' ? { terminal } : {}) }))
}

async function tasksWithinFolder(workspace: string, tasks: TaskView[]): Promise<TaskView[]> {
  const root = await realpath(workspace).catch(() => undefined)
  if (!root || path.relative(workspace, root) !== '') return []
  // Several sessions can use the same directory. Resolve it once per listing, never across listings.
  const checked = new Map<string, Promise<boolean>>()
  const included = await Promise.all(tasks.map(({ folder }) => {
    if (!withinFolder(workspace, folder)) return false
    let check = checked.get(folder)
    if (!check) {
      check = realpath(folder).then(real => withinFolder(workspace, real), () => false)
      checked.set(folder, check)
    }
    return check
  }))
  return tasks.filter((_, index) => included[index])
}

export class Reach extends EventEmitter<{
  changed: []; acted: [ActedHere]; terminalOutput: [string, RemoteTerminalFrame]; chatUpdate: [string, ChatFollowEvent]
}> {
  private readonly options: ReachOptions
  private readonly access: HostAccess
  private readonly geni = new GeniLinkHost(
    (device, note) => this.send(device, note, TASK_REPORT_WAIT_MS),
    device => {
      const pass = this.book?.trusted(device, this.now)
      return this.options.kind === 'computer' && !!this.deviceSessions?.channel(device) &&
        !!pass && this.access.mayApproveFromPhone(pass)
    }, () => this.now)
  private identity?: Identity
  private removedDevice?: string
  private serverRegistration?: string
  private book?: Book
  private bookRenewal?: BookRenewal
  private savingBook: Promise<void> = Promise.resolve()
  private link?: CourierLink
  private relayPass?: unknown
  private admissionDenied = false
  private recoveryNotice?: { book: Book; proof: GroupRecoveryProof; grant: string; since: number }
  private acceptingRecovery = false
  private readonly returningDevices = new Map<string, Pass>()
  private reviewingRecovery?: AbortController
  private joiningInvite?: { link: CourierLink; room: string; account: string; signedIn: () => boolean; timer: ReturnType<typeof setTimeout>; joining?: Joining; committing?: boolean }
  private preparingInvitation?: AbortController
  private groupRequest?: AbortController
  private standing: ReachState['standing'] = 'alone'
  private addFromAnother = false
  private problem?: string
  private actOnThis = true
  private sharedFolder?: string
  private shareSubfolders = false
  private shareTerminalSessions = false
  private terminalHistoryScope?: string | null
  private terminalPeers = new Set<string>()
  /** For each desktop on the Terminal list whose pass named one: the time of joining its Terminal access was given under. */
  private terminalJoined: Record<string, number> = {}
  private terminalOwner?: string
  private readonly deviceAccess: Partial<Record<DeviceAccessKind, DeviceAccess>> = {}
  /** The local pairing that owns these grants. Existing groups use null. */
  private deviceAccessScope: string | null = null
  private savingDeviceAccess: Promise<void> = Promise.resolve()
  private readonly terminalHost = new DesktopTerminals()
  private readonly terminalWatchers = new TerminalWatchers()
  private readonly terminalStreams = new Map<string, Map<number, string>>()

  private streaming(device: string, lease: string): boolean {
    const streams = this.terminalStreams.get(device)
    return !!streams && [...streams.values()].includes(lease)
  }
  private readonly terminalReads = new Map<string, {
    device: string; lease?: string; resolve(frame: RemoteTerminalFrame): void; reject(error: Error): void; timer: ReturnType<typeof setTimeout>
  }>()
  private sharingKey?: string
  private sharingRevision = 0
  private readonly startEpoch = randomBytes(16).toString('hex')
  private readonly remoteStarts = new Map<string, RunningStart>()
  private readonly folderReviews = new Map<string, FolderReview>()
  private readonly startReceipts: StartReceipts
  private acted: ActedHere[] = []
  private savingActivity: Promise<void> = Promise.resolve()
  private readonly online = new Set<string>()
  private readonly receivedReports = new Set<string>()
  private mutedNotifications = new Set<string>()
  private savingNotifications: Promise<unknown> = Promise.resolve()
  private readonly remote = new Map<string, DeviceTasks>()
  private readonly hostUpdates = new Map<string, { at: number; status: HostUpdateStatus }>()
  private readonly sentHostUpdates = new Map<string, string>()
  private readonly keys = new Map<string, Buffer>()
  private readonly seen = new Map<string, number>()
  private savingReceipts: Promise<void> = Promise.resolve()
  private savingSharing: Promise<void> = Promise.resolve()
  private readonly agentSetup = new ServerAgentSetup(() => this.tasksChanged())
  private readonly browserLogin = new DesktopCodexLogin()
  private readonly codexLogin = new ServerCodexLogin(() => this.tasksChanged())
  private readonly actionReceipts = new ActionReceipts()
  private readonly receiptResumePeers = new Set<string>()
  private readonly asked = new Map<string, {
    pass: Pass; startToken?: string; resolve: (result: ActResult) => void; reject: (error: Error) => void
    timer: ReturnType<typeof setTimeout>; receiptProbe?: ReturnType<typeof probeActionReceipt>
  }>()
  private readonly outbox: ReplyOutbox
  private readonly deviceSessions?: DeviceSessions
  private readonly taskPeers = new Map<string, TaskPeer>()
  private readonly taskDelivery = new TaskDelivery()
  private readonly taskReadiness?: TaskReadinessTiming
  private readonly retainedTaskReports = new Map<string, { at: number; digest: string; report?: TaskReportBase }>()
  private lastTaskReportAt = 0
  private lastWakeTaskCheckAt?: number
  private readonly reporting = new Map<string, ReportQueue>()
  private readonly chatCursors = new Map<string, ChatCursor>()
  private readonly chatHost = new ChatHost((device, note) => this.send(device, note, TASK_REPORT_WAIT_MS))
  private readonly chatFollower = new ChatFollower((device, note) => this.send(device, note, TASK_REPORT_WAIT_MS), () => this.now)
  private readonly attachmentInbox = new AttachmentInbox()
  private readonly sharedPictures = new Map<string, SharedPicture>()
  private readonly pictureBytes = new Map<string, Promise<PictureData | null>>()
  private readonly attachmentRequests = new Set<Promise<void>>()
  private readonly attachmentRequestTimes: number[] = []
  private readonly sessionReads = new Map<string, {
    device: string
    task: string
    older?: HistoryCursor
    since?: ChatCursor | null
    received?: (at: number) => void
    resolve: (report: PhoneSessionReport) => void
    reject: (error: Error) => void
    timer: ReturnType<typeof setTimeout>
  }>()
  private readonly usageReads = new Map<string, {
    device: string
    resolve(report: PhoneUsageReport): void
    reject(error: Error): void
    timer: ReturnType<typeof setTimeout>
  }>()
  private readonly sessionPages = new SessionPages()
  private readonly sessionPageReads = new Map<string, {
    device: string
    query: SessionPageQuery
    resolve(): void
    reject(error: Error): void
    timer: ReturnType<typeof setTimeout>
  }>()
  private readonly phoneSends = new Map<string, { request: string; delivery: Promise<PhoneDelivery> }>()
  private readonly sendingToTasks = new Set<string>()
  private sharing?: TaskSharing
  private renewing?: ReturnType<typeof setInterval>
  /** A device being added here: its room, and the exchange once the room is joined. */
  private adding?: { room: string; adding?: Adding; stage: NonNullable<ReachState['adding']>['stage']; candidate?: Candidate; message?: string; alreadyPaired?: boolean }
  private readonly pairingApproval = new PairingApproval()
  private changingMembership: Promise<unknown> = Promise.resolve()
  private boundAccount?: string
  private legacyBinding = false
  private verifyingAccount?: string
  private claimingOwner = false
  private changingGroup = false
  private copyingRecovery = false
  private recovery?: { account: string; key: RecoveryKey }
  private invite?: { code: string; expiresAt: number; joined: boolean }
  private started = false

  constructor(options: ReachOptions) {
    super()
    this.options = options
    this.access = new HostAccess(options, this.accessFacts())
    if (options.kind === 'computer') this.taskReadiness = new TaskReadinessTiming(options.kind, options.timing, () => this.link)
    this.startReceipts = new StartReceipts(options.store, () => this.now)
    this.outbox = new ReplyOutbox(options.store, () => this.now, () => this.emit('changed'),
      (device, task) => this.queuedReplyReadiness(device, task), async (device, message) => (await this.requestAct(device, message)).delivery)
    if (options.deviceSessions !== false) this.deviceSessions = new DeviceSessions({
      store: options.store,
      sign: signWith, verify: signedBy,
      scope: () => {
        const identity = this.identity, group = this.book?.issuers()[0]?.device
        if (identity && group && this.standing === 'member' && this.link?.state === 'member' &&
            this.link.welcome?.connection === 'on' && !this.accountPaused() && !this.legacyBinding) return { identity, group }
      },
      trusted: device => this.book?.trusted(device, this.now),
      send: async (device, note, channel) => {
        const pass = this.book?.trusted(device, this.now)
        if (!pass || !this.identity) return
        const box = channel?.seal(Buffer.from(JSON.stringify(note))) ?? lock(this.keyFor(pass), this.identity.device, device, note)
        await this.sendBox(box, false)
      },
      ready: device => {
        // Noise v1 peers also support sequenced reports and receipts.
        this.taskDelivery.suspend(device)
        this.taskDelivery.advertise(device, true, true)
        this.outbox.wake(device)
        if (this.deviceSessions?.olderEncryption(device)) this.emit('changed')
      },
      upgradeChanged: (device, required) => {
        if (required) {
          this.taskDelivery.suspend(device)
          this.resetTaskPeer(device, true)
          this.checkRemoteRequests()
        } else if (this.online.has(device)) void this.greet(device)
        this.emit('changed')
      }
    })
  }

  private get now(): number { return (this.options.now ?? Date.now)() }

  /** What the access rules read of this device, each read at the moment of the question. */
  private accessFacts(): HostFacts {
    const reach = this
    return {
      get me() { return reach.identity?.device },
      get book() { return reach.book },
      get now() { return reach.now },
      get standing() { return reach.standing },
      get legacyBinding() { return reach.legacyBinding },
      get accountPaused() { return reach.accountPaused() },
      get connection() { return reach.link?.welcome?.connection },
      get actOnThis() { return reach.actOnThis },
      get sharedFolder() { return reach.sharedFolder },
      get shareTerminalSessions() { return reach.shareTerminalSessions },
      get terminalHistoryScope() { return reach.terminalHistoryScope },
      get deviceAccessScope() { return reach.deviceAccessScope },
      get deviceAccess() { return reach.deviceAccess },
      get terminalPeers() { return reach.terminalPeersNow() },
      get terminalOwner() { return reach.terminalOwner },
      get managingDesktop() { return reach.managingDesktop() },
      connectedDevice: (device, role) => reach.connectedDevice(device, role)
    }
  }
  /** The time of joining the pass of each of these devices names now, for those that name one. */
  private joinedNow(devices: Iterable<string>): Record<string, number> {
    const joined: Record<string, number> = {}
    for (const device of devices) {
      const at = this.book?.get(device)?.joinedAt
      if (at !== undefined) joined[device] = at
    }
    return joined
  }

  /** The desktops that hold Terminal here. One holds it while its pass names the time of joining it was given under. */
  private terminalPeersNow(): Set<string> {
    return new Set([...this.terminalPeers].filter(device => this.terminalJoined[device] === this.book?.get(device)?.joinedAt))
  }

  private managingDesktop(): string | undefined {
    return this.book?.list().find(pass => this.book?.manages(pass.device))?.device
  }

  terminalSetup(): { device: string; name: string; allowed: boolean } | undefined {
    if (this.options.kind !== 'server' || this.standing !== 'member' || !this.options.tasks?.terminal) return
    const device = this.managingDesktop()
    const peer = device && this.book?.trusted(device, this.now)
    if (peer && peer.role === 'computer') {
      return { device: peer.device, name: peer.name, allowed: this.terminalOwner === peer.device && this.terminalPeersNow().has(peer.device) }
    }
  }

  // ---- Starting and stopping ----------------------------------------------------------------------------------------

  /** Loads this device's keys and book (making its keys the first time) and connects when it is one of a group. */
  async start(): Promise<void> {
    if (this.started) return
    this.started = true
    if (this.options.kind === 'computer') await this.outbox.load().catch(() => undefined)
    this.identity = (await this.options.store.read<Identity>(FILES.identity)) ?? undefined
    if (!this.identity) {
      this.identity = makeIdentity()
      await this.options.store.write(FILES.identity, this.identity)
    }
    await this.deviceSessions?.load(this.identity.device)
    this.recovery = (await this.options.store.read<{ account: string; key: RecoveryKey }>('reach-recovery')) ?? undefined
    const saved = await this.options.store.read<Partial<SavedBook>>(FILES.book)
    this.boundAccount = saved?.account ?? undefined
    this.deviceAccessScope = saved?.deviceAccessScope ?? null
    this.relayPass = saved?.relayPass
    this.legacyBinding = this.options.kind === 'computer' && !!saved?.book && !Object.hasOwn(saved, 'account')
    if (saved?.book) this.book = new Book(this.identity.device, saved.book)
    if (saved?.standing === 'removed') {
      this.standing = 'removed'
      this.removedDevice = isDeviceId(saved.removedDevice) ? saved.removedDevice : this.identity.device
    }
    else if (this.book?.get(this.identity.device)) this.standing = 'member'
    if (this.options.kind === 'server' && this.standing === 'member') this.serverRegistration = readServerRegistration(saved?.serverRegistration)
    const seen = await this.options.store.read<[string, number][]>('reach-action-receipts')
    for (const [key, expires] of seen ?? []) if (Number.isFinite(expires) && expires >= this.now) this.seen.set(key, expires)
    const settings = await this.options.store.read<SharingSettings & { sharingKey?: string }>(FILES.settings)
    this.sharingKey = this.options.kind === 'server' && this.standing === 'member' ? saved?.sharingKey : undefined
    const loadSharing = this.options.kind !== 'server' ||
      (this.standing === 'member' && settings?.sharingKey === this.sharingKey)
    if (loadSharing && this.standing === 'member' && settings?.terminalOwner && settings.terminalOwner === this.managingDesktop() &&
      Array.isArray(settings.terminalPeers)) {
      this.terminalOwner = settings.terminalOwner
      this.terminalPeers = new Set(settings.terminalPeers.filter(isDeviceId).slice(0, 60))
      const joined = joinedTimes(settings.terminalJoined)
      // A list saved before it kept the times belongs to the devices as this device last knew them. That is written down once.
      this.terminalJoined = joined ?? this.joinedNow(this.terminalPeers)
      if (!joined) await this.options.store.write(FILES.settings, { ...settings, terminalJoined: this.terminalJoined }).catch(() => undefined)
    }
    if (this.options.tasks && this.options.kind !== 'phone' && this.standing === 'member' && (loadSharing || this.deviceAccessScope !== null)) {
      await this.loadDeviceAccess(saved?.deviceAccessScope === undefined)
    }
    this.actOnThis = loadSharing && settings?.actOnThis === true
    if (loadSharing && typeof settings?.sharedFolder === 'string' && path.isAbsolute(settings.sharedFolder)) {
      this.sharedFolder = settings.sharedFolder
      this.shareSubfolders = settings.shareSubfolders === true
      this.shareTerminalSessions = this.options.kind === 'server' && settings.shareTerminalSessions === true
      if (settings.shareTerminalHistory === true && (this.shareTerminalSessions ||
        (this.options.kind === 'computer' && settings.terminalHistoryScope === this.deviceAccessScope))) {
        this.terminalHistoryScope = this.deviceAccessScope
      }
    }
    if (this.options.kind === 'server' && !this.sharedFolder) this.actOnThis = false
    const oldActivity = await this.options.store.read<unknown>(FILES.acted)
    this.acted = readActivity(oldActivity)
    if (Array.isArray(oldActivity) && (oldActivity.length !== this.acted.length || JSON.stringify(oldActivity) !== JSON.stringify(this.acted)))
      void this.saveActivity(this.acted)
    if (this.options.kind === 'computer') {
      const muted = await this.options.store.read<unknown>(FILES.muted).catch(() => null)
      if (Array.isArray(muted)) this.mutedNotifications = new Set(muted.filter(isDeviceId).slice(0, 60))
    }
    this.link = this.createLink(this.identity)
    if (this.standing === 'member' && !this.accountPaused()) {
      if (this.needsCloudflareInvitation()) this.problem = 'Ask the managing computer for a new invitation to reconnect.'
      else if (this.boundAccount || this.legacyBinding || this.legacyOwner()) await this.connectAccount().catch(() => undefined)
      else this.link.start()
    }
    this.renewing = setInterval(() => void this.renew().catch(() => undefined), RENEW_EVERY_MS)
    this.renewing.unref?.()
    void this.attachmentInbox.prune(this.options.attachmentFolder, this.now).catch(() => undefined)
    this.emit('changed')
  }

  private createLink(identity: Identity): CourierLink {
    const link = new CourierLink({
      url: this.options.courier, identity, kind: this.options.kind, open: this.options.open, delays: this.options.delays, presence: this.options.presence,
      timing: this.options.timing,
      admission: signal => this.admitCloudflareMember(signal),
      memberOnly: true
    })
    this.wire(link)
    return link
  }

  resumeConnection(reason: ConnectionResumeReason = 'wake'): void {
    this.link?.resumeConnection(reason)
    if (this.options.kind !== 'computer' || this.accountPaused() ||
        this.legacyBinding || this.receivedReports.size === 0) return
    const now = this.now
    const previous = this.lastWakeTaskCheckAt
    if (previous !== undefined && now >= previous && now - previous < TASK_REPORT_WAIT_MS) return
    this.lastWakeTaskCheckAt = now
    // Request updates against cached versions while the relay checks presence.
    for (const device of this.receivedReports) {
      const report = this.remote.get(device)
      if (report && report.role !== 'phone' && this.connectedDevice(device, report.role)) {
        void this.wantTasks(device, { base: report.at }).catch(() => undefined)
      }
    }
  }

  stop(): void {
    this.pairingApproval.cancel()
    this.actionReceipts.clear()
    this.receiptResumePeers.clear()
    this.folderReviews.clear()
    this.outbox.stop()
    this.deviceSessions?.disconnect()
    this.taskDelivery.clear()
    this.sessionPages.clear()
    this.chatFollower.close()
    this.chatHost.clear()
    this.chatCursors.clear()
    this.groupRequest?.abort()
    this.reviewingRecovery?.abort()
    this.endCloudflareInvitation()
    clearInterval(this.renewing)
    clearTimeout(this.sharing?.timer)
    this.sharing = undefined
    this.rejectActionReplies(new Error('Togle is closing.'))
    this.link?.stop()
    this.closeTerminals()
    this.checkRemoteRequests()
  }

  registerGeni(service: GeniService): void { this.geni.register(service) }
  notifyGeni(content = true): void { this.geni.changed(content) }

  /** Eligibility is about durable grants. A scheduled job can still run
   * when the phone is asleep. Live traffic additionally requires a current
   * encrypted session, an online member and access to conversations. */
  geniPhones(): { id: string; name: string; pairing: string; eligible: boolean }[] {
    if (this.options.kind !== 'computer' || !this.book || this.legacyBinding || this.accountPaused()) return []
    return this.book.list().filter(peer => peer.role === 'phone').map(peer => {
      const pass = this.book?.trusted(peer.device, this.now)
      const pairing = createHash('sha256').update(JSON.stringify([this.managingDesktop(), this.identity?.device,
        peer.device, peer.joinedAt])).digest('hex')
      return { id: peer.device, name: peer.name, pairing, eligible: !!pass && !!this.deviceSessions &&
        this.standing === 'member' && this.link?.welcome?.connection === 'on' && !this.deviceSessions.updateRequired(peer.device) &&
        this.access.sharesConversationsWith('phone') && this.access.mayView(pass) && this.access.mayReply(pass) }
    })
  }

  // ---- What the window shows ------------------------------------------------------------------------------------------

  state(): ReachState {
    if (this.accountPaused() || this.legacyBinding) return { available: true, standing: 'alone', link: 'off', devices: [], acted: [], actOnThis: false, accountPaused: true }
    const me = this.identity && this.book?.get(this.identity.device)
    const manages = this.options.kind === 'computer' && !!me && this.book?.manages(me.device) === true
    const devices: ReachDevice[] = (this.book?.list() ?? []).map((pass) => {
      const phoneAccess = pass.device === me?.device && this.access.setsPhoneAccessHere()
        ? this.access.phoneAccessRoster(!!this.options.tasks?.changePane) : manages ? this.currentHostPhoneAccess(pass.device) : undefined
      const alsoRemoves = manages && pass.device !== me?.device ? this.branchOf(this.book!, pass.device).slice(1) : []
      return {
        device: pass.device, name: pass.name, role: pass.role, me: pass.device === this.identity?.device,
        online: pass.device === this.identity?.device ? this.link?.state === 'member' : this.online.has(pass.device),
        ...(this.deviceSessions?.updateRequired(pass.device) ? { updateRequired: true } : {}),
        ...(this.deviceSessions?.olderEncryption(pass.device) ? { olderEncryption: true } : {}),
        ...(pass.role === 'server' && this.hostUpdates.has(pass.device) ? { update: this.hostUpdates.get(pass.device)!.status } : {}),
        ...(phoneAccess ? { phoneAccess } : {}),
        ...(pass.role === 'phone' ? { starts: !!pass.starts }
          : manages && pass.device !== me?.device ? { notifications: !this.mutedNotifications.has(pass.device) } : {}),
        ...(pass.device !== me?.device && this.access.offers('chat', pass.role) ? { chatReplies: this.access.holds('chat', pass.device) } : {}),
        ...(pass.device !== me?.device && this.access.offers('control', pass.role) ?
          { remoteControl: this.options.kind === 'computer' ? this.access.mayControl(pass.device) : this.access.holds('control', pass.device) } : {}),
        ...(this.access.offers('usage', pass.role) ? { agentUsage: this.access.phoneSeesUsage(pass) } : {}),
        ...(alsoRemoves.length ? { alsoRemoves } : {})
      }
    })
    const who = this.options.account?.who()
    return {
      available: true,
      sharedFolder: this.sharedFolder,
      ...(this.shareSubfolders ? { shareSubfolders: true } : {}),
      ...(this.shareTerminalSessions ? { shareTerminalSessions: true } : {}),
      ...(this.access.shareTerminalHistory ? { shareTerminalHistory: true } : {}),
      ...(this.options.tasks?.terminal ? { terminalPeers: [...this.terminalPeersNow()] } : {}),
      ...(who ? { account: { email: who.email } } : {}),
      link: this.link?.state ?? 'off',
      ...(this.link?.state === 'member' && this.link.welcome?.connection ? { connection: this.link.welcome.connection } : {}),
      standing: this.standing,
      ...(this.needsCloudflareInvitation() ? { needsInvitation: true } : {}),
      ...(this.joiningInvite ? { joiningInvitation: true } : {}),
      ...(this.recoveryNotice && !this.joiningInvite ? { waitingForRecovery: true } : {}),
      canManageDevices: !!this.identity && !!this.book?.manages(this.identity.device),
      ...(this.standing === 'member' && me ? { canPairDevices: true } : {}),
      ...(this.reconnectManager() ? { canReconnectDevices: true } : {}),
      ...(this.invite && this.link?.state === 'member' ? { invite: this.invite } : {}),
      ...(this.addFromAnother ? { addFromAnother: true } : {}),
      ...(me ? { me: { device: me.device, name: me.name, role: me.role } } : this.identity ? { me: { device: this.identity.device, name: this.options.name(), role: this.options.kind } } : {}),
      devices: devices.sort((a, b) => Number(b.me) - Number(a.me) || a.name.localeCompare(b.name)),
      ...(this.adding ? { adding: this.addingState(this.adding) } : {}),
      actOnThis: this.actOnThis,
      acted: this.acted.slice(0, 20),
      ...(this.problem ? { problem: this.problem } : {})
    }
  }

  /** The tasks other devices shared, by device: computers and servers of the group whose passes hold. */
  remoteTasks(): DeviceTasks[] {
    if (this.accountPaused() || this.legacyBinding || this.standing !== 'member' || !this.book || this.options.kind === 'server') return []
    const peers = this.options.kind === 'computer' ? this.book.list().map(pass => pass.device) : this.remote.keys()
    const list: DeviceTasks[] = []
    for (const device of peers) {
      const pass = this.book.trusted(device, this.now)
      if (!pass || pass.device === this.identity?.device || pass.role === 'phone') continue
      const shared = this.remote.get(device)
      const updateRequired = this.deviceSessions?.updateRequired(device)
      // Keep the cached rows visible while the host confirms the current report.
      list.push(this.sessionPages.view({
        device, name: pass.name, role: pass.role, online: !updateRequired && this.online.has(device) && (!shared || this.hasCurrentTaskReport(device)),
        tasks: shared?.tasks ?? [], at: shared?.at ?? 0,
        ...(updateRequired ? { updateRequired } : {}),
        ...(shared?.canAct === undefined ? {} : { canAct: shared.canAct }),
        ...(shared?.phoneReports ? { phoneReports: true } : {}),
        ...(shared?.phoneChatChanges ? { phoneChatChanges: true } : {}),
        ...(shared?.chatFollow ? { chatFollow: true } : {}),
        ...(shared?.desktopReports ? { desktopReports: true } : {}),
        ...(shared?.sessionCatalog ? { sessionCatalog: shared.sessionCatalog } : {}),
        ...(shared?.attachments ? { attachments: true } : {}),
        ...(shared?.fileActions ? { fileActions: true } : {}),
        ...(shared?.agentUsage ? { agentUsage: true } : {}),
        ...(shared?.start ? { start: shared.start } : {}),
        ...(shared?.groups ? { groups: shared.groups } : {})
      }))
    }
    return list.sort((a, b) => a.name.localeCompare(b.name))
  }

  /** Keep waiting request identities across a reconnect, but post only from a fresh report. */
  notificationTasks(): DeviceTasks[] {
    if (this.options.kind !== 'computer' || !this.identity || !this.book?.manages(this.identity.device)) return []
    return this.remoteTasks().filter(host => !this.mutedNotifications.has(host.device)).map(host => ({
      ...host, online: host.online && this.link?.welcome?.connection === 'on' && this.receivedReports.has(host.device)
    }))
  }

  private currentHostPhoneAccess(host: string): HostPhoneAccess[] | undefined {
    const role = this.book?.trusted(host, this.now)?.role
    if ((role === 'computer' || role === 'server') && this.connectedDevice(host, role) && this.hasCurrentTaskReport(host))
      return this.remote.get(host)?.phoneAccess
  }

  private changePhoneAccess(phone: string, allow: boolean, authorized?: () => boolean): Promise<void> {
    return this.saveDeviceAccess(controlPermissions(allow), { device: phone, on: allow }, authorized)
  }

  private async changePhoneTerminal(device: string, on: boolean, authorized: () => boolean, folder?: string): Promise<void> {
    if (!this.options.tasks?.changePane || !authorized() || !this.book || this.book.trusted(device, this.now)?.role !== 'phone')
      throw new Error(HOST_PHONE_ACCESS_UNAVAILABLE)
    if (on && (!this.access.mayControl(device) || !this.access.holds('chat', device)))
      throw new Error('Allow Chat for this phone first.')
    await this.saveSharingSettings({
      ...(on && folder && this.sharesAllSessions() && !this.sharedFolder && path.isAbsolute(folder)
        ? { sharedFolder: path.resolve(folder), shareSubfolders: true } : {}),
      expectedBook: this.book, terminalAccess: { device, on, phone: true, authorized, revision: this.sharingRevision }
    })
  }

  async setPhoneTerminal(host: string, phone: string, allow: boolean, folder?: string): Promise<void> {
    if (this.options.kind !== 'computer' || !this.identity || !this.book ||
        this.book.trusted(phone, this.now)?.role !== 'phone' || typeof allow !== 'boolean')
      throw new Error(HOST_PHONE_ACCESS_UNAVAILABLE)
    if (host === this.identity.device) {
      const book = this.book
      return this.changePhoneTerminal(phone, allow, () => this.book === book && this.access.setsPhoneAccessHere(), folder)
    }
    if (!this.book.manages(this.identity.device) ||
        !this.currentHostPhoneAccess(host)?.some(item => item.device === phone && item.terminal !== undefined))
      throw new Error(HOST_PHONE_ACCESS_UNAVAILABLE)
    await this.requestAct(host, { what: 'host-phone-terminal', phone, allow })
  }

  async setHostPhoneAccess(host: string, phone: string, allow: boolean): Promise<void> {
    if (this.options.kind !== 'computer' || !this.identity || !this.book ||
      this.book.trusted(phone, this.now)?.role !== 'phone' || typeof allow !== 'boolean')
      throw new Error(HOST_PHONE_ACCESS_UNAVAILABLE)
    if (host === this.identity.device && this.access.setsPhoneAccessHere()) {
      await this.changePhoneAccess(phone, allow)
      return
    }
    if (!this.book.manages(this.identity.device) || !this.currentHostPhoneAccess(host)?.some(item => item.device === phone))
      throw new Error(HOST_PHONE_ACCESS_UNAVAILABLE)
    await this.requestAct(host, { what: 'host-phone-access', phone, allow })
  }

  publishHostUpdates(only?: string): void {
    const updates = this.options.hostUpdates
    if (!updates || this.options.kind !== 'server') return
    for (const device of only ? [only] : this.online) {
      if (!this.connectedDevice(device, 'computer')) continue
      const current = updates.status()
      const status = { ...current, canUpdate: current.canUpdate && this.access.mayManageHost(device) }
      const snapshot = JSON.stringify(status)
      if (!only && this.sentHostUpdates.get(device) === snapshot) continue
      this.sentHostUpdates.set(device, snapshot)
      void this.sendMail(device, { kind: 'host-update', status, at: this.now }, () => this.sentHostUpdates.get(device) === snapshot &&
        status.canUpdate === (current.canUpdate && this.access.mayManageHost(device))).catch(() => {
        if (this.sentHostUpdates.get(device) === snapshot) this.sentHostUpdates.delete(device)
      })
    }
  }

  async updateHost(device: string, version: string, mode: HostUpdateMode): Promise<void> {
    const status = this.hostUpdates.get(device)?.status
    if (this.options.kind !== 'computer' || !this.identity || !this.book?.manages(this.identity.device) ||
        !this.connectedDevice(device, 'server') || !status?.canUpdate || status.available !== version ||
        (mode !== 'now' && mode !== 'when-idle')) throw new Error('That host update is unavailable.')
    await this.requestAct(device, { what: 'update-host', version, mode })
  }

  async setDeviceNotifications(device: string, on: boolean): Promise<void> {
    const update = this.savingNotifications.then(async () => {
      const peer = this.book?.trusted(device, this.now)
      if (this.options.kind !== 'computer' || !this.identity || device === this.identity.device || !peer || peer.role === 'phone' ||
        this.standing !== 'member' || this.accountPaused() || this.legacyBinding || !this.book?.manages(this.identity.device))
        throw new Error('Choose a paired host on the managing computer.')
      const muted = new Set([...this.mutedNotifications].filter(id => this.book?.trusted(id, this.now)))
      if (on) muted.delete(device)
      else muted.add(device)
      await this.options.store.write(FILES.muted, [...muted])
      this.mutedNotifications = muted
      this.emit('changed')
    })
    this.savingNotifications = update.catch(() => undefined)
    await update
  }

  // ---- Signing in, and the first computer -----------------------------------------------------------------------------

  /** A local decision enables sharing for a new device group. Existing members reconnect automatically. */
  async connectAccount(recoveryInput?: string): Promise<void> {
    if (!this.identity || !this.link || this.options.kind !== 'computer') throw new Error('Open Togle on the computer you want to connect.')
    if (this.accountPaused()) throw new Error('Sign in with the Togle account that connected this computer.')
    const account = this.options.account?.who()?.user
    if (!account) throw new Error('Sign in to your Togle account first.')
    const resuming = this.standing === 'member'
    if (resuming && recoveryInput) throw new Error('Use Togle on your replacement computer to recover your devices.')
    if (this.changingGroup || this.preparingInvitation) throw new Error('A device connection is already in progress.')
    const previous = recoveryInput === undefined ? undefined : parseRecoveryKey(recoveryInput)
    if (previous?.owner === this.identity.device) throw new Error('You are already using the computer in this recovery key.')
    this.changingGroup = true
    try {
      if (!resuming) {
        await this.options.approveDeviceChange?.(previous ? 'recover' : 'enable')
        if (account !== this.options.account?.who()?.user) throw new Error('Sign in with your Togle account first.')
        this.cancelInvitation()
      }
      await this.connectCloudflareGroup(account, resuming, previous)
    } catch (error) {
      if (!resuming && this.standing !== 'member') {
        this.claimingOwner = false
        this.verifyingAccount = undefined
        this.link.stop()
      }
      throw error
    } finally {
      this.changingGroup = false
    }
  }

  private async localRecoveryKey(account: string): Promise<RecoveryKey> {
    if (this.recovery?.account === account && this.recovery.key.owner === this.identity!.device) return this.recovery.key
    const recovery = { account, key: makeRecoveryKey(this.identity!.device) }
    await this.options.store.write('reach-recovery', recovery)
    this.recovery = recovery
    return recovery.key
  }

  private async connectCloudflareGroup(account: string, resuming: boolean, previous?: RecoveryKey): Promise<void> {
    if (resuming && this.needsCloudflareInvitation() && !this.recoveryNotice) throw new Error('Ask the managing computer for a new invitation to reconnect.')
    // Existing members refresh and verify their token during link admission.
    // Fetching it before starting the link would skip retries on a cold start.
    if (!resuming) {
      const token = await this.options.account?.token()
      if (!token || account !== this.options.account?.who()?.user) throw new Error('Sign in to your Togle account first.')
      const request = new AbortController()
      this.groupRequest = request
      try {
        const key = await this.localRecoveryKey(account)
        const proof = await requestCloudflareGroup(this.options.courier, this.identity!, account, token, key, previous, request.signal)
        if (request.signal.aborted || this.options.account?.who()?.user !== account) throw new Error('Sign in with your Togle account first.')
        const book = Book.start(this.identity!, this.options.name().slice(0, 60) || 'Computer', undefined, this.now)
        book.pinRecovery(signedRecoveryAnchor(this.identity!, account, key))
        if (proof) book.recordRecovery(proof)
        const deviceAccessScope = randomBytes(16).toString('hex')
        await this.writeBook({ standing: 'member', account, book: book.data(), deviceAccessScope })
        this.deviceAccessScope = deviceAccessScope
        this.book = book
        this.standing = 'member'
        this.boundAccount = account
        this.legacyBinding = false
        this.remote.clear()
      } finally {
        this.groupRequest = undefined
      }
    }
    this.verifyingAccount = account
    this.problem = undefined
    if (!this.accountPaused() && this.options.account?.who()?.user === account) this.link!.start()
    this.emit('changed')
    if (!resuming) {
      await this.until(() => this.link?.state === 'member' || this.link?.state === 'refused', 20_000)
      if (this.link?.state !== 'member') throw new Error(this.problem ?? 'Togle could not enable remote access. Check your connection and try again.')
    }
  }

  async recoveryKeyForCopy(): Promise<string> {
    const account = this.options.account?.who()?.user
    if (!account || this.accountPaused() || !this.identity || !this.book?.manages(this.identity.device) || this.link?.state !== 'member') {
      throw new Error('Open Devices on the computer that manages the group.')
    }
    if (this.copyingRecovery) throw new Error('Recovery key confirmation is already open.')
    this.copyingRecovery = true
    try {
      await this.options.approveDeviceChange?.('save')
      if (this.options.account?.who()?.user !== account || this.link.state !== 'member') throw new Error('Open Devices on the computer that manages the group.')
      const legacy = this.link.welcome?.recoveryConfigured === false
      const saved = this.recovery?.account === account && this.recovery.key.owner === this.identity.device ? this.recovery.key : undefined
      const key = saved ?? (legacy ? await this.localRecoveryKey(account) : undefined)
      if (!key) throw new Error('This computer no longer holds the recovery key.')
      if (legacy) {
        await this.link.request({ t: 'set-recovery', recovery: recoveryPublicKey(key) })
        if (this.link.welcome) this.link.welcome.recoveryConfigured = true
      }
      if (this.options.account?.who()?.user !== account || !this.book?.manages(key.owner)) throw new Error('Open Devices on the computer that manages the group.')
      if (this.pinSavedRecoveryKey()) void this.sendBookToAll()
      return formatRecoveryKey(key)
    } finally {
      this.copyingRecovery = false
    }
  }

  private reconnectManager() {
    const { identity, book } = this
    const proof = book?.recoveryTransition()
    if (identity && book && proof && proof.owner.device === identity.device &&
        proof.account === this.options.account?.who()?.user && this.now < proof.at + RECOVERY_WINDOW_MS &&
        this.link?.state === 'member' && this.link.welcome?.connection === 'on' && !this.accountPaused()) {
      return { identity, book, scope: recoveryScope(proof) }
    }
  }

  async recoveryRequests(): Promise<Pick<ReachDevice, 'device' | 'name' | 'role'>[]> {
    const manager = this.reconnectManager()
    if (!manager) return []
    const { identity, book, scope } = manager
    const access = await this.options.account?.token()
    if (!access || this.reconnectManager()?.book !== book) return []
    const entries = await listHandoffs(this.options.courier, scope, identity, access, AbortSignal.timeout(15_000), nodeRelayPost)
    if (this.reconnectManager()?.book !== book) return []
    this.returningDevices.clear()
    for (const incoming of entries) {
      const { actor, previous, box } = incoming
      if (book.wasRemoved(actor.device) || book.get(actor.device) || deviceId(previous.sign, previous.agree) !== previous.device) continue
      try {
        const key = handoffKey(pairKey(identity, actor), scope)
        const candidate = unlock<{ kind: string; member: unknown }>(key, box)
        if (candidate?.kind !== 'recovery-request' || !isPass(candidate.member) ||
            !passHolds(candidate.member, [{ ...previous, role: 'computer' }], this.now) ||
            !verifiesReturningPass(incoming, scope.account, candidate.member, this.now)) continue
        this.returningDevices.set(actor.device, candidate.member)
      } catch { /* This device did not send a valid encrypted request. */ }
    }
    return [...this.returningDevices.values()].map(({ device, name, role }) => ({ device, name, role }))
      .sort((a, b) => a.name.localeCompare(b.name) || a.device.localeCompare(b.device))
  }

  async approveRecoveryDevices(devices: string[]): Promise<void> {
    const manager = this.reconnectManager()
    if (!manager || this.reviewingRecovery) throw new Error('Open Devices on the connected replacement computer.')
    const { book, identity, scope } = manager
    const candidates: Pass[] = []
    for (const device of new Set(devices)) {
      const pass = this.returningDevices.get(device)
      if (!pass || book.wasRemoved(device)) throw new Error('Review the devices waiting to reconnect.')
      candidates.push(pass)
    }
    if (!candidates.length) throw new Error('Choose the devices to reconnect.')
    const request = new AbortController()
    this.reviewingRecovery = request
    try {
      const access = await this.options.account?.token()
      if (!access) throw new Error('Sign in on the replacement computer.')
      await this.renewBook()
      for (const candidate of candidates) {
        request.signal.throwIfAborted()
        if (this.reconnectManager()?.book !== book) throw new Error('The device group changed. Open Devices again.')
        const { name, role } = candidate
        const keys = publicDeviceKeys(candidate)
        if (book.get(keys.device)) continue
        if (book.wasRemoved(keys.device)) throw new Error('This device was removed. Send it a new invitation if you want it to return.')
        const adder = book.trusted(identity.device, this.now)
        if (!adder) throw new Error('The replacement computer could not renew its device pass.')
        const pass = issuePass(identity, { ...keys, name, role, ...(role === 'phone' ? { starts: false } : {}) }, this.now)
        const roster = book.data([adder, pass])
        roster.removed = []
        const key = handoffKey(pairKey(identity, keys), scope)
        const box = lock(key, identity.device, keys.device, { kind: 'recovery-approval', adder, book: roster,
          relayPass: issueRelayPass(identity, scope.account, pass) })
        await approveHandoff(this.options.courier, scope, identity, keys.device, box, access, request.signal, nodeRelayPost)
        if (this.book !== book || book.wasRemoved(keys.device)) continue
        if (!book.add(pass, this.now)) throw new Error('The returning device could not be added.')
        await this.saveBook()
        this.returningDevices.delete(keys.device)
        this.emit('changed')
        if (this.online.has(keys.device)) void this.greet(keys.device).catch(() => undefined)
      }
      await this.sendBookToAll()
    } finally {
      this.reviewingRecovery = undefined
    }
  }

  private pinSavedRecoveryKey(): boolean {
    const { identity, book, recovery, boundAccount } = this
    if (!identity || !book?.manages(identity.device) || !recovery || recovery.account !== boundAccount ||
        recovery.key.owner !== identity.device || this.link?.welcome?.recoveryConfigured !== true) return false
    if (!book.pinRecovery(signedRecoveryAnchor(identity, recovery.account, recovery.key))) return false
    void this.saveBook().catch(() => undefined)
    return true
  }

  /** Signing out pauses this account’s paired connection on this computer. */
  async signOut(): Promise<void> {
    await this.options.account?.signOut()
    this.accountChanged()
  }

  accountChanged(): void {
    if (!this.link) return
    if (!this.options.account?.who() || this.accountPaused()) {
      this.groupRequest?.abort()
      this.reviewingRecovery?.abort()
      this.returningDevices.clear()
      this.endCloudflareInvitation()
      this.claimingOwner = false
      this.verifyingAccount = undefined
      this.addFromAnother = false
      this.adding = undefined
      this.invite = undefined
      this.rejectActionReplies(new Error('Remote access is paused.'))
      this.closeTerminals()
      this.link.stop()
      this.remote.clear()
      this.hostUpdates.clear()
      this.online.clear()
      this.keys.clear()
      this.taskDelivery.clear()
    } else if (this.standing === 'member' && ((!this.boundAccount && !this.verifyingAccount) || this.link.state === 'off')) {
      void this.connectAccount().catch(() => undefined)
    }
    this.emit('changed')
  }

  private legacyOwner(): boolean {
    const me = this.identity && this.book?.get(this.identity.device)
    return !!me && me.issuer === me.device && this.options.kind === 'computer'
  }

  private accountPaused(): boolean {
    const user = this.options.account?.who()?.user
    return this.boundAccount ? user !== this.boundAccount : (this.legacyBinding || this.legacyOwner()) && !user
  }

  // ---- Joining by invitation (the new device) ---------------------------------------------------------------------------

  /** Ends the invitation this device is joining, if any. */
  cancelInvitation(): void {
    this.endCloudflareInvitation()
    if (this.recoveryNotice && !this.accountPaused()) this.link?.start()
    if (this.standing !== 'member' && !this.options.account?.who()) this.link?.stop()
    this.emit('changed')
  }

  // ---- Inviting and approving a device ---------------------------------------------------------------------------------

  /** Creates a one-time invitation. The secret in its QR code stays off the relay. */
  async openInvite(): Promise<void> {
    const { link, identity, book } = this
    const manages = !!identity && book?.manages(identity.device)
    if (link?.state !== 'member' || link.welcome?.connection !== 'on' || !identity || !book?.trusted(identity.device, this.now)) {
      throw new Error('Connect this device to Togle before creating an invitation.')
    }
    const owner = book.issuers()[0]
    if (!manages && (!owner || !this.connectedDevice(owner.device, 'computer')))
      throw new Error('Keep Togle open and up to date on your managing computer to add a device.')
    if (this.adding && this.adding.stage !== 'added' && this.adding.stage !== 'failed') throw new Error('A device is being added already.')
    const session = randomBytes(16)
    const secret = randomBytes(32).toString('hex').toUpperCase()
    const adding = new Adding(secret, session)
    this.adding = { room: '', adding, stage: 'joining' }
    const pending = this.adding
    this.emit('changed')
    try {
      const { room, expiresAt } = await link.request({ t: 'invite-open', session: session.toString('base64url') })
      const code = room && cloudflareInviteCode(room, secret)
      if (!room || !code || !expiresAt) throw new Error('Togle could not create a pairing invitation.')
      if (link.state !== 'member' || this.adding !== pending) {
        link.say({ t: 'room-close', room })
        return
      }
      pending.room = room
      this.invite = { code, expiresAt, joined: false }
    } catch (error) {
      if (this.adding === pending) this.adding = undefined
      throw error
    } finally {
      this.emit('changed')
    }
  }

  /** Joins an invitation while leaving any saved group untouched until the encrypted welcome arrives. */
  async joinInvitation(value: string, signIn: PairingAccount | undefined = this.options.account): Promise<void> {
    const account = signIn?.who()?.user
    if (!account || !signIn) throw new Error('Sign in with the same Togle account as the device that invited you.')
    const signedIn = () => signIn.who()?.user === account
    const invite = readCloudflareInvite(value)
    let identity = this.identity
    if (!invite || !identity) throw new Error('That isn’t a complete invitation. Copy it again from the other device.')
    if (this.joiningInvite || this.preparingInvitation || this.changingGroup || this.acceptingRecovery) throw new Error('Finish the current device connection first.')
    if (this.standing === 'member' && !this.needsCloudflareInvitation()) throw new Error('This device is already paired.')
    if (this.standing === 'removed' && this.removedDevice === identity.device) {
      const preparation = new AbortController()
      this.preparingInvitation = preparation
      try {
        // Persist which key was removed before saving its replacement. A retry can keep the new key.
        await this.saveBook()
        if (preparation.signal.aborted) return
        identity = makeIdentity()
        await this.options.store.write(FILES.identity, identity)
        this.link?.stop()
        this.identity = identity
        this.deviceSessions?.resetIdentity()
        this.link = this.createLink(identity)
        if (preparation.signal.aborted) return
      } finally { this.preparingInvitation = undefined }
    }
    const { room, secret } = invite
    const link = new CourierLink({
      url: this.options.courier + '/pair', identity, kind: this.options.kind, open: this.options.open, delays: this.options.delays,
      admission: async signal => {
        const token = await signIn.token()
        if (!token || !signedIn()) throw new Error('Sign in with the same Togle account as the device that invited you.')
        return requestCloudflarePair(this.options.courier, room, identity, this.options.kind, token, signal)
      }
    })
    const timer = setTimeout(() => this.endCloudflareInvitation('This invitation expired. Ask for a new one.'), 10 * 60_000)
    timer.unref?.()
    const attempt: NonNullable<Reach['joiningInvite']> = { link, room, account, signedIn, timer }
    this.joiningInvite = attempt
    if (this.recoveryNotice) this.link?.stop()
    this.problem = undefined
    link.on('room-say', (current, data) => {
      if (current !== room || this.joiningInvite !== attempt || !attempt.joining || attempt.committing) return
      const outcome = attempt.joining.receive(data)
      if (outcome.failed) { this.endCloudflareInvitation(outcome.failed); return }
      if (outcome.result) {
        attempt.committing = true
        void this.acceptCloudflarePair(attempt, outcome.result, outcome.say).catch(error => {
          if (this.joiningInvite === attempt) this.endCloudflareInvitation((error as Error).message)
        })
      } else if (outcome.say) link.say({ t: 'room-say', room, data: outcome.say })
    })
    link.on('room-closed', current => {
      if (current === room && this.joiningInvite === attempt && !attempt.committing) this.endCloudflareInvitation('This invitation closed. Ask for a new one.')
    })
    link.on('state', state => {
      if (this.joiningInvite === attempt && attempt.joining && !attempt.committing && state !== 'guest') {
        this.endCloudflareInvitation('The invitation connection closed. Ask for a new one.')
      }
    })
    this.emit('changed')
    try {
      link.start()
      await this.until(() => link.state === 'guest' || link.state === 'refused' || this.joiningInvite !== attempt, 20_000)
      if (this.joiningInvite !== attempt) return
      if (link.state !== 'guest') throw new Error(link.refusal?.message ?? 'Could not open the pairing connection.')
      await link.request({ t: 'invite-join', room }, 15_000, reply => {
        const session = typeof reply.session === 'string' && /^[A-Za-z0-9_-]{22,86}$/.test(reply.session) ? Buffer.from(reply.session, 'base64url') : undefined
        if (reply.room !== room || !session || session.length < 16 || session.length > 64 || !reply.expiresAt || reply.expiresAt <= this.now) {
          throw new Error('This invitation has expired. Ask for a new one.')
        }
        const { device, sign, agree } = identity
        attempt.joining = new Joining(secret, session, { device, sign, agree, kind: this.options.kind, name: this.options.name().slice(0, 60) || 'Computer' })
      })
    } catch (error) {
      if (this.joiningInvite === attempt) this.endCloudflareInvitation((error as Error).message)
      throw error
    }
  }

  private endCloudflareInvitation(problem?: string): void {
    this.preparingInvitation?.abort()
    const attempt = this.joiningInvite
    if (!attempt) return
    this.joiningInvite = undefined
    clearTimeout(attempt.timer)
    attempt.link.say({ t: 'room-close', room: attempt.room })
    attempt.link.stop()
    if (problem) {
      this.problem = problem
      if (this.recoveryNotice && !this.accountPaused()) this.link?.start()
    }
    this.emit('changed')
  }

  private async acceptCloudflarePair(attempt: NonNullable<Reach['joiningInvite']>, welcome: Welcome, confirmation?: string): Promise<void> {
    const book = Book.joined(this.identity!.device, welcome.adder, welcome.book, this.now)
    const me = book?.trusted(this.identity!.device, this.now)
    const credential = me && acceptRelayPass(welcome.relayPass, welcome.adder, me, this.now)
    if (!book || !credential || attempt.link.welcome?.owner !== welcome.adder.device ||
        credential.account !== attempt.account || !attempt.signedIn()) {
      throw new Error('The managing computer’s invitation could not be verified.')
    }
    if (this.book && !this.book.allowsRecovery(welcome.book, welcome.adder, credential.account,
        new URL(relayHttp(this.options.courier)).origin, this.now)) {
      throw new Error('The saved recovery key could not verify this managing computer.')
    }
    // The pass says when the managing computer added this device. Another time than the saved pass names means it was removed
    // and added again. Passes from a managing computer older than that field name none, and then nothing here changes.
    const returning = this.book?.get(this.identity!.device)?.joinedAt === me!.joinedAt
    if (!await this.installCloudflareMembership(book, credential, () => this.joiningInvite === attempt && attempt.signedIn(), undefined, returning)) return
    if (confirmation) attempt.link.say({ t: 'room-say', room: attempt.room, data: confirmation })
    this.endCloudflareInvitation()
    this.link?.start()
    this.emit('changed')
  }

  /**
   * What this device shared and allowed in the group it leaves is cleared here and in what is saved: a server's folder and
   * remote actions, and the Terminal list of any device. The grants it gave go with the pairing they were saved under.
   */
  private forgetSharing(): Promise<void> {
    // In line behind any save of the sharing settings that is under way: that save puts its own values back when it ends, and
    // would put back what this clears.
    this.savingSharing = this.savingSharing.then(() => {
      if (this.options.kind === 'server') this.resetServerSharing()
      this.terminalPeers.clear()
      this.terminalJoined = {}
      this.terminalOwner = undefined
      this.closeTerminals()
    })
    return this.saveSharingSettings({})
  }

  /**
   * Saves the group this device now belongs to. A device that stays in its group keeps what it shared and allowed there.
   * One that joins another group, or that its managing computer removed and added again (`returning` false), starts as a
   * new device: a server with no folder and no remote actions, every device with no grants and no Terminal access given.
   */
  private async installCloudflareMembership(book: Book, credential: RelayPass, current: () => boolean, registration?: string, returning = true): Promise<boolean> {
    const account = this.options.kind === 'server' ? undefined : credential.account
    const sameGroup = returning && this.book?.issuers()[0]?.device === book.issuers()[0]?.device
    // Saved before the new membership is, so a restart in between finds nothing to bring back.
    if (!sameGroup) await this.forgetSharing()
    const sharingKey = this.options.kind === 'server' ? (sameGroup ? this.sharingKey : randomBytes(16).toString('base64url')) : undefined
    const deviceAccessScope = sameGroup ? this.deviceAccessScope : randomBytes(16).toString('hex')
    const savedRegistration = registration ?? (sameGroup ? this.serverRegistration : undefined)
    await this.writeBook({ standing: 'member', account: account ?? null, book: book.data(), deviceAccessScope,
      relayPass: credential, ...(sharingKey ? { sharingKey } : {}),
      ...(savedRegistration ? { serverRegistration: savedRegistration } : {}) })
    if (!current()) return false
    if (!sameGroup) {
      this.remote.clear()
      this.online.clear()
      this.taskDelivery.clear()
      this.resetTaskPeers()
    }
    this.serverRegistration = savedRegistration
    this.sharingKey = sharingKey
    this.boundAccount = account
    this.legacyBinding = false
    this.relayPass = credential
    this.admissionDenied = false
    this.recoveryNotice = undefined
    this.deviceAccessScope = deviceAccessScope
    this.book = book
    this.standing = 'member'
    this.problem = undefined
    this.deviceSessions?.disconnect()
    this.keys.clear()
    return true
  }

  private addingState(current: NonNullable<Reach['adding']>): NonNullable<ReachState['adding']> {
    const { candidate, message, stage, alreadyPaired } = current
    if (!candidate) return { stage, message }
    return {
      stage, message, alreadyPaired, name: candidate.name, role: candidate.kind, device: candidate.device,
      canShareAccess: this.canShareAccessWith(current)
    }
  }

  /** A device that is new here, and not a server, can be added with this computer's access. */
  private canShareAccessWith(current: NonNullable<Reach['adding']>): boolean {
    return !!current.candidate && !current.alreadyPaired && current.candidate.kind !== 'server'
  }

  /** Approves the device shown on the add screen, with optional permissions on this computer. */
  async confirmAdd(device?: string, shareAccess = false): Promise<void> {
    const { identity, book, link } = this
    if (!identity || !book?.trusted(identity.device, this.now) || !link) throw new Error('Connect this device to Togle before approving a device.')
    const manages = book.manages(identity.device)
    const current = this.adding
    if (!current?.adding || current.stage !== 'confirm' || !current.candidate) throw new Error('There is no device waiting to be added.')
    const { candidate, adding } = current
    if (device !== undefined && device !== candidate.device) throw new Error('Review the device shown before adding it.')
    if (shareAccess && !this.canShareAccessWith(current)) throw new Error('Sharing access is unavailable for this device.')
    const admission = link.welcome
    const stillAdding = () => this.adding === current && current.stage === 'adding' && this.book === book && this.link === link &&
      link.state === 'member' && link.welcome === admission
    current.stage = 'adding'
    this.emit('changed')
    try {
      const owner = book.issuers()[0]
      const newMembership = !current.alreadyPaired
      const pairedBy = shareAccess ? identity.device : undefined
      const welcome = manages
        ? await this.enrollDevice(candidate, stillAdding, { pairedBy, newMembership })
        : this.checkedPairWelcome(candidate, owner, await this.pairingApproval.request(current.room, () =>
          this.send(owner.device, { kind: 'pair-approval', room: current.room, candidate })))
      if (!stillAdding()) return
      if (!welcome) throw new Error('The managing computer could not verify this device. Try a new invitation.')
      if (manages && newMembership && this.access.offers('control', candidate.kind)) {
        if (!shareAccess) {
          await this.setDeviceControl(candidate.device, false, stillAdding)
        } else if (!this.actOnThis) {
          try {
            await this.setDeviceControl(candidate.device, true, stillAdding)
          } catch {
            current.message = 'Turn on Allow control beside this device to enable task controls and Chat replies.'
          }
        }
        if (!stillAdding()) return
      }
      link.say({ t: 'room-say', room: current.room, data: adding.welcome(welcome) })
      if (manages) await this.sendBookToAll()
    } catch (error) {
      if (!stillAdding()) return
      current.stage = 'failed'
      current.message = (error as Error).message
      link.say({ t: 'room-close', room: current.room })
    }
    this.emit('changed')
  }

  cancelAdd(): void {
    this.pairingApproval.cancel()
    const current = this.adding
    if (current && current.stage !== 'added' && current.stage !== 'failed') {
      if (current.adding) this.link?.say({ t: 'room-say', room: current.room, data: current.adding.refuse() })
      this.link?.say({ t: 'room-close', room: current.room })
    }
    this.adding = undefined
    this.invite = undefined
    this.emit('changed')
  }

  private checkedPairWelcome(candidate: Candidate, owner: Pass, value: unknown): Welcome | undefined {
    const welcome = value as Welcome | undefined
    const pass = welcome?.pass
    if (isPass(pass) && isPass(welcome?.adder) && welcome.adder.device === owner.device &&
        pass.device === candidate.device && pass.sign === candidate.sign && pass.agree === candidate.agree && pass.role === candidate.kind &&
        passHolds(pass, [owner], this.now) && acceptRelayPass(welcome.relayPass, owner, pass, this.now)) return welcome
  }

  private changeMembership<T>(change: () => Promise<T>): Promise<T> {
    const changed = this.changingMembership.then(change)
    this.changingMembership = changed.catch(() => undefined)
    return changed
  }

  private enrollDevice(candidate: Candidate, current: () => boolean,
    { pairedBy, room, newMembership }: { pairedBy?: string; room?: string; newMembership?: boolean }): Promise<Welcome> {
    const { identity, book, link } = this
    return this.changeMembership(async () => {
      if (!identity || !link || !book?.manages(identity.device) || !current()) throw new Error('The invitation closed.')
      if (room && book.wasRemoved(candidate.device)) throw new Error('Approve this previously removed device on your managing computer.')
      await link.request({ t: 'enroll', device: candidate.device, sign: candidate.sign, agree: candidate.agree, kind: candidate.kind,
        ...(room ? { room, approvedBy: pairedBy } : {}) })
      if (!current()) throw new Error('The invitation closed.')
      // The approval screen fixes the membership being reviewed before the relay replies.
      const previous = newMembership ? undefined : book.get(candidate.device)
      const parent = previous ? previous.pairedBy : pairedBy
      // A device this computer still lists keeps the time it joined. One it does not have, or removed, joins now.
      const joinedAt = previous ? previous.joinedAt : this.now
      const pass = issuePass(identity, {
        device: candidate.device, sign: candidate.sign, agree: candidate.agree, name: candidate.name, role: candidate.kind,
        ...(candidate.presence ? { presence: candidate.presence } : {}), ...(candidate.kind === 'phone' ? { starts: false } : {}),
        ...(parent ? { pairedBy: parent } : {}), ...(joinedAt !== undefined ? { joinedAt } : {})
      }, this.now)
      if (!book.add(pass, this.now)) throw new Error('The new device’s pass could not be verified.')
      await this.saveBook()
      if (!current()) throw new Error('The invitation closed.')
      const { book: roster, relayPass } = this.bookNote(pass)
      return { pass, adder: book.get(identity.device)!, book: roster, ...(relayPass ? { relayPass } : {}) }
    })
  }

  private async approveDelegatedPair(peer: Pass, note: Extract<PairingApprovalNote, { kind: 'pair-approval' }>): Promise<void> {
    const { identity, book, link } = this
    if (!identity || !book?.manages(identity.device) || !isCloudflareInvite(note.room) || !isCandidate(note.candidate)) return
    const admission = link?.welcome
    const current = () => this.book === book && this.link === link && link?.welcome === admission &&
      this.connectedDevice(peer.device, peer.role) && !this.accountPaused() && !this.legacyBinding
    let welcome: Welcome
    try {
      welcome = await this.enrollDevice(note.candidate, current, { pairedBy: peer.device, room: note.room })
    } catch (error) {
      if (current()) await this.send(peer.device, { kind: 'pair-decision', room: note.room, error: (error as Error).message })
      return
    }
    if (current()) {
      await Promise.all([this.send(peer.device, { kind: 'pair-decision', room: note.room, welcome }), this.sendBookToAll()])
      this.emit('changed')
    }
  }

  // ---- The group ------------------------------------------------------------------------------------------------------

  /** A device, then every device that was added from it with its access, and from those. Removing the first removes them all. */
  private branchOf(book: Book, device: string): string[] {
    const branch = new Set([device])
    for (const parent of branch) for (const pass of book.list()) {
      if (pass.pairedBy === parent && pass.device !== this.identity?.device) branch.add(pass.device)
    }
    return [...branch]
  }

  /** Removes a device from the person's devices, at this computer. Other computers stop accepting it as they hear. */
  remove(device: string): Promise<void> {
    return this.changeMembership(async () => {
      const { identity, book, link } = this
      if (this.options.kind !== 'computer' || this.standing !== 'member' || !identity || !book || !link)
        throw new Error('Remove a device at a computer that is one of your devices.')
      if (device === identity.device) throw new Error('This is the computer you are on.')
      if (!book.get(device)) throw new Error('That device is not one of yours.')
      if (!book.manages(identity.device)) throw new Error('Remove devices on the computer that manages this group.')

      // Revoke descendants first so a partial failure can be retried from the original device.
      const branch = this.branchOf(book, device)
      try {
        for (const member of branch.reverse()) {
          if (this.book !== book || this.link !== link) throw new Error('The device group changed. Try again in Devices.')
          await link.request({ t: 'forget', device: member })
          if (this.book !== book || this.link !== link) throw new Error('The device group changed. Try again in Devices.')
          book.remove(identity, member, this.now)
          this.taskDelivery.forget(member)
          void this.outbox.discard(member).catch(() => undefined)
          this.remote.delete(member)
          this.hostUpdates.delete(member)
          this.resetTaskPeer(member)
          this.keys.delete(member)
          this.deviceSessions?.disconnect(member)
          await this.saveBook()
          if (this.terminalPeers.has(member)) await this.setTerminalAccess(member, false)
        }
      } finally {
        if (this.book === book) {
          this.checkRemoteRequests()
          await this.pruneDeviceAccess()
          await this.sendBookToAll()
          this.emit('changed')
        }
      }
    })
  }

  async setActOnThis(on: boolean): Promise<void> {
    await this.saveSharingSettings({ actOnThis: on })
  }

  setChatAccess(device: string, on: boolean): Promise<void> {
    return this.saveDeviceAccess('chat', { device, on })
  }

  setControlAccess(device: string, on: boolean): Promise<void> {
    return this.saveDeviceAccess('control', { device, on })
  }

  /** Apply the device's control switch. Chat needs control, so grant Chat first and revoke control first. */
  setDeviceControl(device: string, on: boolean, authorized?: () => boolean): Promise<void> {
    const role = this.book?.trusted(device, this.now)?.role
    const change = { device, on, resumePausedDesktop: true }
    if (!role || !this.access.offers('chat', role)) return this.saveDeviceAccess('control', change, authorized)
    return this.saveDeviceAccess(controlPermissions(on), change, authorized)
  }

  setUsageAccess(device: string, on: boolean): Promise<void> {
    return this.saveDeviceAccess('usage', { device, on })
  }

  private async loadDeviceAccess(legacy: boolean): Promise<void> {
    const book = this.book
    const owner = this.managingDesktop()
    if (!book || !owner) return
    await Promise.all(DEVICE_ACCESS_KINDS.map(async kind => {
      const file = DEVICE_ACCESS_FILES[kind]
      const saved = await this.options.store.read<DeviceAccess>(file).catch(() => undefined)
      if (saved && saved.owner === owner && (saved.scope ?? null) === this.deviceAccessScope &&
        Array.isArray(saved.devices) && saved.devices.every(isDeviceId) &&
        (saved.blocked === undefined || (Array.isArray(saved.blocked) && saved.blocked.every(isDeviceId))) &&
        (saved.joined === undefined || joinedTimes(saved.joined))) {
        this.deviceAccess[kind] = saved
        if (saved.joined === undefined) {
          // A list saved before it kept the times belongs to the devices as this device last knew them. That is written down once.
          const access = { ...saved, joined: this.joinedNow([...saved.devices, ...(saved.blocked ?? [])]) }
          this.deviceAccess[kind] = access
          await this.options.store.write(file, access).catch(() => undefined)
        }
      } else if (legacy && saved === null && kind !== 'usage') {
        // Freeze the permissions inherited by the old roster before connecting to the relay.
        const devices = book.list()
          .filter(peer => peer.device !== this.identity?.device && this.access.offers(kind, peer.role))
          .map(peer => peer.device)
        const access = { owner, devices, joined: this.joinedNow(devices) }
        await this.options.store.write(file, access).then(() => { this.deviceAccess[kind] = access }, () => undefined)
      }
    }))
  }

  /** Wait for a Terminal grant already being saved, then drop grants whose control was revoked, including inherited control. */
  private async pruneTerminalAccess(book: Book): Promise<void> {
    await this.savingSharing
    if (this.book !== book) throw new Error('The device group changed. Open Devices and try again.')
    if ([...this.terminalPeers].some(device => !this.access.holds('control', device) ||
        (book.get(device)?.role === 'phone' && !this.access.holds('chat', device))))
      await this.saveSharingSettings({ expectedBook: book, pruneTerminal: true })
  }

  private saveDeviceAccess(kind: DeviceAccessKind | DeviceAccessKind[], change?: { device: string; on: boolean; resumePausedDesktop?: boolean; approvedTerminal?: boolean },
    authorized?: () => boolean): Promise<void> {
    const kinds = typeof kind === 'string' ? [kind] : kind
    const book = this.book
    const update = this.savingDeviceAccess.then(async () => {
      const owner = this.managingDesktop()
      if (!owner || !book || book !== this.book) throw new Error('The device group changed. Open Devices and try again.')
      // What is set for a device is set for the device as it is checked here. A pass that arrives between two of the writes
      // below does not change which membership that is.
      let setUnder: number | undefined
      if (change) {
        if (!this.link) throw new Error('Wait for Devices to load before changing access.')
        const peer = book.trusted(change.device, this.now)
        if (!peer || peer.device === this.identity?.device || !kinds.every(kind => this.access.offers(kind, peer.role)) ||
          this.standing !== 'member' || this.accountPaused() || this.legacyBinding) throw new Error('Choose a paired desktop or phone.')
        setUnder = peer.joinedAt
      }
      const previousChat = this.access.grants('chat')
      const changed = new Set<DeviceAccessKind>()
      const grantFromPausedDesktop = change?.on && change.resumePausedDesktop && this.options.kind === 'computer' && !this.actOnThis
      // Older builds and interrupted revocations can leave a Terminal grant behind an off switch.
      if (change?.on && kinds.includes('control') && !change.approvedTerminal) await this.pruneTerminalAccess(book)
      try {
        for (const kind of kinds) {
          if (authorized && !authorized()) throw new Error(HOST_PHONE_ACCESS_UNAVAILABLE)
          const saved = this.access.grants(kind)
          if (!change && !saved) continue
          // A desktop-wide pause previously made every device view-only. Only restore the grant the person turns on now.
          const paused = grantFromPausedDesktop && kind === 'control'
          const devices = new Set(paused ? [] : saved?.devices.filter(device => book.get(device)))
          const blocked = new Set(paused ? book.list().filter(peer => peer.device !== this.identity?.device).map(peer => peer.device)
            : saved?.blocked?.filter(device => book.get(device)))
          if (change?.on) {
            devices.add(change.device)
            blocked.delete(change.device)
          } else if (change) {
            devices.delete(change.device)
            if (kind !== 'usage') blocked.add(change.device)
          }
          // Each device on the list holds the grant now, or is turned off now, so the time its pass names now is the time that counts for.
          const joined = this.joinedNow([...devices, ...blocked])
          if (change && (devices.has(change.device) || blocked.has(change.device))) {
            if (setUnder === undefined) delete joined[change.device]
            else joined[change.device] = setUnder
          }
          const access: DeviceAccess = { owner, devices: [...devices], ...(blocked.size ? { blocked: [...blocked] } : {}),
            ...(this.deviceAccessScope ? { scope: this.deviceAccessScope } : {}), joined }
          await this.options.store.write(DEVICE_ACCESS_FILES[kind], access)
          if (book !== this.book) throw new Error('The device group changed. Open Devices and try again.')
          this.deviceAccess[kind] = access
          changed.add(kind)
          if (paused) await this.saveSharingSettings({ actOnThis: true, expectedBook: book, resetTerminal: true })
          if (kind === 'control' || kind === 'chat') {
            this.checkTerminals()
            if (change && !change.on) await this.pruneTerminalAccess(book)
          }
        }
      } catch (error) {
        if (change?.on && kinds.length > 1 && changed.has('chat') && !changed.has('control') && book === this.book) {
          const restored = await this.options.store.write(DEVICE_ACCESS_FILES.chat, previousChat ?? null).then(() => true, () => false)
          if (restored && book === this.book) {
            if (previousChat) this.deviceAccess.chat = previousChat
            else delete this.deviceAccess.chat
          }
        }
        throw error
      } finally {
        if (changed.size) {
          this.tasksChanged()
          this.emit('changed')
        }
      }
    })
    this.savingDeviceAccess = update.catch(() => undefined)
    return update
  }

  /**
   * Writes a saved list again when it names a device that no longer holds what the list says: one that was removed, or was
   * added again since. The rules already answer without it. Writing tidies what is saved and tells the other devices.
   */
  private async pruneDeviceAccess(): Promise<void> {
    for (const kind of DEVICE_ACCESS_KINDS) {
      const saved = this.deviceAccess[kind]
      const access = this.access.grants(kind)
      if (saved && access && (access !== saved ||
          [...access.devices, ...(access.blocked ?? [])].some(device => this.book?.wasRemoved(device)))) {
        await this.saveDeviceAccess(kind).catch(() => undefined)
      }
    }
  }

  async setTerminalAccess(device: string | undefined, on: boolean, workFolder?: string): Promise<void> {
    const target = device ?? this.managingDesktop()
    if (!this.options.tasks?.terminal || !target || !isDeviceId(target) || target === this.identity?.device)
      throw new Error('Choose a paired desktop.')
    if (on && (this.standing !== 'member' || this.book?.trusted(target, this.now)?.role !== 'computer')) throw new Error('Choose a paired desktop.')
    const folder = this.sharesAllSessions() && workFolder && path.isAbsolute(workFolder) ? path.resolve(workFolder) : undefined
    if (on && (!this.access.mayControl(target) || (!folder && !this.access.sharingFolder()))) throw new Error('Choose a work folder and enable remote control for this desktop first.')
    await this.saveSharingSettings({
      ...(on && folder ? { sharedFolder: folder, shareSubfolders: true } : {}),
      expectedBook: this.book,
      terminalAccess: { device: target, on, ...(on ? { revision: this.sharingRevision } : {}) }
    })
  }

  private sharesAllSessions(): boolean {
    return this.options.kind === 'computer'
  }

  async setSharedFolder(folder: string | null, options: {
    includeSubfolders?: boolean
    includeTerminal?: boolean
    includeTerminalHistory?: boolean
    actOnThis?: boolean
    managingControl?: string
    managingTerminal?: { device: string; on: boolean }
  } = {}): Promise<void> {
    if (folder !== null && !path.isAbsolute(folder)) throw new Error('Choose a local folder to share.')
    const { managingControl } = options
    const book = this.book
    if (managingControl && (this.options.kind !== 'server' || !folder || !options.actOnThis || managingControl !== this.managingDesktop())) {
      throw new Error('Choose whether to allow remote control for the managing desktop.')
    }
    const shareTerminalSessions = folder !== null && this.options.kind === 'server' && options.includeTerminal === true
    await this.saveSharingSettings({
      sharedFolder: folder === null ? null : path.resolve(folder),
      shareSubfolders: folder !== null && options.includeSubfolders === true,
      shareTerminalSessions,
      shareTerminalHistory: this.options.kind === 'computer' ? options.includeTerminalHistory
        : shareTerminalSessions && options.includeTerminalHistory === true,
      actOnThis: folder === null && this.options.kind === 'server' ? false : options.actOnThis,
      ...(options.managingTerminal ? { terminalAccess: { ...options.managingTerminal, managingOnly: true } } : {})
    })
    if (managingControl) {
      if (book !== this.book) throw new Error('The managing desktop changed. Run setup again to confirm remote control.')
      if (this.access.offers('chat', 'computer') && !this.access.grants('chat')) await this.setChatAccess(managingControl, true)
      if (book !== this.book) throw new Error('The managing desktop changed. Run setup again to confirm remote control.')
      await this.saveDeviceAccess('control', { device: managingControl, on: true,
        approvedTerminal: options.managingTerminal?.device === managingControl && options.managingTerminal.on })
    }
  }

  private saveSharingSettings(change: Omit<SharingSettings, 'sharedFolder'> & {
    sharedFolder?: string | null
    expectedBook?: Book
    terminalAccess?: { device: string; on: boolean; managingOnly?: true; revision?: number; phone?: true; authorized?: () => boolean }
    pruneTerminal?: true
    resetTerminal?: true
  }): Promise<void> {
    const book = this.book
    const scopedServer = this.options.kind === 'server'
    const groupChanged = (): void => {
      if (scopedServer && book !== this.book) throw new Error('This server’s device group changed. Open setup again.')
      if (change.expectedBook && change.expectedBook !== this.book) throw new Error('The device group changed. Open Devices and try again.')
    }
    const save = this.savingSharing.then(async () => {
      groupChanged()
      const actOnThis = change.actOnThis ?? this.actOnThis
      const sharedFolder = change.sharedFolder === undefined ? this.sharedFolder : change.sharedFolder ?? undefined
      const shareSubfolders = change.shareSubfolders ?? this.shareSubfolders
      const shareTerminalSessions = change.shareTerminalSessions ?? this.shareTerminalSessions
      const shareTerminalHistory = (this.options.kind === 'computer' ? !!sharedFolder : shareTerminalSessions) &&
        (change.shareTerminalHistory ?? (sharedFolder === this.sharedFolder && this.terminalHistoryScope !== undefined &&
          (scopedServer || this.terminalHistoryScope === this.deviceAccessScope)))
      const terminalHistoryScope = shareTerminalHistory ? this.deviceAccessScope : undefined
      const owner = this.managingDesktop()
      // Only an explicit approval in this setup applies to a different project or a wider work folder.
      const sameScope = sharedFolder && sharedFolder === this.sharedFolder && (!shareSubfolders || this.shareSubfolders)
      const terminalPeers = new Set(!sameScope || change.resetTerminal || this.terminalOwner !== owner
        ? [] : [...this.terminalPeersNow()].filter(device => !this.book?.wasRemoved(device) &&
          (!change.pruneTerminal || this.access.holds('control', device) &&
            (book?.get(device)?.role !== 'phone' || this.access.holds('chat', device)))))
      const access = change.terminalAccess
      if (access?.managingOnly && (this.options.kind !== 'server' || !this.options.tasks?.terminal || access.device !== owner))
        throw new Error('The managing desktop changed. Run setup again to confirm Terminal access.')
      if (access?.phone && (!access.authorized?.() || (access.on && !this.access.holds('chat', access.device))))
        throw new Error(HOST_PHONE_ACCESS_UNAVAILABLE)
      if (access?.on) {
        if (!owner || book !== this.book || this.standing !== 'member' ||
          this.book?.trusted(access.device, this.now)?.role !== (access.phone ? 'phone' : 'computer') ||
          !actOnThis || !sharedFolder || (!access.managingOnly &&
            (access.revision !== this.sharingRevision || !this.access.mayControl(access.device)))) throw new Error('Remote terminal access is unavailable.')
        terminalPeers.add(access.device)
      } else if (access) terminalPeers.delete(access.device)
      if (scopedServer && (actOnThis || sharedFolder) && this.standing !== 'member') throw new Error('Approve this server on your managing computer first.')
      const terminalJoined = this.joinedNow(terminalPeers)
      await this.options.store.write(FILES.settings, {
        actOnThis, sharedFolder,
        ...(shareSubfolders ? { shareSubfolders } : {}),
        ...(shareTerminalSessions ? { shareTerminalSessions } : {}),
        ...(shareTerminalHistory ? { shareTerminalHistory } : {}),
        ...(this.options.kind === 'computer' && terminalHistoryScope !== undefined ? { terminalHistoryScope } : {}),
        ...(terminalPeers.size ? { terminalPeers: [...terminalPeers], terminalOwner: owner, terminalJoined } : {}),
        ...(this.sharingKey ? { sharingKey: this.sharingKey } : {})
      })
      groupChanged()
      this.actOnThis = actOnThis
      this.sharedFolder = sharedFolder
      this.shareSubfolders = shareSubfolders
      this.shareTerminalSessions = shareTerminalSessions
      this.terminalHistoryScope = terminalHistoryScope
      this.terminalPeers = terminalPeers
      this.terminalJoined = terminalJoined
      this.terminalOwner = terminalPeers.size ? owner : undefined
      this.sharingRevision++
      this.checkTerminals()
      this.tasksChanged()
      this.emit('changed')
    })
    this.savingSharing = save.catch(() => undefined)
    return save
  }

  /** Share the first change right away and combine changes that arrive between snapshots. */
  tasksChanged(visibilityChanged = false): void {
    if (visibilityChanged && this.sharesAllSessions()) {
      this.sharingRevision++
      this.checkTerminals()
    }
    this.shareTasks(true)
    this.chatHost.changed()
  }

  /** Sends an action to the device that owns the task and waits for its receipt. */
  async act(device: string, act: RemoteAct): Promise<PhoneDelivery | undefined> {
    return (await this.requestAct(device, act)).delivery
  }

  private sharedReplyTarget(device: string, task: string): boolean {
    const host = this.remote.get(device)
    return !!host && host.role !== 'phone' && host.canAct === true && host.desktopReports === true &&
      host.tasks.some(item => item.key === task && item.mine && item.canSend === true)
  }

  private canQueueReply(device: string, task: string): boolean {
    return this.options.kind === 'computer' && this.standing === 'member' && !this.accountPaused() && !this.legacyBinding &&
      !this.deviceSessions?.updateRequired(device) && !!this.book?.trusted(device, this.now) && this.sharedReplyTarget(device, task)
  }

  private queuedReplyReadiness(device: string, task: string): 'ready' | 'wait' | 'denied' {
    if (this.book?.wasRemoved(device)) return 'denied'
    if (this.accountPaused() || this.legacyBinding) return 'wait'
    if (!this.connectedDevice(device, 'server') && !this.connectedDevice(device, 'computer')) return 'wait'
    if (!this.receivedReports.has(device)) return 'wait'
    return this.sharedReplyTarget(device, task) ? 'ready' : 'denied'
  }

  queueReply(device: string, message: Extract<RemoteAct, { what: 'send-message' }>): Promise<void> {
    if (!this.canQueueReply(device, message.task)) {
      throw new Error('This device is not accepting replies for that session.')
    }
    return this.outbox.add(device, message)
  }

  async sendReply(device: string, message: Extract<RemoteAct, { what: 'send-message' }>): Promise<RemoteReplyResult> {
    const allowed = () => this.canQueueReply(device, message.task) &&
      (this.link?.state === 'connecting' || (this.link?.state === 'member' && this.link.welcome?.connection === 'on'))
    if (message.attachments !== undefined || !allowed()) throw new Error('This device is not accepting messages for that session.')

    let began = message.createdAt
    if (this.queuedReplyReadiness(device, message.task) === 'ready' && this.outbox.list(device, message.task).every(reply => reply.state === 'failed')) {
      began ??= this.now
      try {
        const { delivery } = await this.requestAct(device, { ...message, createdAt: began })
        if (delivery !== 'sent' && delivery !== 'queued') throw new RemoteReplyRefused('Check the conversation for your message.')
        return delivery
      } catch (error) {
        const unconfirmed = error instanceof RemoteActionUnconfirmed || (error instanceof CourierError && error.code === 'later')
        if (!unconfirmed || !allowed()) throw error
      }
    }
    await this.outbox.add(device, message, began)
    return 'waiting'
  }

  queuedReplies(device?: string, task?: string) {
    return this.replyOutbox().queued.filter(reply => (!device || reply.device === device) && (!task || reply.task === task))
  }

  replyOutbox(): ReplyOutboxSnapshot {
    if (this.options.kind !== 'computer' || this.standing !== 'member' || this.accountPaused() || this.legacyBinding)
      return { queued: [], confirmations: [] }
    const known = ({ device }: { device: string }) => this.book?.get(device) && !this.book.wasRemoved(device)
    return { queued: this.outbox.list().filter(known), confirmations: this.outbox.confirmations().filter(known) }
  }

  cancelQueuedReply(device: string, id: string): Promise<void> {
    return this.outbox.remove(device, id)
  }

  async sendFiles(device: string, act: Extract<RemoteAct, { what: 'send-message' }>, files: FileInput[], check?: () => void): Promise<PhoneDelivery | undefined> {
    const host = this.remote.get(device)
    if (this.options.kind !== 'computer' || !host?.attachments || host.canAct !== true || !host.tasks.some(task => task.key === act.task && task.canSend))
      throw new Error('This device isn’t accepting attachments for this session.')
    const offers = await this.uploadFiles(device, act.task, act.id, files)
    check?.()
    return this.act(device, { ...act, attachments: offers })
  }

  async terminalFiles(device: string, task: string, files: FileInput[]): Promise<string[]> {
    const host = this.remote.get(device)
    if (this.options.kind !== 'computer' || !host?.fileActions || !host.tasks.some(item => item.key === task && item.remoteTerminal))
      throw new Error('This device isn’t accepting files in Terminal.')
    const id = randomBytes(12).toString('hex')
    const offers = await this.uploadFiles(device, task, id, files, 'terminal')
    const { paths } = await this.requestAct(device, { what: 'attachment-terminal', task, id, files: offers })
    if (!Array.isArray(paths) || paths.length !== offers.length || !paths.every(file => typeof file === 'string' && file.length <= 2_000 &&
      /^(?:[A-Za-z]:[\\/]|\/)/.test(file) && !/[\x00-\x1f\x7f-\x9f]/.test(file))) throw new Error('Couldn’t read the uploaded file paths.')
    return paths
  }

  private async uploadFiles(device: string, task: string, id: string, files: FileInput[], scope?: AttachmentScope): Promise<FileOffer[]> {
    if (!attachmentId(id) || !Array.isArray(files) || !files.length || files.length > ATTACHMENT_COUNT ||
        files.some(file => !file || typeof file.name !== 'string' || !(file.bytes instanceof Uint8Array)) ||
        files.reduce((sum, file) => sum + file.bytes.byteLength, 0) > ATTACHMENT_BYTES)
      throw new Error('Attach up to 8 files and 16 MB per message.')
    const offers = files.map(file => ({ name: attachmentName(file.name), size: file.bytes.byteLength, digest: fileDigest(file.bytes) }))
    const target = { task, id, ...(scope ? { scope } : {}) }
    const transfer = randomBytes(12).toString('hex')
    const { attachmentTransfer, attachmentBinary, largeAttachmentChunks } = await this.requestAct(device, {
      what: 'attachment-begin', ...target, files: offers, transfer, binary: true, largeChunks: true
    })
    // The echo confirms that the host accepts chunks by offset for this attempt.
    const parallel = attachmentTransfer === transfer
    const binary = parallel && attachmentBinary === true
    const chunkSize = binary && largeAttachmentChunks === true ? LARGE_ATTACHMENT_CHUNK : ATTACHMENT_CHUNK
    const chunks: { file: number; offset: number; bytes: Buffer }[] = []
    for (const [file, { bytes }] of files.entries()) {
      const buffer = Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength)
      for (let offset = 0; offset < buffer.length; offset += chunkSize)
        chunks.push({ file, offset, bytes: buffer.subarray(offset, offset + chunkSize) })
    }
    let next = 0
    let failed = false
    const allowed = () => !failed
    const send = async (): Promise<void> => {
      while (allowed() && next < chunks.length) {
        const { file, offset, bytes } = chunks[next++]
        await this.requestAttachmentChunk(device, { what: 'attachment-chunk', ...target, file, offset,
          data: binary ? bytes : bytes.toString('base64url'), ...(parallel ? { transfer } : {}) }, allowed)
      }
    }
    try {
      await Promise.all(Array.from({ length: Math.min(parallel ? ATTACHMENT_REQUESTS_AT_ONCE : 1, chunks.length) }, send))
    } catch (error) {
      failed = true
      throw error
    }
    return offers
  }

  async readPicture(device: string, task: string, picture: string): Promise<string | null> {
    if (!pictureId(picture)) return null
    const allowed = () => this.canReadSession(device, task) && this.remote.get(device)?.attachments === true
    return readChatPicture(allowed, async (offset, largeChunks, current) => {
      const reply = await this.requestAttachmentChunk(device, { what: 'attachment-picture', task, picture, offset, binary: true,
        ...(largeChunks ? { largeChunks: true } : {}) }, current)
      return reply?.picture
    })
  }

  private async requestAttachmentChunk(device: string, act: Extract<AttachmentAction<AttachmentData>, { what: 'attachment-picture' | 'attachment-chunk' }>,
    allowed: () => boolean): Promise<ActResult | undefined> {
    // Uploads and previews on this device share the request limit.
    while (allowed()) {
      if (this.attachmentRequests.size >= ATTACHMENT_REQUESTS_AT_ONCE) {
        await Promise.race(this.attachmentRequests)
        continue
      }
      const now = performance.now()
      const starts = this.attachmentRequestTimes
      while (starts.length && now - starts[0] >= 1_000) starts.shift()
      if (starts.length >= ATTACHMENT_REQUESTS_PER_SECOND) {
        await wait(starts[0] + 1_000 - now)
        continue
      }
      starts.push(now)
      const request = this.requestAct(device, act)
      const finish = (): void => { this.attachmentRequests.delete(settled) }
      const settled = request.then(finish, finish)
      this.attachmentRequests.add(settled)
      return request
    }
  }

  async startRemoteTask(device: string, act: RemoteStart, files?: FileInput[]): Promise<string> {
    const host = this.remote.get(device)
    if (this.options.kind !== 'computer' || host?.start?.token !== act.token)
      throw new Error('The host’s shared project or Terminal access changed. Choose the device again.')
    if (files?.length) {
      if (!host.fileActions) throw new Error('Update the receiving device to attach files to new tasks.')
      const attachments = await this.uploadFiles(device, act.token, act.id, files, 'start')
      act = { ...act, attachments }
    }
    try {
      const { startedTask } = await this.requestAct(device, act)
      if (!startedTaskKey(startedTask)) throw new RemoteStartUnconfirmed()
      return startedTask
    } catch (error) {
      if (host.start.startReceipts === true && !(error instanceof RemoteReplyRefused)) throw new RemoteStartUnconfirmed()
      throw error
    }
  }

  async checkRemoteStart(device: string, id: string): Promise<string | undefined> {
    const offer = this.remote.get(device)?.start
    if (this.options.kind !== 'computer' || offer?.startReceipts !== true || !attachmentId(id)) return
    const { startedTask } = await this.requestAct(device, { what: 'check-start', token: offer.token, id })
    if (startedTaskKey(startedTask)) return startedTask
  }

  async remoteAgentSetup(device: string, request: AgentSetupRequest): Promise<string | undefined> {
    const unavailable = 'Agent setup is unavailable on this device.'
    if (!setupRequest(request)) throw new Error(unavailable)
    const { action, id, token, runner } = request
    const live = () => {
      const host = this.remote.get(device)
      return this.terminalLink(device) && host?.canAct === true && !host.updateRequired &&
        host.start?.token === token && host.start.setup
        ? host.start : undefined
    }
    const start = live()
    if (!start?.setup) throw new Error(unavailable)
    if (request.action === 'rename') {
      if (!start.setup.rename || !start.agents.some(a => a.runner === runner && a.profile)) throw new Error(unavailable)
      await this.requestAct(device, { what: 'agent-setup', action: 'rename', name: request.name, id, token, runner })
      return
    }
    if (request.action === 'upgrade') {
      const plan = start.setup.upgrades?.find(item => sameUpgrade(item,request.plan))
      if (!plan) throw new Error(upgradeChanged)
      const { setupRunner } = await this.requestAct(device, { what:'agent-setup', action:'upgrade', id, token, runner, plan })
      if (!live() || !validSetupSelection(request,setupRunner)) throw new Error(unavailable)
      return setupRunner
    }
    if (action === 'install' || action === 'add') {
      const agents = action === 'install' ? start.setup.install : start.setup.profiles
      if (!setupAgent(runner) || !agents.includes(runner)) throw new Error(unavailable)
      const { setupRunner } = await this.requestAct(device, { what: 'agent-setup', action, id, token, runner })
      if (!live() || !validSetupSelection(request, setupRunner)) throw new Error(unavailable)
      return setupRunner
    }
    if (!start.setup.claude || !start.agents.some(a => a.runner === runner)) throw new Error(unavailable)
    if (action === 'submit' || action === 'cancel') {
      await this.requestAct(device, { what: 'agent-setup', action, id, token, runner,
        ...(request.action === 'submit' ? { code: request.code } : {}) } as AgentSetupAction)
      return
    }
    const open = this.options.openAgentBrowser
    if (!open || !start.agents.some(a => a.runner === runner && a.login?.state === 'signed-out')) throw new Error(unavailable)
    try {
      const { claudeAuthUrl } = await this.requestAct(device, { what: 'agent-setup', action: 'sign-in', id, token, runner })
      if (!live()?.setup?.claude || !claudeAuthorization(claudeAuthUrl)) throw new Error()
      await open(claudeAuthUrl)
    } catch {
      if (live()) await this.requestAct(device, { what: 'agent-setup', action: 'cancel', id, token, runner }).catch(() => undefined)
      throw new Error('Could not open Claude Code sign-in.')
    }
  }

  async remoteCodexLogin(device: string, request: CodexLoginRequest): Promise<string | undefined> {
    const offer = this.remote.get(device)?.start
    const unavailable = 'Codex sign-in is unavailable on this host.'
    if (!codexLoginRequest(request)) throw new Error(unavailable)
    const { action, id, token, runner } = request
    if (action === 'cancel' && request.dismiss && this.browserLogin.confirming(device, request)) return
    if (action === 'cancel') this.browserLogin.close(device, request)
    const allowed = () => {
      const start = this.remote.get(device)?.start
      return this.terminalLink(device) && this.remote.get(device)?.canAct === true &&
        !!start?.codexDeviceLogin && start.token === token && start.agents.some(agent => agent.runner === runner) &&
        (action !== 'browser' || !!start.codexBrowserLogin)
    }
    if (!offer || !allowed()) throw new Error(unavailable)
    if (action === 'browser') {
      const open = this.options.openAgentBrowser
      if (!open) throw new Error(unavailable)
      let requested = false
      try {
        await this.browserLogin.start(device, request, allowed, async () => {
          requested = true
          const reply = await this.requestAct(device, { what: 'codex-login', action, id, token, runner })
          return reply.codexAuthUrl
        }, open, async reply => {
          if (!allowed()) throw new Error(unavailable)
          await this.requestAct(device, { what: 'codex-login-callback', ...reply })
        }, this.book?.trusted(device, this.now)?.name)
      } catch {
        if (requested && allowed()) await this.requestAct(device, {
          what: 'codex-login', action: 'cancel', id, token, runner
        }).catch(() => undefined)
        throw new Error(unavailable)
      }
      return
    }
    if (action === 'cancel' && offer.codexLoginResult?.id === id && offer.codexLoginResult.runner === runner) return
    const { codexCode } = await this.requestAct(device, { what: 'codex-login', action, id, token, runner })
    if (action === 'cancel') return
    if (!allowed() || !validDeviceCode(codexCode))
      throw new Error(unavailable)
    return codexCode
  }

  async changeRemoteGroups(device: string, change: RemoteGroupChange): Promise<void> {
    const host = this.remote.get(device)
    if (this.options.kind !== 'computer' || !host?.start || !host.groups)
      throw new Error('This host isn’t sharing groups with Terminal access.')
    await this.requestAct(device, { what: 'task-group', token: host.start.token, change })
  }

  async readRemoteFolders(device: string, token: string, folder: string, offset: number): Promise<RemoteFolders> {
    const offer = this.remote.get(device)?.start
    if (this.options.kind !== 'computer' || offer?.browseFolders !== true || offer.token !== token)
      throw new Error('This host is not sharing subfolders with your desktop.')
    const { folders } = await this.requestAct(device, { what: 'list-folders', token, folder, offset })
    if (!folders || folders.path !== folder || !Array.isArray(folders.names) || folders.names.length > FOLDER_PAGE_SIZE ||
      !folders.names.every(remoteFolderName) || (folders.next !== undefined && folders.next !== offset + FOLDER_PAGE_SIZE))
      throw new Error('The host did not return its shared folders.')
    return folders
  }

  async createRemoteFolder(device: string, token: string, parent: string, name: string): Promise<string> {
    const offer = this.remote.get(device)?.start
    if (this.options.kind !== 'computer' || offer?.createFolders !== true || offer.token !== token)
      throw new Error('This host is not allowing new folders in the shared project.')
    const folder = remoteChildFolder(parent, name)
    if (!folder) throw new Error('Enter a valid folder name.')
    const { createdFolder } = await this.requestAct(device, { what: 'create-folder', token, parent, name })
    if (createdFolder !== folder) throw new Error('The host did not confirm the new folder.')
    return createdFolder
  }

  private async requestAct(device: string, act: DeviceAction): Promise<ActResult> {
    if (this.options.kind === 'server') throw new Error('A server only runs agents. It can’t act on your other devices.')
    if (this.standing !== 'member') throw new Error('This device is not one of your devices.')
    const pass = this.book?.trusted(device, this.now)
    if (!pass) throw new Error('That device is not one of yours now.')
    if (!this.online.has(device)) throw new Error(`${pass.name} is offline. It can be answered once it is back.`)
    const n = randomBytes(12).toString('base64url')
    const startToken = act.what === 'start-task' || act.what === 'check-start' ? act.token : undefined
    const answered = new Promise<ActResult>((resolve, reject) => {
      const timeout = act.what === 'agent-setup' ? (act.action === 'install' || act.action === 'upgrade' ? setupTimeout : 60_000)
        : act.what === 'start-task' ? 150_000 : act.what === 'take-over' ||
        act.what === 'codex-login' || act.what === 'codex-login-callback' ? 60_000 : 15_000
      const timer = setTimeout(() => this.takeActionReply(n)?.reject(new CourierError('later', `${pass.name} didn’t answer in time.`)), timeout)
      timer.unref?.()
      const receiptProbe = probeActionReceipt(act.what, () => {
        if (this.asked.has(n)) void this.send(device, { kind: 'act-receipt', n }).catch(() => undefined)
      })
      this.asked.set(n, { pass, startToken, resolve, reject, timer, receiptProbe })
    })
    // A reply from the device itself confirms the outcome, even if the relay acknowledgement is late.
    void this.send(device, { kind: 'act', act, n, at: this.now }).then(
      () => this.asked.get(n)?.receiptProbe?.forwarded(),
      error => this.takeActionReply(n)?.reject(error)
    )
    return answered
  }

  private takeActionReply(n: string) {
    const reply = this.asked.get(n)
    if (reply) {
      this.asked.delete(n)
      clearTimeout(reply.timer)
      reply.receiptProbe?.close()
    }
    return reply
  }

  private rejectActionReplies(error: Error): void {
    for (const n of this.asked.keys()) this.takeActionReply(n)?.reject(error)
  }

  async readSession(device: string, task: string, older?: unknown, received?: (at: number) => void, since?: unknown): Promise<PhoneSessionReport> {
    if (!this.canReadSession(device, task)) throw new Error('This device is not sharing that conversation.')
    if (older !== undefined && !isHistoryCursor(older)) throw new Error('The earlier history request is invalid.')
    if (since !== undefined && (older !== undefined || (since !== null && !isChatCursor(since))))
      throw new Error('The recent conversation request is invalid.')
    const cursor: ChatCursor | null | undefined = since ? { ...since, compact: true } : since
    const n = randomBytes(12).toString('base64url')
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => this.finishSessionRead(n), older ? 60_000 : 15_000)
      timer.unref?.()
      this.sessionReads.set(n, { device, task, older, since: cursor, received, resolve, reject, timer })
      void this.send(device, { kind: 'phone-read', n, at: this.now,
        query: { kind: 'session', task, view: 'chat', longReplies: true, ...(older ? { older } : {}), ...chatReadOptions(cursor) } })
        .catch(() => this.finishSessionRead(n))
    })
  }

  private canReadSession(device: string, task: string): boolean {
    const role = this.book?.trusted(device, this.now)?.role
    if (this.options.kind !== 'computer' || (role !== 'computer' && role !== 'server') || !this.connectedDevice(device, role) ||
        !this.hasCurrentTaskReport(device)) return false
    const shared = this.remote.get(device)
    return shared?.desktopReports === true && this.sessionPages.view(shared).tasks.some(item => item.key === task && (item.mine || item.canRead === true))
  }

  async loadMoreSessions(device: string): Promise<void> {
    const host = this.sessionPageHost(device)
    const query = this.sessionPages.query(host)
    if (!query || [...this.sessionPageReads.values()].some(read => read.device === device)) return
    const n = randomBytes(12).toString('base64url')
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => this.finishSessionPage(n), 15_000)
      timer.unref?.()
      this.sessionPageReads.set(n, { device, query, resolve, reject, timer })
      void this.send(device, { kind: 'phone-read', n, at: this.now, query }).catch(() => this.finishSessionPage(n))
    })
  }

  private sessionPageHost(device: string): DeviceTasks | undefined {
    if (this.accountPaused() || this.legacyBinding || !this.connectedDevice(device, 'computer') || !this.hasCurrentTaskReport(device)) return
    const host = this.remote.get(device)
    if (host?.desktopReports && host.sessionCatalog) return host
  }

  private finishSessionPage(n: string, report?: unknown): void {
    const read = this.sessionPageReads.get(n)
    if (!read) return
    this.sessionPageReads.delete(n)
    clearTimeout(read.timer)
    const host = this.sessionPageHost(read.device)
    if (!host || host.sessionCatalog?.id !== read.query.catalog) return read.resolve()
    if (!isSessionPage(report, read.query)) return read.reject(new Error('The earlier sessions are unavailable. Try again.'))
    this.sessionPages.append(host, report)
    this.emit('changed')
    read.resolve()
  }

  followChat(token: string, device: string, task: string, recent?: unknown): boolean {
    const allowed = () => !this.accountPaused() && !this.legacyBinding &&
      this.remote.get(device)?.chatFollow === true && this.canReadSession(device, task)
    const decode = (value: unknown, since?: ChatCursor | null) => isSessionReport(value, task, since) ? value : undefined
    return this.chatFollower.open({ token, device, task, allowed, decode,
      update: event => this.emit('chatUpdate', token, event) }, decode(recent))
  }

  unfollowChat(token: string): void {
    this.chatFollower.close(token)
  }

  async readAgentUsage(device: string): Promise<PhoneUsageReport> {
    if (!this.canReadAgentUsage(device)) throw new Error('This host isn’t sharing agent usage with you.')
    const n = randomBytes(12).toString('base64url')
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => this.finishUsageRead(n), 20_000)
      timer.unref?.()
      this.usageReads.set(n, { device, resolve, reject, timer })
      void this.send(device, { kind: 'phone-read', n, at: this.now, query: { kind: 'usage' } })
        .catch(() => this.finishUsageRead(n))
    })
  }

  private canReadAgentUsage(device: string): boolean {
    const role = this.book?.trusted(device, this.now)?.role
    return this.options.kind === 'computer' && !this.accountPaused() && !this.legacyBinding && (role === 'computer' || role === 'server') &&
      this.connectedDevice(device, role) && this.hasCurrentTaskReport(device) && this.remote.get(device)?.agentUsage === true
  }

  private hasCurrentTaskReport(device: string): boolean {
    return this.receivedReports.has(device)
  }

  private finishUsageRead(n: string, report?: unknown, expired = false): void {
    const read = this.usageReads.get(n)
    if (!read) return
    this.usageReads.delete(n)
    clearTimeout(read.timer)
    const allowed = this.canReadAgentUsage(read.device)
    if (allowed && isUsageReport(report)) read.resolve(report)
    else read.reject(new Error(allowed && expired ? REQUEST_TIME_ERROR : 'Agent usage is unavailable.'))
  }

  private connectedDevice(device: string, role: DeviceKind): boolean {
    return this.standing === 'member' && this.link?.state === 'member' && this.link.welcome?.connection === 'on' &&
      !this.deviceSessions?.updateRequired(device) && this.online.has(device) && this.book?.trusted(device, this.now)?.role === role
  }

  private finishSessionRead(n: string, report?: unknown, receivedAt?: number, expired = false): void {
    const read = this.sessionReads.get(n)
    if (!read) return
    this.sessionReads.delete(n)
    clearTimeout(read.timer)
    const allowed = this.canReadSession(read.device, read.task)
    const decoded = allowed ? decodeSessionReport(report, read.task, read.since) : undefined
    if (decoded && matchesHistoryPage(decoded, read.older)) {
      if (receivedAt !== undefined) read.received?.(receivedAt)
      read.resolve(decoded)
    }
    else read.reject(new Error(allowed && expired ? REQUEST_TIME_ERROR : 'The conversation is unavailable.'))
  }

  private checkRemoteRequests(): void {
    this.chatHost.check()
    this.chatFollower.check()
    for (const [n, { pass, startToken, receiptProbe }] of this.asked) {
      if (!this.connectedDevice(pass.device, pass.role)) {
        if (receiptProbe && this.receiptResumePeers.has(pass.device) && this.standing === 'member' && !this.legacyBinding && !this.accountPaused() &&
            this.link?.state !== 'off' && this.link?.state !== 'refused' && this.book?.trusted(pass.device, this.now)?.role === pass.role &&
            receiptProbe.waitForReconnect()) continue
        this.takeActionReply(n)?.reject(new RemoteActionUnconfirmed(pass.name))
      } else {
        receiptProbe?.reconnect()
        if (startToken !== undefined) {
          const token = this.remote.get(pass.device)?.start?.token
          if (token && token !== startToken) this.takeActionReply(n)?.reject(new Error(`The connection to ${pass.name} changed.`))
        }
      }
    }
    for (const [n, read] of this.sessionReads)
      if (!this.canReadSession(read.device, read.task)) this.finishSessionRead(n)
    for (const [n, read] of this.usageReads)
      if (!this.canReadAgentUsage(read.device)) this.finishUsageRead(n)
    for (const [n, read] of this.sessionPageReads)
      if (this.sessionPageHost(read.device)?.sessionCatalog?.id !== read.query.catalog) this.finishSessionPage(n)
    this.checkTerminals()
    for (const device of this.terminalStreams.keys())
      if (!this.terminalLink(device)) this.terminalStreams.delete(device)
    for (const [id, read] of this.terminalReads)
      if (!this.terminalLink(read.device)) this.finishTerminalRead(id)
  }

  private checkTerminals(): void {
    this.agentSetup.check()
    this.codexLogin.check()
    this.browserLogin.check()
    this.terminalHost.check()
    this.terminalWatchers.check()
  }

  private closeTerminals(): void {
    this.agentSetup.close()
    this.codexLogin.close()
    this.browserLogin.close()
    this.terminalHost.close()
    this.terminalWatchers.close()
  }

  private terminalLink(device: string): boolean {
    const role = this.book?.trusted(device, this.now)?.role
    return this.options.kind === 'computer' && !this.legacyBinding && !this.accountPaused() &&
      (role === 'server' || role === 'computer') && this.connectedDevice(device, role)
  }

  async remoteTerminal(device: string, request: RemoteTerminalRequest): Promise<RemoteTerminalFrame | undefined> {
    if (!terminalRequest(request) || !this.terminalLink(device)) throw new Error('The remote terminal is unavailable.')
    if (request.op === 'open') {
      const host = this.remote.get(device)
      if ('setup' in request) {
        if (!host?.start?.setup?.hermes || host.start.token !== request.token || !host.canAct || host.updateRequired) throw new Error('Hermes setup is unavailable.')
      } else if ('review' in request) {
        const offered = attachmentId(request.review) ? host?.start?.reviewClaudeFolder
          : host?.tasks.some(task => task.handoff?.reviewClaudeFolder && task.handoff.token === request.review)
        if (!offered) throw new Error('This host cannot review this folder from Togle.')
      } else if (!host?.tasks.some(task => task.key === request.task && task.remoteTerminal === true &&
          (request.pane === undefined || task.terminalPanes) && (request.shell === undefined || task.panes?.keys.includes(request.shell)))) {
        throw new Error('This device has not shared that terminal with you.')
      }
    }
    const id = randomBytes(16).toString('base64url')
    const outgoing: RemoteTerminalRequest = request.op === 'open' ? { ...request, screenCompression: true } : request
    const note: Note = { kind: 'terminal-request', id, request: outgoing, at: this.now }
    if (request.op === 'receipt') {
      if (this.streaming(device, request.lease)) await this.send(device, note, 2_000)
      return
    }
    if (request.op === 'close') {
      const streams = this.terminalStreams.get(device)
      if (streams) {
        for (const [slot, lease] of streams) if (lease === request.lease) streams.delete(slot)
        if (!streams.size) this.terminalStreams.delete(device)
      }
      for (const [pendingId, read] of this.terminalReads)
        if (read.device === device && read.lease === request.lease) this.finishTerminalRead(pendingId)
      await this.send(device, note)
      return
    }
    if (this.terminalReads.size >= 48) throw new Error('Too many terminal requests are in progress.')
    const frame = await new Promise<RemoteTerminalFrame>((resolve, reject) => {
      const timer = setTimeout(() => this.finishTerminalRead(id), request.op === 'open' ? 22_000 : 6_000)
      timer.unref?.()
      this.terminalReads.set(id, { device, lease: request.op === 'open' ? undefined : request.lease, resolve, reject, timer })
      void this.send(device, note).catch(() => this.finishTerminalRead(id))
    })
    if (request.op === 'open' && frame.streaming) {
      const streams = this.terminalStreams.get(device) ?? new Map<number, string>()
      streams.set('pane' in request ? request.pane ?? 0 : 0, frame.lease)
      this.terminalStreams.set(device, streams)
    }
    return frame
  }

  private finishTerminalRead(id: string, frame?: unknown, error?: string): void {
    const pending = this.terminalReads.get(id)
    if (!pending) return
    this.terminalReads.delete(id)
    clearTimeout(pending.timer)
    const output = terminalFrame(frame) && this.terminalLink(pending.device) ? expandTerminalFrame(frame) : undefined
    if (output) pending.resolve(output)
    else pending.reject(new Error(error || TERMINAL_DISCONNECTED))
  }

  private startToken(device: string, folder: string): string {
    return createHash('sha256').update(JSON.stringify([this.startEpoch, this.sharingRevision, device, folder])).digest('base64url')
  }

  private groupList(tasks: TaskView[], root: string) {
    const groups = this.options.tasks?.groups?.get() ?? NO_GROUPS
    return shareGroupList(tasks, groups, root, this.shareSubfolders,
      key => createHmac('sha256', this.identity!.agreeKey).update('task-group\0' + key).digest('base64url'))
  }

  private groupAccess(pass: Pass, root: string, token: string): void {
    if (!this.access.mayUseTerminal(pass.device) || this.startToken(pass.device, root) !== token)
      throw new Error('The host’s shared project or Terminal access changed. Choose the device again.')
    try { if (realpathSync(root) === root) return } catch { /* Folder disappeared. */ }
    throw new Error('The shared project is unavailable. Check its folder on the host.')
  }

  private async changeGroupsFrom(pass: Pass, { token, change }: RemoteGroupAction): Promise<void> {
    const root = this.access.sharingFolder()
    const groups = this.options.tasks?.groups
    if (!root || !groups || !change) throw new Error('Agent groups are unavailable on this device.')
    this.groupAccess(pass, root, token)
    if (change.kind === 'make') {
      if (typeof change.id !== 'string' || !/^[a-z0-9-]{4,40}$/.test(change.id) ||
        typeof change.name !== 'string' || !change.name.trim() || change.name.length > 60) throw new Error('Enter a group name.')
      await groups.change({ ...change, workspace: root })
      return
    }
    const tasks = recentTasks(await this.localTasks(), this.now)
    this.groupAccess(pass, root, token)
    const group = this.groupList(tasks, root).find(row => row.group.id === change.group)
    if (!group) throw new Error('That group is unavailable on the host.')
    if (change.kind === 'place' && group.group.kind !== 'scheduled' && tasks.some(task => task.key === change.task)) {
      await groups.change({ kind: 'place', task: change.task, group: group.key })
    } else if (change.kind === 'rename' && typeof change.name === 'string' && change.name.trim() && change.name.length <= 60) {
      await groups.change({ kind: 'rename', group: group.key, name: change.name })
    } else if (change.kind === 'remove' && group.group.kind === 'made') {
      const all = groups.get()
      // A group with private tasks cannot be removed from another device.
      if (Object.entries(all.placed).some(([key, at]) => at.group === group.key && !tasks.some(task => task.key === key)))
        throw new Error('Remove this group on its host because it contains other tasks.')
      await groups.change({ kind: 'remove', group: group.key })
    } else throw new Error('That group change is unavailable.')
  }

  private async startOffer(device: string): Promise<RemoteStartOffer | undefined> {
    const tasks = this.options.tasks
    const folder = this.access.sharingFolder()
    if (!folder || !tasks?.start || !tasks.status || !this.access.mayUseTerminal(device)) return
    const token = this.startToken(device, folder)
    const status = await tasks.status().catch((): RunnerStatus[] => [])
    const agents = status.filter(agent => agent.installed && /^[\w.-]{1,100}$/.test(agent.runner))
      .slice(0, 40).map(({ runner, name, profile, login }) => ({ runner, name: hideSecrets(name).slice(0, 120),
        ...(profile ? { profile: hideSecrets(profile).slice(0, 100) } : {}), ...(login ? { login } : {}) }))
    const canLogin = !!tasks.codexLogin && this.access.mayManageHost(device) &&
      agents.some(agent => profileAgent(agent.runner) === 'codex')
    const result = canLogin && this.codexLogin.result(device, token)
    const setup = tasks.agentSetup && this.access.mayManageHost(device)
      ? this.agentSetup.offer(device, token, status, tasks.agentSetup) : undefined
    if ((agents.length || setup?.install.length) && this.access.mayUseTerminal(device) && this.startToken(device, folder) === token)
      return { token, workspace: createHash('sha256').update(JSON.stringify([device, folder])).digest('hex'), folder: hideSecrets(path.basename(folder) || 'Shared project').slice(0, 180), agents, startReceipts: true,
        ...(setup ? { setup } : {}),
        ...(canLogin ? { codexDeviceLogin: true } : {}),
        ...(canLogin && tasks.codexBrowserLogin ? { codexBrowserLogin: true } : {}),
        ...(result ? { codexLoginResult: result } : {}),
        ...(this.shareSubfolders ? { browseFolders: true, createFolders: true } : {}),
        ...(tasks.reviewFolder && agents.some(agent => profileAgent(agent.runner) === 'claude') ? { reviewClaudeFolder: true } : {}) }
  }

  private async foldersFrom(pass: Pass, act: RemoteFolderRead): Promise<RemoteFolders> {
    const root = this.access.sharingFolder()
    if (!root || !this.shareSubfolders || !Number.isSafeInteger(act.offset) || act.offset < 0 || act.offset % FOLDER_PAGE_SIZE !== 0)
      throw new Error('The host isn’t sharing subfolders.')
    this.groupAccess(pass, root, act.token)
    const folder = resolveSharedFolder(root, act.folder, true)
    const folders = await readSharedFolders(folder, act.folder, act.offset)
    this.groupAccess(pass, root, act.token)
    if (resolveSharedFolder(root, act.folder, this.shareSubfolders) !== folder)
      throw new Error('The shared folder changed. Choose it again.')
    return folders
  }

  private startReceiptScope(root: string): string {
    return createHash('sha256').update(JSON.stringify([this.managingDesktop(), root, this.shareSubfolders])).digest('base64url')
  }

  private async checkStartFrom(pass: Pass, act: CheckStart): Promise<string | undefined> {
    const root = this.access.sharingFolder()
    if (!root || !attachmentId(act.id)) throw new Error('This task start is unavailable.')
    this.groupAccess(pass, root, act.token)
    const receipt = await this.startReceipts.find(`${pass.device}:${act.id}`)
    this.groupAccess(pass, root, act.token)
    if (receipt?.scope === this.startReceiptScope(root)) return receipt.task
  }

  private rememberFolderReview(key: string, folder: string, checkAccess: () => void, runner: string): void {
    const now = this.now
    for (const [id, review] of this.folderReviews) if (review.until <= now) this.folderReviews.delete(id)
    if (this.folderReviews.has(key) || this.folderReviews.size < 2_048) {
      this.folderReviews.set(key, { folder, runner, checkAccess, until: now + ACT_FRESH_MS })
    }
  }

  private async startFrom(pass: Pass, act: RemoteStart): Promise<StartedTask> {
    const root = this.access.sharingFolder()
    const start = this.options.tasks?.start
    if (!root || !start || !this.access.mayUseTerminal(pass.device)) throw new Error('This host has not granted Terminal access to your desktop.')
    const profile = this.options.attachmentFolder
    if (act.background !== undefined && (act.background !== true || pass.device !== this.managingDesktop() || act.attachments || act.group || act.folder))
      throw new Error('Start a background check from the managing desktop.')
    if (act.attachments !== undefined && (!profile || !fileOffers(act.attachments))) throw new Error('The task attachments are unavailable.')
    if (!attachmentId(act.id) || typeof act.runner !== 'string' || typeof act.text !== 'string' ||
      (!act.text.trim() && !act.attachments) || act.text.length > 4_000 || /[\x00-\x08\x0b\x0c\x0e-\x1f\x7f-\x9f]/.test(act.text))
      throw new Error('Choose an agent and enter a task of up to 4,000 characters.')
    if (act.expectedLogin !== undefined && (typeof act.expectedLogin !== 'string' || !/^[a-f0-9]{32}$/.test(act.expectedLogin)))
      throw new Error(changedLogin)
    if (act.group !== undefined && (typeof act.group !== 'string' || !/^[A-Za-z0-9_-]{43}$/.test(act.group))) throw new Error('Choose a group shared by the host.')
    if (act.folder !== undefined && !remoteFolderPath(act.folder)) throw new Error('Choose a folder shared by the host.')
    this.groupAccess(pass, root, act.token)
    const request = createHash('sha256').update(JSON.stringify([act.token, act.runner, act.text, act.group, act.folder, ...(act.background ? [true] : []), ...(act.expectedLogin ? [act.expectedLogin] : []), ...(act.attachments ? [act.attachments] : [])])).digest('base64url')
    const key = `${pass.device}:${act.id}`
    const saved: StartReceipt = { request, scope: this.startReceiptScope(root), until: this.now + START_RECEIPT_MS }
    for (const [id, entry] of this.remoteStarts) if (entry.until <= this.now) this.remoteStarts.delete(id)
    const previous = this.remoteStarts.get(key)
    if (previous) {
      if (previous.request !== request) throw new Error('This task request changed. Review the host’s tasks before starting again.')
      const { key: task } = await previous.task
      this.groupAccess(pass, root, act.token)
      return { key: task }
    }
    if (this.remoteStarts.size >= 2_048) throw new Error('This host has received too many task requests. Try again later.')
    const startTask = async (): Promise<StartedTask> => {
      // Reserve before calling the runner. An interrupted start stays reserved until its receipt expires.
      const stored = await this.startReceipts.reserve(key, saved).catch(error => {
        this.remoteStarts.delete(key)
        throw error
      })
      if (stored) {
        if (stored.request !== request || stored.scope !== saved.scope)
          throw new Error('This task request changed. Review the host’s tasks before starting again.')
        if (!stored.task) throw new RemoteStartUnconfirmed()
        return { key: stored.task }
      }
      let enteredRunner = false
      let requiresReview = false
      let batch: StagedAttachments | undefined
      try {
        const offer = await this.startOffer(pass.device)
        if (!offer?.agents.some(agent => agent.runner === act.runner)) throw new Error('That agent is unavailable on the host.')
        if (act.expectedLogin && offer.agents.find(agent => agent.runner === act.runner)?.login?.tag !== act.expectedLogin)
          throw new Error(changedLogin)
        const group = act.group === undefined ? undefined
          : this.groupList(recentTasks(await this.localTasks(), this.now), root).find(row => row.group.id === act.group)
        if (act.group !== undefined && !group?.folder) throw new Error('That group cannot start a task in the shared project.')
        const ref = act.folder ?? sharedFolderRef(root, group?.folder ?? root)
        const folder = resolveSharedFolder(root, ref, this.shareSubfolders)
        const checkAccess = (): void => {
          this.groupAccess(pass, root, act.token)
          if (resolveSharedFolder(root, ref, this.shareSubfolders) !== folder) throw new Error('The project folder changed on the host.')
        }
        if (profile && act.attachments) {
          batch = await this.attachmentInbox.stage(profile, pass.device, act.id, `start:${act.token}`, this.sharingRevision, act.attachments, this.now)
        }
        checkAccess()
        const paths = batch ? await this.publishAttachments(batch, pass, 'a new task') : []
        checkAccess()
        enteredRunner = true
        let view: TaskView
        try {
          view = await start({ folder, runner: act.runner, prompt: withFilePaths(act.text, paths), asks: true,
            ...(act.background ? { background:true, linkTodoAfterStart:true } : {}),
            ...(act.expectedLogin ? { expectedLogin: act.expectedLogin } : {}) }, checkAccess)
        } catch (error) {
          if (profileAgent(act.runner) === 'claude' && error instanceof Error && error.message === CLAUDE_FOLDER_TRUST_REQUIRED) {
            requiresReview = true
            this.rememberFolderReview(key, folder, checkAccess, act.runner)
          }
          throw error
        }
        // Save the task key before group placement or the reply to the desktop.
        try {
          await this.startReceipts.finish(key, saved, view.key)
          if (group && (group.group.kind !== 'project' || act.folder !== undefined && act.folder !== group.group.startFolder))
            await this.options.tasks?.groups?.change({ kind: 'place', task: view.key, group: group.key })
        } catch { throw new RemoteStartUnconfirmed() }
        return { key: view.key, title: view.title }
      } catch (error) {
        if (!enteredRunner || requiresReview) {
          await this.startReceipts.finish(key, saved).catch(() => undefined)
          if (!requiresReview) this.remoteStarts.delete(key)
        }
        throw error
      } finally { await batch?.discard() }
    }
    const receipt: RunningStart = { request, until: saved.until, task: startTask() }
    this.remoteStarts.set(key, receipt)
    const started = await receipt.task
    this.groupAccess(pass, root, act.token)
    return started
  }

  private async checkedTerminalFolder(task: TaskView, access: () => boolean): Promise<() => boolean> {
    const root = this.access.sharingFolder()
    if (!root || !access()) throw new Error('Terminal access ended on the host.')
    const [workspace, folder] = await Promise.all([realpath(root), realpath(task.folder)])
    if (workspace !== path.resolve(root) || !withinFolder(workspace, folder)) throw new Error('This terminal is outside the shared folder.')
    return () => {
      if (!access()) return false
      try { return realpathSync(root) === workspace && realpathSync(task.folder) === folder } catch { return false }
    }
  }

  /** Phones watch one screen at a time. Chat access alone never permits input or project shells. */
  private async watchFrom(pass: Pass, { id, at, request }: Extract<Note, { kind: 'terminal-request' }>): Promise<void> {
    const fresh = requestIsFresh(at, this.now, TERMINAL_REQUEST_MS)
    const watcher = this.terminalWatchers.of(pass.device)
    const revision = this.sharingRevision
    const allowed = () => revision === this.sharingRevision && this.access.mayWatchTerminal(pass)
    if (request.op === 'close' || request.op === 'receipt') {
      if (fresh && request.op === 'close') watcher?.release(pass.device, request.lease)
      else if (fresh && request.op === 'receipt' && allowed()) watcher?.receipt(pass.device, request.lease, request.from)
      return
    }
    const respond = (data: { frame?: RemoteTerminalFrame; error?: string }) =>
      this.send(pass.device, { kind: 'terminal-response', id, ...data }).catch(() => undefined)
    try {
      if (!fresh) throw new Error(REQUEST_TIME_ERROR)
      if (!allowed()) throw new Error('This device does not show its terminals to this phone.')
      if (request.op === 'watch' || request.op === 'keep') {
        if (!watcher) throw new Error(TERMINAL_TIMED_OUT)
        return await respond({ frame: request.op === 'keep' ? watcher.keep(pass.device, request.lease, request.from, request.queued === true)
          : watcher.watch(pass.device, request.lease, request.from, frame => this.send(pass.device, { kind: 'terminal-output', frame })) })
      }
      if (request.op === 'sync' && this.access.mayDrivePhoneTerminal(pass) && request.input &&
          !request.size && !request.watch && watcher) {
        return await respond({ frame: await watcher.sync(pass.device, request) })
      }
      if (request.op !== 'open' || !('task' in request) || request.pane !== undefined)
        throw new Error('A phone can only look at a terminal.')
      const frame = await this.terminalWatchers.start(pass.device).open(pass.device, async () => {
        const drive = () => allowed() && this.access.mayDrivePhoneTerminal(pass)
        const task = (await this.viewableTasks()).find(item => item.key === request.task && item.mine)
        if (!task || !allowed()) throw new Error('This session has no terminal to show.')
        const input = drive() && !task.background && task.paneKeys && this.options.tasks?.changePane
          ? await this.checkedTerminalFolder(task, drive).catch(() => undefined) : undefined
        if ((request.shell && (!input || !task.paneKeys?.includes(request.shell))) ||
            (!hasTerminal(task) && !(input && task.folderTerminal)))
          throw new Error('This session has no terminal to show.')
        const terminal = await this.options.tasks!.watchTerminal!(task.key, task.folder, request.size, request.shell, input)
        return { terminal, allowed: input ?? allowed }
      }, undefined, undefined, request.outputReceipts === true, request.screenCompression === true)
      const what = 'Watched a terminal'
      if (this.acted[0]?.device !== pass.device || this.acted[0].what !== what) {
        this.recordActivity(pass, what)
        this.emit('changed')
      }
      await respond({ frame })
    } catch (error) {
      await respond({ error: ((error as Error).message || 'The terminal could not be shown.').slice(0, 240) })
    }
  }

  private async terminalFrom(pass: Pass, note: Extract<Note, { kind: 'terminal-request' }>): Promise<void> {
    const { id, at, request } = note
    if (!terminalId(id) || !terminalRequest(request) || !Number.isFinite(at)) return
    if (pass.role === 'phone') return this.watchFrom(pass, note)
    if (pass.role !== 'computer') return
    const fresh = requestIsFresh(at, this.now, TERMINAL_REQUEST_MS)
    if (request.op === 'close') {
      if (fresh) this.terminalHost.forLease(request.lease).release(pass.device, request.lease)
      return
    }
    if (request.op === 'receipt') {
      if (fresh && this.access.mayUseTerminal(pass.device)) this.terminalHost.forLease(request.lease).receipt(pass.device, request.lease, request.from)
      return
    }
    const respond = (data: { frame?: RemoteTerminalFrame; error?: string }) =>
      this.send(pass.device, { kind: 'terminal-response', id, ...data }).catch(() => undefined)
    try {
      if (!fresh) {
        if (request.op === 'open' && this.seen.has(`${pass.device}:terminal:${id}`)) return
        throw new Error(REQUEST_TIME_ERROR)
      }
      if (!this.access.holds('control', pass.device)) throw new Error(VIEW_ONLY)
      if (!this.access.mayUseTerminal(pass.device)) throw new Error('This host has not allowed terminal access for your desktop.')
      const sendOutput = (frame: RemoteTerminalFrame) => this.send(pass.device, { kind: 'terminal-output', frame })
      if (request.op === 'watch' || request.op === 'keep') {
        const frame = request.op === 'watch'
          ? this.terminalHost.forLease(request.lease).watch(pass.device, request.lease, request.from, sendOutput)
          : this.terminalHost.forLease(request.lease).keep(pass.device, request.lease, request.from, request.queued === true)
        await respond({ frame })
        return
      }
      if (request.op === 'read' || request.op === 'sync') {
        const frame = request.op === 'read' ? this.terminalHost.forLease(request.lease).read(pass.device, request)
          : await this.terminalHost.forLease(request.lease).sync(pass.device, request, request.watch ? sendOutput : undefined)
        await respond({ frame })
        return
      }
      const revision = this.sharingRevision
      const link = this.link!
      const welcome = link.welcome
      const sameConnection = () => this.link === link && link.welcome === welcome
      const canOpen = () => sameConnection() && revision === this.sharingRevision && this.access.mayUseTerminal(pass.device)
      const key = `${pass.device}:terminal:${id}`
      const previous = this.seen.get(key)
      if (previous !== undefined && previous >= this.now) throw new Error('Open the terminal again.')
      const receipt = this.rememberAction(key, at + TERMINAL_REQUEST_MS)
      const online = link.confirmPeerOnline(pass.device, 'computer')
      if (!await receipt) throw new Error('Open the terminal again.')
      if (!canOpen()) throw new Error('Terminal access ended on the host.')
      const slot = this.terminalHost.openFor(pass.device, 'pane' in request ? request.pane : 0)
      const frame = await slot.open(pass.device, async () => {
        const verified = await online
        if (!requestIsFresh(at, this.now, TERMINAL_REQUEST_MS)) throw new Error(REQUEST_TIME_ERROR)
        if (!verified) throw new Error('Could not verify this desktop’s connection.')
        if (!canOpen()) throw new Error('Terminal access ended on the host.')
        if ('setup' in request) {
          const setup = this.options.tasks?.agentSetup?.hermes
          const root = this.access.sharingFolder()
          const allowed = () => canOpen() && this.access.mayManageHost(pass.device) &&
            this.access.mayControl(pass.device) && !!root && this.startToken(pass.device, root) === request.token
          const checkAccess = () => { if (!allowed()) throw new Error('Hermes setup is unavailable.') }
          if (!setup || !allowed() || !(await this.startOffer(pass.device))?.setup?.hermes) throw new Error('Hermes setup is unavailable.')
          checkAccess()
          return { terminal: await setup(checkAccess), allowed }
        }
        if ('review' in request) {
          const review = this.folderReviews.get(`${pass.device}:${request.review}`)
          const openReview = this.options.tasks?.reviewFolder
          if (!review || !openReview || review.until <= this.now) {
            throw new Error(attachmentId(request.review) ? 'Start the task again to review its folder.' : 'Choose Continue again to review this folder.')
          }
          review.checkAccess()
          const allowed = () => {
            try { review.checkAccess(); return true } catch { return false }
          }
          return { terminal: await openReview(review.folder, review.checkAccess, review.runner), allowed }
        }
        const task = (await this.localTasks()).find(item => item.key === request.task && item.mine &&
          (item.screen || item.terminal || item.folderTerminal) && (request.shell === undefined ||
            this.options.tasks?.changePane && item.paneKeys?.includes(request.shell)))
        if (!task) throw new Error('This session has no terminal shared with your desktop.')
        const allowed = await this.checkedTerminalFolder(task, () =>
          revision === this.sharingRevision && this.access.mayUseTerminal(pass.device))
        if (!sameConnection() || !allowed()) throw new Error('Terminal access ended on the host.')
        const terminal = await this.options.tasks!.terminal!(task.key, task.folder, request.size, request.shell, allowed)
        return { terminal, allowed, sized: request.size !== undefined }
      }, request.cursor, request.resume, request.outputReceipts === true, request.screenCompression === true)
      if (!canOpen()) {
        slot.release(pass.device, frame.lease)
        throw new Error('Terminal access ended on the host.')
      }
      if (request.resume === undefined) {
        this.recordActivity(pass, 'setup' in request ? 'Opened the Hermes provider picker' :
          'review' in request ? 'Opened remote Terminal for folder review' : 'Opened remote Terminal')
        this.emit('changed')
      }
      await respond({ frame })
    } catch (error) {
      await respond({ error: ((error as Error).message || 'The remote terminal could not open.').slice(0, 240) })
    }
  }

  // ---- The courier ------------------------------------------------------------------------------------------------------

  private wire(link: CourierLink): void {
    link.on('state', state => {
      this.taskReadiness?.linkChanged(state)
      if (link.state !== 'member') {
        this.pairingApproval.cancel()
        this.online.clear()
        this.deviceSessions?.disconnect()
        this.taskDelivery.suspend()
        this.resetTaskPeers(link.state === 'connecting')
        if (this.invite) {
          this.invite = undefined
          this.adding = undefined
        } else if (this.adding && ['joining', 'confirm', 'adding'].includes(this.adding.stage)) {
          this.adding.stage = 'failed'
          this.adding.message = 'The connection was interrupted. Show a new invitation.'
        }
      }
      this.checkRemoteRequests()
      this.emit('changed')
    })
    link.on('welcome', (welcome) => void this.welcomed(welcome.member, !!welcome.group, welcome.online, welcome.owner))
    link.on('refused', (refused) => {
      this.verifyingAccount = undefined
      this.claimingOwner = false
      this.problem = refused.message
      this.emit('changed')
    })
    link.on('online', (device, online) => {
      if (online) { this.online.add(device); this.outbox.wake(device) }
      else { this.online.delete(device); this.deviceSessions?.disconnect(device); this.taskDelivery.suspend(device); this.resetTaskPeer(device, true) }
      this.checkRemoteRequests()
      if (online && this.book?.trusted(device, this.now)) void this.greet(device)
      this.emit('changed')
    })
    link.on('presence', devices => {
      const book = this.book
      if (!book || this.link !== link || this.standing !== 'member' || link.state !== 'member' ||
        link.welcome?.connection !== 'on' || this.accountPaused()) return
      const seen = new Set(devices.filter(device => device?.online === true && isDeviceId(device.device)).map(device => device.device))
      let changed = false
      // Keep presence hints that arrive ahead of the signed book.
      for (const device of new Set([...this.online, ...seen])) {
        if (device === this.identity?.device) continue
        const online = seen.has(device)
        if (online === this.online.has(device)) continue
        const known = book.get(device)
        if (online) {
          this.online.add(device)
          if (known) { this.outbox.wake(device); void this.greet(device) }
        } else { this.online.delete(device); this.deviceSessions?.disconnect(device); this.taskDelivery.suspend(device); this.resetTaskPeer(device, true) }
        if (known) changed = true
      }
      if (changed) {
        this.checkRemoteRequests()
        this.emit('changed')
      }
    })
    link.on('box', (box, _at, receivedAt) => void this.received(box, receivedAt).catch(() => undefined))
    // Removed at a computer of the person's, or their devices started again from another computer.
    link.on('room-peer', (room) => {
      const current = this.adding
      if (!this.invite || this.invite.joined || current?.room !== room || !current.adding) return
      this.invite = { ...this.invite, joined: true }
      link.say({ t: 'room-say', room, data: current.adding.open() })
      this.emit('changed')
    })
    link.on('room-say', (room, data) => this.roomSaid(room, data))
    link.on('room-closed', (room, reason) => {
      if (this.adding?.room === room && this.adding.stage !== 'added' && this.adding.stage !== 'failed') {
        this.pairingApproval.cancel()
        this.invite = undefined
        this.adding.stage = 'failed'
        this.adding.message = reason === 'expired' ? 'The invitation ran out of time. Show a new one.' : 'The other device left. Show a new invitation to try again.'
        this.emit('changed')
      }
    })
  }

  private async welcomed(member: boolean, group: boolean, online: string[], owner?: string): Promise<void> {
    const identity = this.identity!
    if (this.accountPaused()) return
    this.deviceSessions?.disconnect()
    this.taskDelivery.suspend()
    this.resetTaskPeers(member)
    this.online.clear()
    for (const device of online) this.online.add(device)
    this.addFromAnother = !member && group
    const mayStart = this.claimingOwner && owner === identity.device && !this.book?.get(identity.device)
    this.claimingOwner = false
    if (member && this.book && (!owner || !this.book.bindOwner(owner))) {
      this.problem = 'The managing computer could not be verified. Pair this device again.'
      this.link?.stop()
      this.remote.clear()
      this.emit('changed')
      return
    }
    if (member && mayStart) {
      // This computer signed in and started the person's devices (or started them again).
      this.boundAccount = this.options.account?.who()?.user
      this.book = Book.start(identity, this.options.name().slice(0, 60) || 'Computer', undefined, this.now)
      this.deviceAccessScope = randomBytes(16).toString('hex')
      this.standing = 'member'
      this.problem = undefined
      this.remote.clear()
      await this.saveBook()
    } else if (member && !this.book?.get(identity.device)) {
      this.problem = 'This device lost its list. Remove it from the computer that manages your devices, then pair it again.'
    } else if (!member && this.standing === 'member') {
      // The courier no longer knows this device: it was removed while it was off, or the devices started again elsewhere.
      this.letGo()
    }
    if (member && this.standing === 'member' && this.verifyingAccount && this.verifyingAccount === this.options.account?.who()?.user) {
      this.boundAccount = this.verifyingAccount
      this.legacyBinding = false
      this.verifyingAccount = undefined
      await this.saveBook()
    }
    if (this.link?.welcome?.connection !== 'on') {
      this.remote.clear()
      this.retainedTaskReports.clear()
    }
    this.checkRemoteRequests()
    if (member && this.standing === 'member' && this.link?.welcome?.connection === 'on') {
      this.pinSavedRecoveryKey()
      if (this.link.welcome.restoreRoster === true) void this.restoreRoster(this.link).catch(() => undefined)
      for (const device of online) if (this.book?.trusted(device, this.now)) void this.greet(device, true)
      await this.renew().catch(() => undefined)
      this.tasksChanged()
    }
    this.emit('changed')
  }

  private async restoreRoster(link: CourierLink): Promise<void> {
    const { book, identity, boundAccount } = this
    const welcome = link.welcome
    if (!book || !identity || !boundAccount || !book.manages(identity.device) || welcome?.owner !== identity.device) return
    const { device, sign, agree } = identity
    const passes = book.list().flatMap(member => {
      const trusted = book.trusted(member.device, this.now)
      const credential = trusted && issueRelayPass(identity, boundAccount, trusted)
      return credential ? [credential.pass] : []
    })
    const current = () => this.link === link && link.welcome === welcome && link.state === 'member' && this.book === book && !this.accountPaused()
    for (let from = 0; from < Math.max(passes.length, 1); from += MAX_RESTORE_PASSES) {
      const end = from + MAX_RESTORE_PASSES
      const batch = { t: 'restore-roster', owner: { device, sign, agree }, passes: passes.slice(from, end),
        ...(end < passes.length ? { more: true } : {}) }
      for (let retry = 0; ; retry++) {
        if (!current()) return
        try {
          await link.request(batch)
          break
        } catch (error) {
          if (!(error instanceof CourierError) || error.code !== 'later' || retry >= 2) throw error
          // The relay can accept the same signed batch again after an uncertain reply.
          await wait(500 * (retry + 1), undefined, { ref: false })
        }
      }
    }
  }

  private roomSaid(room: string, data: string): void {
    const current = this.adding
    if (current?.room !== room || !current.adding || current.stage === 'failed') return
    const outcome = current.adding.receive(data)
    if (outcome.say) this.link?.say({ t: 'room-say', room, data: outcome.say })
    if (outcome.failed) {
      this.invite = undefined
      current.stage = 'failed'
      current.message = outcome.failed
      this.link?.say({ t: 'room-close', room })
    } else if (outcome.result === 'done') {
      this.invite = undefined
      current.stage = 'added'
      this.link?.say({ t: 'room-close', room })
    } else if (outcome.result) {
      this.invite = undefined
      current.candidate = outcome.result
      current.alreadyPaired = this.book?.get(outcome.result.device) !== undefined
      current.stage = 'confirm'
    }
    this.emit('changed')
  }

  // ---- Between devices --------------------------------------------------------------------------------------------------

  private keyFor(pass: Pass): Buffer {
    let key = this.keys.get(pass.device)
    if (!key) { key = pairKey(this.identity!, pass); this.keys.set(pass.device, key) }
    return key
  }

  private cloudflareMember(): { owner: Pass; credential: RelayPass } | undefined {
    const { identity, book } = this
    const owner = book?.issuers()[0]
    const me = identity && book?.trusted(identity.device, this.now)
    if (!identity || !owner || !me) return
    const account = this.boundAccount ?? this.options.account?.who()?.user
    const credential = book?.manages(identity.device) && account ? issueRelayPass(identity, account, me)
      : acceptRelayPass(this.relayPass, owner, me, this.now)
    if (credential) return { owner, credential }
  }

  private needsCloudflareInvitation(): boolean {
    return this.standing === 'member' && !!this.identity &&
      !this.book?.manages(this.identity.device) && (this.admissionDenied || this.link?.refusal?.code === 'account' || !this.cloudflareMember())
  }

  private async admitCloudflareMember(signal: AbortSignal): Promise<LinkAdmission> {
    const { identity } = this
    if (this.joiningInvite || this.acceptingRecovery) throw new Error('Finishing the device connection.')
    const manages = !!identity && this.book?.manages(identity.device) === true
    // A sleeping manager can return after its own pass has expired, before its renewal timer runs.
    if (manages) await this.renewBook()
    signal.throwIfAborted()
    const claim = this.cloudflareMember()
    if (!claim) {
      if (this.recoveryNotice) this.stopRecoveryReconnect(REPLACEMENT_INVITATION)
      throw new Error('Ask the managing computer for a new invitation to reconnect.')
    }
    const { kind, timing } = this.options
    const started = timing && kind !== 'server' ? performance.now() : undefined
    const access = kind === 'server'
      ? identity && { ...identity, serverRegistration: this.serverRegistration ?? null }
      : await this.options.account?.token()
    if (!access || signal.aborted || this.identity !== identity ||
        (typeof access === 'string' && this.options.account?.who()?.user !== claim.credential.account)) {
      throw new Error('Sign in with the Togle account used by the managing computer.')
    }
    if (identity && this.recoveryNotice?.book === this.book && this.recoveryNotice) {
      return this.reconnectFromRecovery(this.recoveryNotice, identity, claim, access, signal)
    }
    const accountTokenMs = started === undefined ? undefined : Math.round(performance.now() - started)
    const report = timing && ((value: RelayAdmissionTiming) => timing({ kind: 'admission', device: kind, accountTokenMs, ...value }))
    const args = [this.options.courier, claim.owner, claim.credential, access, signal, report] as const
    try {
      const { token, reconnectUntil, serverRegistration } = manages ? await requestCloudflareAdmissionDetails(...args) : await admitCloudflare(...args, nodeRelayPost)
      if (kind === 'server' && serverRegistration && serverRegistration !== this.serverRegistration && !signal.aborted &&
          this.identity === identity && this.cloudflareMember()?.credential.pass === claim.credential.pass) {
        this.serverRegistration = serverRegistration
        void this.saveBook().catch(() => undefined)
      }
      if (reconnectUntil === undefined) return token
      return { token, reconnectUntil, canReuse: () => this.identity === identity && this.standing === 'member' &&
        !this.admissionDenied && !this.legacyBinding && !this.accountPaused() &&
        (kind === 'server' || this.options.account?.who()?.user === claim.credential.account) &&
        this.cloudflareMember()?.credential.pass === claim.credential.pass }
    } catch (error) {
      if (!manages && !signal.aborted && !this.joiningInvite && this.identity === identity &&
          this.cloudflareMember()?.credential.pass === claim.credential.pass && error instanceof RelayResponseError && error.status === 403) {
        const book = this.book
        const origin = new URL(relayHttp(this.options.courier)).origin
        if (identity && book?.recognizesReplacement(error.recoveredFrom, claim.credential.account, origin, this.now)) {
          if (error.recoveryGrant) {
            this.admissionDenied = true
            const pending = { book, proof: error.recoveredFrom, grant: error.recoveryGrant, since: Date.now() }
            this.recoveryNotice = pending
            return this.reconnectFromRecovery(pending, identity, claim, access, signal)
          }
          this.stopRecoveryReconnect(REPLACEMENT_INVITATION)
        } else {
          this.stopRecoveryReconnect('Ask the managing computer for a new invitation to reconnect.')
        }
      }
      throw error
    }
  }

  private stopRecoveryReconnect(problem: string): void {
    this.recoveryNotice = undefined
    this.admissionDenied = true
    this.problem = problem
    this.link?.stop()
    this.emit('changed')
  }

  private async reconnectFromRecovery(pending: NonNullable<Reach['recoveryNotice']>, identity: Identity,
    claim: { owner: Pass; credential: RelayPass }, access: Parameters<typeof admitCloudflare>[3], signal: AbortSignal): Promise<string> {
    const { book: former, proof } = pending
    const member = former.trusted(identity.device, this.now)
    const reject = () => new RelayResponseError(403, REPLACEMENT_INVITATION)
    const current = () => this.recoveryNotice === pending && this.book === former && this.identity === identity && !this.joiningInvite
    try {
      if (!member || this.now >= proof.at + RECOVERY_WINDOW_MS) throw reject()
      const scope = recoveryScope(proof)
      const key = handoffKey(pairKey(identity, proof.owner), scope)
      const request = lock(key, identity.device, proof.owner.device, { kind: 'recovery-request', member })
      const reply = await requestHandoff(this.options.courier, scope, identity, claim.owner, claim.credential, request, pending.grant, signal, nodeRelayPost)
      signal.throwIfAborted()
      if (!current()) throw new Error('The device group changed.')
      if (!reply) {
        if (this.problem !== RECOVERY_WAITING) {
          this.problem = RECOVERY_WAITING
          this.emit('changed')
        }
        throw new RecoveryWaiting(pending.since)
      }
      let welcome: { kind?: string; adder: Pass; book: BookData; relayPass: unknown }
      try { welcome = unlock(key, reply) } catch { throw reject() }
      const book = welcome?.kind === 'recovery-approval' && welcome.book && Book.joined(identity.device, welcome.adder, welcome.book, this.now)
      const me = book ? book.trusted(identity.device, this.now) : undefined
      const credential = me && acceptRelayPass(welcome.relayPass, welcome.adder, me, this.now)
      const anchor = former.data([]).recovery
      if (!book || !anchor || credential?.account !== scope.account || me?.role !== member.role ||
          !verifiesGroupRecovery(proof, anchor, book.data([]).recovery, welcome.adder, scope.account, scope.origin, this.now)) throw reject()
      const successorAccess = typeof access === 'string' ? access : { ...identity, serverRegistration: null }
      const admission = await admitCloudflare(this.options.courier, welcome.adder, credential, successorAccess, signal, undefined, nodeRelayPost)
      signal.throwIfAborted()
      if (!current() || this.accountPaused()) throw new Error('The device group changed.')
      this.acceptingRecovery = true
      try {
        if (!await this.installCloudflareMembership(book, credential, current, admission.serverRegistration)) throw new Error('The device group changed.')
      } finally { this.acceptingRecovery = false }
      this.emit('changed')
      return admission.token
    } catch (error) {
      if (current() && !signal.aborted && error instanceof RelayResponseError && (error.status === 403 || error.status === 404)) {
        this.stopRecoveryReconnect(REPLACEMENT_INVITATION)
      }
      throw error
    }
  }

  private bookNote(member: Pass): Extract<Note, { kind: 'book' }> {
    const relayPass = this.identity && this.boundAccount &&
      this.book?.manages(this.identity.device) ? issueRelayPass(this.identity, this.boundAccount, member) : undefined
    return { kind: 'book', book: this.book!.for(member), ...(relayPass ? { relayPass } : {}),
      ...(this.deviceSessions ? { noise: 1 } : {}),
      ...TASK_DELIVERY_FEATURES, actionReceiptResume: true,
      ...(this.options.kind === 'computer' && member.role !== 'phone' ? TASK_SYNC_FEATURES : {}) }
  }

  private sendMail(device: string, message: DeviceMail, allowed: () => boolean): Promise<void> {
    const identity = this.identity
    const book = this.book
    const transmit = (delivery: DeliveryStamp) => {
      if (this.deviceSessions && !this.deviceSessions.channel(device)) return Promise.resolve()
      return this.send(device, { kind: 'mail', delivery, message })
    }
    if (canMail(message) && this.taskDelivery.mail(device, transmit, () =>
      this.identity === identity && this.book === book && !!book?.trusted(device, this.now) &&
      !this.legacyBinding && !this.accountPaused() && allowed())) return Promise.resolve()
    return this.send(device, message)
  }

  private async send(device: string, note: Note, timeout?: number, taskDelivery?: TaskDeliveryOptions): Promise<void> {
    const book = this.book
    const identity = this.identity
    const link = this.link
    const welcome = link?.welcome
    const pass = book?.trusted(device, this.now)
    if (!pass || (this.options.kind === 'server' && pass.role === 'server') ||
        !identity || this.link?.state !== 'member' || this.link.welcome?.connection !== 'on') {
      throw new Error('Remote access to this device is unavailable.')
    }
    if (note.kind.startsWith('geni-') && !this.deviceSessions?.channel(device))
      throw new Error('Open a secure connection to this Geni first.')
    const keep = note.kind === 'book'
    const sessions = this.deviceSessions
    if (!keep && sessions && !sessions.channel(device)) {
      await sessions.wait(device)
      if (this.link !== link || this.link?.welcome !== welcome || this.book !== book ||
          !book?.trusted(device, this.now) || this.accountPaused() || this.legacyBinding)
        throw new CourierError('later', 'The secure device connection is reconnecting.')
    }
    const seal = (message: Note, previous?: Box): Box => {
      const channel = sessions?.channel(device)
      if (channel) return channel.seal(reachNoteBytes(message))
      if (sessions && !keep) {
        if (sessions.updateRequired(device)) throw new Error(`Update Togle on ${pass.name} to reconnect.`)
        throw new CourierError('later', 'The secure device connection is reconnecting.')
      }
      return previous ?? lockBytes(this.keyFor(pass), identity.device, device, reachNoteBytes(message))
    }
    const transmit = (box: Box) => this.sendBox(box, keep, timeout)
    if (taskDelivery && isTaskDeliveryNote(note)) {
      const revision = this.sharingRevision
      const owner = this.managingDesktop()
      const { chat, control, usage } = this.deviceAccess
      const allowed = () => this.book === book && this.identity === identity && this.sharingRevision === revision &&
        this.standing === 'member' && !this.accountPaused() && !this.legacyBinding && this.online.has(device) &&
        this.deviceAccess.chat === chat && this.deviceAccess.control === control && this.deviceAccess.usage === usage &&
        this.managingDesktop() === owner &&
        book?.trusted(device, this.now)?.role === pass.role
      return this.taskDelivery.send(device, (delivery, previous) => seal(delivery ? { ...note, delivery } : note, previous),
        transmit, allowed, taskDelivery)
    }
    return transmit(seal(note))
  }

  private async sendBox(box: Box, keep: boolean, timeout?: number): Promise<void> {
    if (this.link?.state !== 'member' || this.link.welcome?.connection !== 'on')
      throw new Error('Remote access to this device is unavailable.')
    await this.link!.request({ t: 'send', box, keep }, timeout)
  }

  /** A device came online (or this one did): it gets this device's book, its tasks when it may see them, and a wish for its own. */
  private async greet(device: string, justConnected = false): Promise<void> {
    const pass = this.book?.trusted(device, this.now)
    if (!pass || (this.options.kind === 'server' && pass.role === 'server')) return
    try {
      this.deviceSessions?.greet(device)
      const book = this.send(device, this.bookNote(pass))
      if (this.deviceSessions?.updateRequired(device)) { await book; return }
      this.publishHostUpdates(device)
      // Task sync can begin before the relay acknowledges the book.
      await Promise.allSettled([
        book,
        pass.role !== 'server' && this.options.tasks ? this.greetTasks(pass, justConnected) : undefined,
        this.options.kind !== 'server' && pass.role !== 'phone' ? this.wantTasks(device, { greeting: true }) : undefined
      ])
    } catch { /* offline again; it is greeted when it is back */ }
  }

  private async sendBookToAll(): Promise<void> {
    const sent: Promise<void>[] = []
    for (const device of this.online) {
      const pass = this.book?.trusted(device, this.now)
      if (pass) sent.push(this.send(device, this.bookNote(pass)).catch(() => undefined))
    }
    await Promise.all(sent)
  }

  private taskPeer(device: string): TaskPeer {
    const peer = this.taskPeers.get(device) ?? {}
    this.taskPeers.set(device, peer)
    return peer
  }

  private greetTasks(pass: Pass, justConnected: boolean): Promise<void> | undefined {
    const device = pass.device
    const peer = this.taskPeer(device)
    if (peer.sending || peer.sent || peer.waitingForResume) return
    const full = () => {
      peer.greeted = true
      return this.sendTasks(pass)
    }
    if (!justConnected && !this.retainedTaskReports.has(device)) return full()
    // Let a compatible reader request its last version, with a full list as the fallback.
    peer.waitingForResume = setTimeout(() => {
      peer.waitingForResume = undefined
      if (this.taskPeers.get(device) === peer && this.connectedDevice(device, pass.role)) void full().catch(() => undefined)
    }, TASK_GREETING_WAIT_MS)
    peer.waitingForResume.unref?.()
  }

  private resetTaskPeer(device: string, reconnecting = false): void {
    this.agentSetup.close(device)
    this.codexLogin.close(device)
    this.browserLogin.close(device)
    this.geni.close(device)
    const peer = this.taskPeers.get(device)
    clearTimeout(peer?.recovery?.timer)
    clearTimeout(peer?.awaitingReport?.timer)
    clearTimeout(peer?.waitingForResume)
    if (!reconnecting) this.retainedTaskReports.delete(device)
    else if (peer?.canResume && peer.sent && this.book?.trusted(device, this.now)) {
      const { snapshot, resumeReply: _resumeReply, ...report } = peer.sent
      const digest = createHash('sha256').update(snapshot).digest('base64url')
      this.retainedTaskReports.delete(device)
      this.retainedTaskReports.set(device, { at: report.at, digest, report })
      // Older entries can still confirm a match using their digest.
      for (const older of [...this.retainedTaskReports.values()].slice(0, -RETAINED_TASK_LIST_LIMIT)) older.report = undefined
    }
    this.taskPeers.delete(device)
    this.receivedReports.delete(device)
  }

  private resetTaskPeers(reconnecting = false): void {
    this.agentSetup.close()
    this.codexLogin.close()
    this.browserLogin.close()
    this.geni.close()
    for (const device of this.taskPeers.keys()) this.resetTaskPeer(device, reconnecting)
    if (!reconnecting) this.retainedTaskReports.clear()
    this.receivedReports.clear()
    this.lastWakeTaskCheckAt = undefined
  }

  private wantTasks(device: string, { greeting, base }: Pick<TaskListRequest, 'greeting' | 'base'> = {}): Promise<void> {
    const computer = this.options.kind === 'computer'
    const pass = this.book?.trusted(device, this.now)
    let resume: TaskResumeRequest | undefined
    const send = () => {
      const checks = computer && !this.receivedReports.has(device) ? this.outbox.receiptChecks(device) : []
      return this.send(device, {
        kind: 'want', at: this.now, ...(computer ? TASK_SYNC_FEATURES : {}),
        ...(computer && greeting ? { greeting: true } : {}), ...(base === undefined ? {} : { base }), ...(resume ? { resume } : {}),
        ...(checks.length ? { replyChecks: checks } : {})
      }, TASK_REPORT_WAIT_MS)
    }
    if (computer && greeting && pass && pass.role !== 'phone' &&
        !this.receivedReports.has(device)) {
      const peer = this.taskPeer(device)
      if (peer.awaitingReport || peer.recovery) return Promise.resolve()
      const cached = this.remote.get(device)
      if (cached) resume = taskResumeRequest(cached)
      peer.awaitingReport = waitForTaskReport(() => this.recoverTaskReport(pass, 0), resume, send)
    }
    return send()
  }

  private sendTasks(pass: Pass, { updated, revision = this.sharingRevision, deltaFrom = updated ? true : undefined, resume, replyChecks }: {
    updated?: () => Promise<TaskView[]>; revision?: number; deltaFrom?: true | number; resume?: TaskResumeRequest; replyChecks?: ReplyReceiptCheck[]
  } = {}): Promise<void> {
    const peer = this.taskPeer(pass.device)
    // A publication queued behind a full reply reads the tasks after that reply.
    const read = peer.sending && updated ? () => this.viewableTasks() : updated
    const publish = () => this.publishTasks(pass, peer, read, revision, deltaFrom, resume, replyChecks)
    const sending = peer.sending ? peer.sending.catch(() => undefined).then(publish) : publish()
    peer.sending = sending
    return sending.finally(() => {
      if (peer.sending !== sending) return
      peer.sending = undefined
      if (peer.updatePending && this.taskPeers.get(pass.device) === peer) this.shareTasks()
    })
  }

  private mayContinueCodex(pass: Pass, task: TaskView): boolean {
    if (this.options.kind !== 'server' || !this.shareTerminalSessions || !this.access.shareTerminalHistory ||
        !canReopenChat(task) || task.accountChanged || !this.access.mayRead(pass) || !this.access.mayReply(pass)) return false
    // A phone must have its own keyboard grant. It only receives an offer for
    // saved Chat, never a live takeover or the managing desktop's offer.
    if (pass.role === 'phone') return this.access.mayDrivePhoneTerminal(pass) && this.connectedDevice(pass.device, 'phone')
    return pass.role === 'computer' && this.access.mayManageHost(pass.device) && this.access.mayUseTerminal(pass.device)
  }

  private async publishTasks(pass: Pass, peer: TaskPeer, updated: (() => Promise<TaskView[]>) | undefined, revision: number,
    deltaFrom?: true | number, resume?: TaskResumeRequest, replyChecks?: ReplyReceiptCheck[]): Promise<void> {
    const canAct = this.access.mayControl(pass.device)
    const current = () => revision === this.sharingRevision && this.taskPeers.get(pass.device) === peer && canAct === this.access.mayControl(pass.device)
    if (!current()) return
    const phone = pass.role === 'phone'
    const choices = canAct && this.access.takesAnswers()
    const canView = this.access.mayView(pass)
    const reports = phone && canView && this.access.sharesConversationsWith('phone')
    const desktopReports = pass.role === 'computer' && canView && this.access.sharesConversationsWith('computer')
    const desktopChat = canAct && desktopReports && this.access.takesChatFrom('computer', 'send-message') && this.access.takesReplies()
    const receiptLookup = replyChecks ? this.matchReplyReceipts(pass, replyChecks).catch(() => []) : undefined
    // A phone is told the sessions of a host that shares conversations with phones, and nothing of any other.
    const list = !canView || (phone && !reports) ? [] : await (updated ? updated() : this.viewableTasks())
    if (!current() || canView !== this.access.mayView(pass)) return
    const terminalAllowed = pass.role === 'computer' && this.access.mayUseTerminal(pass.device)
    const scope = { device: pass.device, revision }
    const canType = terminalAllowed || this.access.mayDrivePhoneTerminal(pass)
    const controls = canType ? { ...scope, approve: !!this.options.tasks?.decideApproval, yolo: !!this.options.tasks?.setYolo } : undefined
    const root = this.access.sharingFolder()
    const terminalTasks = controls && root ? this.sharesAllSessions() ? await this.tasksInFolder(list, root) : list : []
    const terminalKeys = new Set(terminalTasks.map(task => task.key))
    const chatRole = this.access.holdsAs('chat', pass.device)
    const chatAllowed = chatRole !== undefined
    const phoneControls = pass.role === 'computer' && this.access.hasPhoneControls(pass)
    const allowAttachments = desktopReports && !!this.options.attachmentFolder && chatRole !== 'phone'
    // Keep local evidence of active commands for the handoff check. Strip it only from the outgoing summary.
    const selected = recentTasks(list, this.now)
    const recent = this.options.kind === 'server' && this.shareTerminalSessions
      ? selected.map(task => task.mine ? task : { ...task, line: '', pending: [], commandsRunning: false })
      : selected
    const phoneApproval = this.options.tasks?.decideApproval && this.access.mayApproveFromPhone(pass) ? scope : undefined
    const tasks = reports ? sharePhoneSummaries(this.shareTerminalSessions || this.access.shareTerminalHistory ? recent : this.reportTasks(list),
      choices, canAct && this.access.takesReplies() && chatAllowed, phoneApproval)
      : phone ? [] : recent.map(task => shareTask(task, choices, desktopChat && chatAllowed,
        terminalKeys.has(task.key) ? controls : undefined))
    const desktopHandoff = desktopChat && this.shareTerminalSessions && (terminalAllowed || this.book?.manages(pass.device))
    const chatOnly = this.access.mayContinueFromChat(pass)
    const terminalHandoff = desktopHandoff || chatOnly ? this.options.tasks?.terminalHandoff : undefined
    const localByKey = terminalHandoff ? new Map(list.map(task => [task.key, task])) : undefined
    const watching = phone && this.access.mayWatchTerminal(pass)
    const terminals = new Map((watching ? list : terminalTasks).map(task => [task.key, task]))
    await Promise.all(tasks.map(async task => {
      if (task.mine) {
        if (root && desktopReports && terminalKeys.has(task.key) && task.state === 'working' &&
            list.some(row => row.key === task.key && row.folder === root)) {
          const work = this.options.tasks?.workIdentity?.(task.key)
          if (work) task.work = work
        }
        if (phoneControls) {
          task.canRefuse = false
          task.canEndCommands = false
          task.canStop = desktopChat && chatAllowed
        }
        const session = terminals.get(task.key)
        const granted = !!session && canType && terminalKeys.has(task.key) && !session.background
        if (session && (hasTerminal(session) || (granted && session.folderTerminal))) {
          task.remoteTerminal = true
          if (!phone) task.terminalPanes = true
          if (granted && session.paneKeys && this.options.tasks?.changePane) {
            task.terminalPanes = true
            task.panes = { token: remotePaneToken(session, scope), keys: session.paneKeys,
              ...(session.folderTerminal ? { mainShell: true as const } : {}) }
          }
        }
        if (phone && session?.yolo && granted && controls?.yolo) {
          task.yolo = { enabled: session.yolo.enabled, token: remoteYoloToken(session.yolo, session.key, scope), timed:true }
        }
        return
      }
      if (this.access.shareTerminalHistory && (reports || desktopReports)) task.canRead = true
      const local = localByKey?.get(task.key)
      if (chatOnly && (!local || !canReopenChat(local))) return
      const offer = local && await terminalHandoff?.offer(local, chatOnly)
      if (offer?.kind === 'saved' && local && profileAgent(local.runner) === 'codex' && !this.mayContinueCodex(pass, local)) return
      if (chatOnly) {
        const token = chatContinueToken(offer)
        if (token) task.handoff = { kind: 'saved', token }
        return
      }
      if (offer?.needsTerminal && !terminalKeys.has(task.key)) return
      if (offer) task.handoff = offer.kind === 'saved' && offer.token && local && profileAgent(local.runner) === 'claude' &&
        terminalKeys.has(task.key) && this.options.tasks?.reviewFolder ? { ...offer, reviewClaudeFolder: true } : offer
      if (offer?.kind === 'terminal' && offer.token && !offer.interrupts) task.takeOverToken = offer.token
    }))
    const start = terminalAllowed ? await this.startOffer(pass.device) : undefined
    const receipts = receiptLookup && await receiptLookup
    if (!current() || canView !== this.access.mayView(pass) || chatRole !== this.access.holdsAs('chat', pass.device) ||
        (pass.role === 'computer' && phoneControls !== this.access.hasPhoneControls(pass))) return
    const groups = root && pass.role === 'computer' && this.options.tasks?.groups
      ? this.groupList(recentTasks(list, this.now), root).map(row => row.group) : undefined
    const agentUsage = reports ? this.access.phoneSeesUsage(pass) : desktopReports && this.access.managerSeesUsage(pass)
    const manager = this.managingDesktop()
    const canManagePhones = !!manager && this.access.maySetPhoneAccess(manager)
    const phoneAccess = canManagePhones && pass.device === manager ? this.access.phoneAccessRoster(!!this.options.tasks?.changePane && this.access.mayUseTerminal(pass.device)) : undefined
    const managerIsHere = manager === this.identity?.device && this.access.setsPhoneAccessHere()
    const settings = { ...(reports ? { phoneReports: true, phoneChatChanges: true as const, canAct: choices } : phone ? {} : { canAct }),
      ...(peer.chatFollow && (reports || desktopReports) ? { chatFollow: true as const } : {}),
      ...(reports || agentUsage ? { agentUsage } : {}),
      ...(phoneAccess ? { phoneAccess } : {}),
      ...(reports && (canManagePhones || managerIsHere) ? { phoneAccessViaManager: this.access.phoneAccessLevel(pass.device) } : {}),
      ...(allowAttachments ? { attachments: true } : {}),
      ...(terminalAllowed && this.options.attachmentFolder ? { fileActions: true } : {}),
      ...(desktopReports ? { desktopReports: true } : {}), ...(start ? { start } : {}), ...(groups ? { groups } : {}),
      ...(this.sharesAllSessions() && (reports || desktopReports) ?
        { sessionCatalog: { id: this.sessionCatalogId(), more: list.length > recent.length } } : {}) }
    const { report, snapshot } = prepareTaskReport({ tasks, ...settings })
    const requestedBase = resume?.base ?? deltaFrom
    // A request that names a report proves the reader has that version, even if its receipt was lost.
    if (peer.unconfirmed?.revision === revision && peer.unconfirmed.at === requestedBase) {
      peer.sent = peer.unconfirmed
      peer.unconfirmed = undefined
      this.retainedTaskReports.delete(pass.device)
    }
    const sent = peer.sent?.revision === revision ? peer.sent : undefined
    if (sent && sent.at === requestedBase) sent.confirmed = true
    const confirmsReports = this.taskDelivery.canConfirmReports(pass.device)
    // A missing receipt leaves the reader's current version unknown. Send a full list if it has not named a base.
    const previous = confirmsReports && (updated || deltaFrom === true) && !sent?.confirmed ? undefined : sent
    const previousReply = previous?.resumeReply
    const timeout = TASK_REPORT_WAIT_MS
    // Requested reports still use the reader's existing retry. Their receipts can also establish a change base.
    const sendReport = (note: TaskDeliveryNote, publication?: TaskPublication) => {
      const applied = confirmsReports && publication ? {
        at: publication.at, confirm: () => { publication.confirmed = true }
      } : undefined
      return this.send(pass.device, receipts?.length ? { ...note, replyReceipts: receipts } : note, timeout,
        updated || applied ? { replay: !!updated, report: applied } : undefined)
    }
    // A retry of the same greeting keeps the report's version in case both replies arrive.
    if (resume && previousReply && previous?.snapshot === snapshot && matchesTaskResume(previousReply.resume, resume, resume.base) &&
        (previousReply.kind === 'tasks-current' || resume.changes === true)) return sendReport(previousReply, previous)
    // A matching base confirms the peer already has this snapshot.
    if (!resume && !receipts?.length && previous?.snapshot === snapshot && (updated || deltaFrom === previous.at)) return
    const { tasks: published, ...publishedSettings } = report
    const metadata = JSON.stringify(publishedSettings)
    const at = this.lastTaskReportAt = Math.max(this.now, this.lastTaskReportAt + 1)
    const confirmation = resume && at > resume.base ? { base: resume.base, nonce: resume.nonce } : undefined
    const retained = confirmation && !peer.sent ? this.retainedTaskReports.get(pass.device) : undefined
    const retainedBase = retained?.at === confirmation?.base ? retained : undefined
    const sentBase = previous?.at === confirmation?.base ? previous : undefined
    const unchanged = confirmation && (sentBase?.snapshot === snapshot ||
      (retainedBase && retainedBase.digest === createHash('sha256').update(snapshot).digest('base64url')) ||
      (resume?.snapshotToken && resume.snapshotToken === taskReportToken(report)))
    const cached = sentBase ?? retainedBase?.report
    const resumeBase = resume?.changes === true && cached?.revision === revision ? cached : undefined
    const allowChanges = deltaFrom === true || (deltaFrom !== undefined && deltaFrom === previous?.at)
    const base = resumeBase ?? (allowChanges ? previous : undefined)
    const changes = !unchanged && peer.changeOptions && base?.metadata === metadata
      ? taskChanges(base.tasks, published, peer.changeOptions) : undefined
    const delta: TaskListDelta | undefined = changes && base ? { kind: 'task-changes', at, base: base.at, ...changes,
      ...(resumeBase && confirmation ? { resume: confirmation } : {}) } : undefined
    const note: TaskListReport | TaskListCurrent | TaskListDelta = unchanged && confirmation ? { kind: 'tasks-current', at, resume: confirmation } :
      delta && Buffer.byteLength(JSON.stringify(delta)) < Buffer.byteLength(snapshot) ? delta : { kind: 'tasks', ...report, at }
    const resumeReply = note.kind === 'tasks-current' || (note.kind === 'task-changes' && note.resume) ? note : undefined
    const publication = { at, revision, snapshot, metadata, tasks: published, resumeReply }
    peer.sent = undefined
    peer.unconfirmed = publication
    await sendReport(note, publication)
    if (current()) {
      peer.sent = publication
      peer.unconfirmed = undefined
      this.retainedTaskReports.delete(pass.device)
    }
  }

  private reportTasks(tasks: TaskView[]): TaskView[] {
    return recentTasks(tasks.filter(task => task.mine), this.now)
  }

  private async localTasks(view?: 'managed'): Promise<TaskView[]> {
    const folder = this.access.sharingFolder()
    if (!folder) return []
    return this.tasksInFolder(this.withSessionVisibility(await this.options.tasks!.list(view)), folder)
  }

  private async viewableTasks(view?: 'managed'): Promise<TaskView[]> {
    if (!this.sharesAllSessions()) return this.localTasks(view)
    return this.withSessionVisibility(await this.options.tasks!.list(view))
  }

  private withSessionVisibility(tasks: TaskView[]): TaskView[] {
    if (!this.sharesAllSessions()) return tasks
    const visibility = this.options.tasks?.groups?.get().visibility ?? {}
    return tasks.filter(task => !visibility[task.key])
  }

  private sessionCatalogId(): string {
    return createHash('sha256').update(`${this.startEpoch}:${this.deviceAccessScope}:${this.sharingRevision}`).digest('base64url')
  }

  private async tasksInFolder(tasks: TaskView[], folder: string): Promise<TaskView[]> {
    const server = this.options.kind === 'server'
    if (!path.isAbsolute(folder)) return []
    const workspace = path.resolve(folder)
    const eligible = tasks.filter(task => (!server || task.mine || this.shareTerminalSessions) && path.isAbsolute(task.folder))
    const inFolder = this.shareSubfolders ? eligible : eligible.filter(task => path.relative(workspace, task.folder) === '')
    return this.shareSubfolders || (!server && this.access.shareTerminalHistory)
      ? tasksWithinFolder(workspace, inFolder) : inFolder
  }

  private shareTasks(changed = false): void {
    if (this.standing !== 'member' || !this.options.tasks || !this.online.size) return
    if (this.sharing) {
      if (changed) this.sharing.again = true
      return
    }
    const revision = this.sharingRevision
    const ready: Pass[] = []
    for (const device of this.online) {
      const pass = this.book?.get(device)
      // A server only runs agents: it doesn't see the person's other devices.
      if (!pass || pass.role === 'server') continue
      const peer = this.taskPeers.get(device)
      if (!changed && !peer?.updatePending) continue
      // A device with an outstanding send only needs the latest task list when it can catch up.
      if (peer?.sending || peer?.waitingForResume) { peer.updatePending = true; continue }
      if (peer) peer.updatePending = false
      if (this.connectedDevice(device, pass.role)) ready.push(pass)
    }
    if (!ready.length) return

    const sharing: TaskSharing = {
      again: false,
      timer: setTimeout(() => {
        if (this.sharing !== sharing) return
        this.sharing = undefined
        this.shareTasks(sharing.again)
      }, TASKS_WAIT_MS)
    }
    this.sharing = sharing
    sharing.timer.unref?.()
    let list: Promise<TaskView[]> | undefined
    const read = () => list ??= this.viewableTasks()
    for (const pass of ready) void this.sendTasks(pass, { updated: read, revision }).catch(() => undefined)
  }

  private acceptTaskReport(report: DeviceTasks, replyReceipts?: ReplyReceiptMatch[]): void {
    const { device } = report
    const peer = this.taskPeers.get(device)
    if (peer) {
      clearTimeout(peer.awaitingReport?.timer)
      peer.awaitingReport = undefined
    }
    if (peer?.recovery) {
      clearTimeout(peer.recovery.timer)
      peer.recovery = undefined
    }
    this.remote.set(device, report)
    this.browserLogin.check(device, report.start?.codexLoginResult)
    this.receivedReports.add(device)
    this.taskReadiness?.taskReport()
    this.outbox.wake(device, replyReceipts)
    this.checkRemoteRequests()
    this.emit('changed')
  }

  private recoverTaskReport(pass: Pass, at: number): void {
    const { device, role } = pass
    const peer = this.taskPeer(device)
    clearTimeout(peer.awaitingReport?.timer)
    peer.awaitingReport = undefined
    if (peer.recovery) {
      peer.recovery.at = Math.max(peer.recovery.at, at)
      return
    }
    const recovery: NonNullable<TaskPeer['recovery']> = { at }
    peer.recovery = recovery
    if (this.receivedReports.delete(device)) this.emit('changed')
    let retryMs = TASK_REPORT_RETRY_MS
    const request = () => {
      if (peer.recovery !== recovery || this.taskPeers.get(device) !== peer) return
      if (!this.connectedDevice(device, role)) { peer.recovery = undefined; return }
      void this.wantTasks(device).catch(() => undefined).finally(() => {
        if (peer.recovery !== recovery || this.taskPeers.get(device) !== peer) return
        recovery.timer = setTimeout(request, retryMs)
        recovery.timer.unref?.()
        retryMs = Math.min(retryMs * 2, TASK_REPORT_MAX_RETRY_MS)
      })
    }
    request()
  }

  private async renew(): Promise<void> {
    void this.attachmentInbox.prune(this.options.attachmentFolder, this.now).catch(() => undefined)
    if (!await this.renewBook()) return
    await this.sendBookToAll()
    this.emit('changed')
  }

  private async renewBook(): Promise<boolean> {
    const { book, identity } = this
    if (this.standing !== 'member' || this.options.kind !== 'computer' || !identity || !book?.manages(identity.device)) return false
    const pending = this.bookRenewal?.book === book ? this.bookRenewal : undefined
    if (pending?.saving) return pending.saving
    if (!book.renew(identity, this.now).length && !pending) return false
    // Keep the renewal pending if saving fails, even though the book already has the new passes in memory.
    const renewal: BookRenewal = pending ?? { book }
    this.bookRenewal = renewal
    renewal.saving = this.saveBook().then(() => {
      if (this.bookRenewal === renewal) this.bookRenewal = undefined
      return this.book === book
    }).finally(() => { renewal.saving = undefined })
    return renewal.saving
  }

  private receiveTaskReport(pass: Pass, note: TaskDeliveryNote): void {
    switch (note.kind) {
      case 'tasks': {
        if (this.options.kind === 'server' || pass.role === 'phone' || !taskReportTime(note.at)) return
        const previous = this.remote.get(pass.device)
        const minimum = Math.max(previous?.at ?? 0, this.taskPeers.get(pass.device)?.recovery?.at ?? 0)
        if (note.at < minimum) return
        if (!isTaskList(note.tasks)) return this.recoverTaskReport(pass, previous?.at ?? 0)
        const groups = this.options.kind === 'computer' ? receivedGroups(note.groups) : undefined
        const phoneAccess = this.options.kind === 'computer' && this.identity &&
          this.book?.manages(this.identity.device) ? readHostPhoneAccess(note.phoneAccess) : undefined
        this.acceptTaskReport({
          device: pass.device, name: pass.name, role: pass.role, online: true, tasks: note.tasks, at: note.at,
          ...(typeof note.canAct === 'boolean' ? { canAct: note.canAct } : {}),
          ...(note.phoneReports === true ? { phoneReports: true } : {}),
          ...(note.phoneReports === true && note.phoneChatChanges === true ? { phoneChatChanges: true } : {}),
          ...(note.chatFollow === true ? { chatFollow: true } : {}),
          ...(this.options.kind === 'computer' && note.desktopReports === true ? { desktopReports: true } : {}),
          ...(isSessionCatalog(note.sessionCatalog) ? { sessionCatalog: note.sessionCatalog } : {}),
          ...(this.options.kind === 'computer' && note.attachments === true ? { attachments: true } : {}),
          ...(this.options.kind === 'computer' && note.fileActions === true ? { fileActions: true } : {}),
          ...(this.options.kind === 'computer' && note.agentUsage === true ? { agentUsage: true } : {}),
          ...(phoneAccess ? { phoneAccess } : {}),
          ...(this.options.kind === 'computer' && startOfferValid(note.start) ? { start: note.start } : {}),
          ...(groups ? { groups } : {})
        }, note.replyReceipts)
        return
      }
      case 'task-changes': {
        if (this.options.kind === 'server' || pass.role === 'phone' || !taskReportTime(note.at) ||
          !taskReportTime(note.base) || note.at <= note.base) return
        const resumed = note.resume !== undefined
        if (resumed && (!this.online.has(pass.device) ||
            !matchesTaskResume(note.resume, this.taskPeers.get(pass.device)?.awaitingReport?.resume, note.base))) return
        const previous = this.remote.get(pass.device)
        if (previous && note.at <= previous.at) return
        // A malformed report must not set the minimum version of its replacement.
        if (!validTaskChanges(note)) return this.recoverTaskReport(pass, previous?.at ?? 0)
        if (!previous || previous.at !== note.base) return this.recoverTaskReport(pass, note.at)
        const tasks = applyTaskChanges(previous.tasks, note)
        if (!tasks) return this.recoverTaskReport(pass, previous.at)
        if (!resumed && !this.receivedReports.has(pass.device)) return this.recoverTaskReport(pass, note.at)
        this.acceptTaskReport({ ...previous, name: pass.name, role: pass.role, online: true, tasks, at: note.at }, note.replyReceipts)
        return
      }
      case 'tasks-current': {
        if (this.options.kind !== 'computer' || pass.role === 'phone' || !this.online.has(pass.device) ||
            !taskReportTime(note.at)) return
        const pending = this.taskPeers.get(pass.device)?.awaitingReport?.resume
        const cached = this.remote.get(pass.device)
        if (cached && note.at > cached.at && matchesTaskResume(note.resume, pending, cached.at))
          this.acceptTaskReport({ ...cached, name: pass.name, role: pass.role, online: true, at: note.at }, note.replyReceipts)
        return
      }
    }
  }

  private async received(box: Box, receivedAt?: number): Promise<void> {
    if (this.accountPaused() || this.legacyBinding) return
    if (!this.identity || box.to !== this.identity.device || this.standing !== 'member') return
    const link = this.link
    const welcome = link?.welcome
    const book = this.book
    if (!book || link?.state !== 'member' || welcome?.connection !== 'on') return
    const trusted = book.trusted(box.from, this.now)
    const pass = trusted ?? book.ownerPass(box.from)
    if (!pass || (this.options.kind === 'server' && pass.role === 'server')) return
    let note: Note
    let protectedBySession = false
    try {
      const plain = trusted && this.deviceSessions?.open(box)
      protectedBySession = !!plain
      note = plain ? readDeviceNote<Note>(plain) : openReachNote(this.keyFor(pass), box)
    } catch { return }
    if (!note || typeof note !== 'object' || (!trusted && note.kind !== 'book')) return
    if (isSessionNote(note)) {
      if (trusted && this.deviceSessions) await this.deviceSessions.receive(pass.device, note, protectedBySession)
      return
    }
    if (this.deviceSessions && !protectedBySession && note.kind !== 'book') return
    if (note.kind === 'mail') {
      const message = receiveDeviceMail(pass.device, note, this.taskDelivery, delivery => {
        void this.send(pass.device, { kind: 'task-delivery-ack', delivery }).catch(() => undefined)
      })
      if (!message) return
      note = message
    }
    if (note.kind === 'task-delivery-ack') {
      this.taskDelivery.confirm(pass.device, note.delivery, note.appliedAt)
      return
    }
    if (isTaskDeliveryNote(note)) {
      if (note.delivery === undefined) return this.receiveTaskReport(pass, note)
      const received = this.taskDelivery.receive(pass.device, note.delivery)
      if (!received) return
      if (received.first) this.receiveTaskReport(pass, note)
      const current = this.receivedReports.has(pass.device) && this.remote.get(pass.device)?.at === note.at
      void this.send(pass.device, { kind: 'task-delivery-ack', delivery: received.delivery, ...(current ? { appliedAt: note.at } : {}) })
        .catch(() => undefined)
      return
    }
    switch (note.kind) {
      case 'pair-approval': return this.approveDelegatedPair(pass, note)
      case 'pair-decision':
        if (book.manages(pass.device)) this.pairingApproval.receive(note)
        return
      case 'book': {
        // This device's own membership starts with an invitation. A pass for it here that names another time of joining means
        // the managing computer removed it and added it again, and the welcome never arrived: it asks for the invitation again.
        const mine = book.get(this.identity.device)
        const sent = Array.isArray(note.book?.members) ? note.book.members.find(member => isPass(member) && member.device === mine?.device) : undefined
        if (mine && sent && sent.joinedAt !== mine.joinedAt && sent.issuedAt > mine.issuedAt && sent.sign === mine.sign &&
            sent.agree === mine.agree && passHolds(sent, book.issuers(), this.now)) {
          return this.stopRecoveryReconnect('Ask the managing computer for a new invitation to reconnect.')
        }
        const newlyTrusted: string[] = []
        const changed = book.merge(note.book, this.now, newlyTrusted)
        if (book.wasRemoved(this.identity.device)) return this.letGo()
        if (changed) {
          this.taskDelivery.forgetRemoved(device => book.wasRemoved(device))
          for (const device of this.hostUpdates.keys()) if (book.wasRemoved(device)) this.hostUpdates.delete(device)
          for (const device of this.sentHostUpdates.keys()) if (book.wasRemoved(device)) this.sentHostUpdates.delete(device)
          for (const device of this.online) if (book.wasRemoved(device)) this.deviceSessions?.disconnect(device)
        }
        const member = book.trusted(pass.device, this.now)
        if (member) this.taskDelivery.advertiseMailbox(pass.device, note.deviceMailbox === 1)
        if (member && note.actionReceiptResume === true) this.receiptResumePeers.add(pass.device)
        else this.receiptResumePeers.delete(pass.device)
        if (member) this.deviceSessions?.observeBook(pass.device, note.noise === 1)
        if (!this.deviceSessions && member && this.online.has(pass.device))
          this.taskDelivery.advertise(pass.device, note.taskDelivery === 2, note.taskReportAck === true)
        if (pass.role !== 'server' && this.options.tasks && member) {
          const peer = this.taskPeer(pass.device)
          peer.changeOptions = taskChangeOptions(note)
          peer.chatFollow = note.chatFollow === true ? true : undefined
        }
        const me = book.trusted(this.identity.device, this.now)
        const incoming = me && book.manages(pass.device) ? acceptRelayPass(note.relayPass, pass, me, this.now) : undefined
        const current = me && acceptRelayPass(this.relayPass, pass, me, this.now)
        if (!changed && (!incoming || incoming.pass === current?.pass)) return
        const onlineAdditions = newlyTrusted.filter(device => device !== this.identity?.device && this.online.has(device))
        const previousRelayPass = this.relayPass
        if (incoming) this.relayPass = incoming
        this.checkRemoteRequests()
        if (this.terminalPeersNow().size !== this.terminalPeers.size || [...this.terminalPeers].some(device => this.book?.wasRemoved(device))) {
          await this.saveSharingSettings({}).catch(() => undefined)
        }
        await this.pruneDeviceAccess()
        try { await this.saveBook() }
        catch (error) {
          if (incoming && this.relayPass === incoming) this.relayPass = previousRelayPass
          throw error
        }
        if (this.book === book && this.link === link && link.state === 'member' && link.welcome === welcome && !this.accountPaused()) {
          for (const device of onlineAdditions) {
            if (!this.online.has(device)) continue
            this.outbox.wake(device)
            void this.greet(device)
          }
        }
        this.emit('changed')
        return
      }
      case 'want': {
        if (pass.role === 'server' || !this.options.tasks) return
        const peer = this.taskPeer(pass.device)
        peer.changeOptions = taskChangeOptions(note)
        peer.chatFollow = note.chatFollow === true ? true : undefined
        peer.canResume = note.taskResume === true ? true : undefined
        clearTimeout(peer.waitingForResume)
        peer.waitingForResume = undefined
        const resume: TaskResumeRequest | undefined = peer.canResume && note.greeting === true && isTaskResume(note.resume)
          ? { base: note.resume.base, nonce: note.resume.nonce, ...(note.resume.changes === true ? { changes: true } : {}),
            ...(isTaskReportToken(note.resume.snapshotToken) ? { snapshotToken: note.resume.snapshotToken } : {}) } : undefined
        const deltaFrom = peer.changeOptions && (peer.greeted && note.greeting === true ? true
          : taskReportTime(note.base) ? note.base : undefined)
        peer.greeted = undefined
        const requests = peer.requests ??= new Set()
        const key = resume ? JSON.stringify([this.sharingRevision, resume.base, resume.nonce])
          : typeof deltaFrom === 'number' ? JSON.stringify([this.sharingRevision, deltaFrom, peer.changeOptions])
          : deltaFrom === undefined ? 'full' : undefined
        // Full recovery can be queued while a greeting or a reply for a known base is in flight.
        if (requests.has('full') || (key && requests.has(key))) return
        if (key) requests.add(key)
        const replyChecks = isReplyReceiptChecks(note.replyChecks) ? note.replyChecks : undefined
        try { await this.sendTasks(pass, { deltaFrom, resume, replyChecks }) } catch { /* The peer can request another full list. */ }
        finally { if (key) requests.delete(key) }
        return
      }
      case 'act':
        await this.actOn(pass, note)
        return
      case 'act-receipt':
        if (!this.legacyBinding && !this.accountPaused() && this.access.mayControl(pass.device) && this.connectedDevice(pass.device, pass.role) &&
            this.actionReceipts.has(pass.device, note.n, this.now)) {
          await this.send(pass.device, { kind: 'acted', n: note.n, ok: true, at: this.now }).catch(() => undefined)
        }
        return
      case 'host-update': {
        if (this.options.kind !== 'computer' || pass.role !== 'server' || !this.connectedDevice(pass.device, 'server') ||
            !Number.isFinite(note.at) || !isHostUpdateStatus(note.status) ||
            (this.hostUpdates.get(pass.device)?.at ?? -Infinity) > note.at) return
        this.hostUpdates.set(pass.device, { at: note.at, status: note.status })
        this.emit('changed')
        return
      }
      case 'geni-watch':
      case 'geni-query':
        if (protectedBySession && this.options.kind === 'computer' && pass.role === 'phone' &&
            this.connectedDevice(pass.device, 'phone') && !this.accountPaused() && !this.legacyBinding) {
          // Leave the receive loop free for pause, cancellation and revocation.
          void this.geni.receive(pass.device, note).catch(() => {})
        }
        return
      case 'phone-read':
        await this.reportTo(pass, note)
        return
      case 'follow-chat':
        this.watchChat(pass, note)
        return
      case 'unfollow-chat':
        if (isChatFollowId(note.id)) this.chatHost.close(pass.device, note.id)
        return
      case 'chat-receipt':
        this.chatHost.receipt(pass.device, note.id, note.sequence)
        return
      case 'chat-update':
      case 'chat-ended':
        this.chatFollower.receive(pass.device, note, receivedAt)
        return
      case 'phone-report': {
        const expired = note.error === 'request-time'
        if (this.sessionReads.get(note.n)?.device === pass.device) this.finishSessionRead(note.n, note.report, receivedAt, expired)
        if (this.usageReads.get(note.n)?.device === pass.device) this.finishUsageRead(note.n, note.report, expired)
        if (this.sessionPageReads.get(note.n)?.device === pass.device) this.finishSessionPage(note.n, note.report)
        return
      }
      case 'terminal-request':
        await this.terminalFrom(pass, note)
        return
      case 'terminal-response':
        if (typeof note.id === 'string' && this.terminalReads.get(note.id)?.device === pass.device)
          this.finishTerminalRead(note.id, note.frame, typeof note.error === 'string' ? note.error.slice(0, 240) : undefined)
        return
      case 'terminal-output': {
        if (this.terminalLink(pass.device) && terminalFrame(note.frame) && this.streaming(pass.device, note.frame.lease)) {
          const output = expandTerminalFrame(note.frame)
          if (output) this.emit('terminalOutput', pass.device, output)
        }
        return
      }
      case 'acted': {
        const waiter = this.asked.get(note.n)
        if (!waiter || waiter.pass.device !== pass.device) return
        this.takeActionReply(note.n)
        if (note.ok) waiter.resolve({ setupRunner: note.setupRunner, claudeAuthUrl: note.claudeAuthUrl, codexCode: note.codexCode, codexAuthUrl: note.codexAuthUrl,
          delivery: note.delivery, startedTask: note.startedTask, folders: note.folders,
          createdFolder: note.createdFolder, picture: note.picture, paths: note.paths, attachmentTransfer: note.attachmentTransfer,
          attachmentBinary: note.attachmentBinary, largeAttachmentChunks: note.largeAttachmentChunks })
        else waiter.reject(new RemoteReplyRefused(note.message ?? 'It wasn’t done.'))
        return
      }
    }
  }

  private watchChat(pass: Pass, { id, at, query }: Extract<ChatFollowNote, { kind: 'follow-chat' }>): void {
    if (pass.role === 'server' || !isChatFollowId(id) || !isPhoneQuery(query) ||
      query.kind !== 'session' || query.view !== 'chat' || query.older || query.since === undefined || query.cursorToken !== true) return
    const revision = this.sharingRevision
    const welcome = this.link?.welcome
    const book = this.book
    const owner = this.managingDesktop()
    const { chat, control } = this.deviceAccess
    const phoneUsage = this.access.phoneSeesUsage(pass)
    const allowed = () => this.book === book && this.link?.welcome === welcome && !this.accountPaused() && !this.legacyBinding &&
      revision === this.sharingRevision && this.deviceAccess.chat === chat && this.deviceAccess.control === control &&
      phoneUsage === this.access.phoneSeesUsage(pass) && this.managingDesktop() === owner &&
      this.access.mayRead(pass)
    const fresh = requestIsFresh(at, this.now, ACT_FRESH_MS)
    if (!fresh || !allowed()) {
      void this.send(pass.device, { kind: 'chat-ended', id, ...(!fresh ? { error: 'request-time' as const } : {}) }).catch(() => undefined)
      return
    }
    this.chatHost.open(pass.device, id, query, allowed, (read, current) => this.readScopedReport(pass, read, revision, current))
  }

  private async reportTo(pass: Pass, { n, at, query }: Extract<Note, { kind: 'phone-read' }>): Promise<void> {
    const now = this.now
    if (!this.access.mayRead(pass) || !isPhoneQuery(query) ||
      typeof n !== 'string' || !n.length || n.length > 40 || !Number.isFinite(at)) return
    if (pass.role === 'computer' && (query.kind === 'usage' && !this.access.managerSeesUsage(pass) ||
        query.kind === 'session' && query.view !== 'chat')) return
    const key = `${pass.device}:${query.kind}`
    const queue: ReportQueue = this.reporting.get(key) ?? { reads: [], active: new Set() }
    if (queue.reads.some(read => read.n === n)) return
    if (!requestIsFresh(at, now, ACT_FRESH_MS)) return this.send(pass.device, { kind: 'phone-report', n, error: 'request-time' })
    if (queue.reads.length >= REPORT_QUEUE_LIMIT) return this.send(pass.device, { kind: 'phone-report', n })
    queue.reads.push({ pass, n, query, revision: this.sharingRevision, expires: now + ACT_FRESH_MS })
    this.reporting.set(key, queue)
    this.replyToQueuedReports(key, queue)
  }

  private replyToQueuedReports(key: string, queue: ReportQueue): void {
    // Another conversation can load while a read for this one is still in flight.
    for (const read of queue.reads) {
      if (queue.active.size >= REPORTS_AT_ONCE) break
      const task = read.query.kind === 'session' ? read.query.task : undefined
      if (queue.active.has(task)) continue
      queue.active.add(task)
      void this.replyToReport(read).finally(() => {
        queue.active.delete(task)
        queue.reads.splice(queue.reads.indexOf(read), 1)
        if (queue.reads.length) this.replyToQueuedReports(key, queue)
        else this.reporting.delete(key)
      }).catch(() => undefined)
    }
  }

  private async replyToReport(request: QueuedReport): Promise<void> {
    const { pass, n, query, revision, expires } = request
    const desktopUsage = this.access.managerSeesUsage(pass)
    const phoneUsage = this.access.phoneSeesUsage(pass)
    const connected = () => !this.legacyBinding && !this.accountPaused() && this.connectedDevice(pass.device, pass.role)
    const allowed = () => connected() && revision === this.sharingRevision && this.access.mayRead(pass) &&
      (!desktopUsage || this.access.managerSeesUsage(pass)) && phoneUsage === this.access.phoneSeesUsage(pass) && this.now < expires
    const result = await this.readScopedReport(pass, query, revision, allowed)
    if (connected()) await this.send(pass.device, { kind: 'phone-report', n, report: allowed() ? result?.report : undefined })
  }

  private async readScopedReport(pass: Pass, query: PhoneQuery, revision: number, allowed: () => boolean,
    retry = true): ReturnType<typeof phoneReport> {
    const desktopUsage = this.access.managerSeesUsage(pass)
    if (!allowed()) return
    if (query.kind === 'session-page') {
      if (!this.sharesAllSessions() || query.catalog !== this.sessionCatalogId()) return
      const list = await this.viewableTasks().catch(() => undefined)
      if (!list || !allowed() || query.catalog !== this.sessionCatalogId()) return
      const live = new Set(recentTasks(list, this.now).map(task => task.key))
      const after = query.after
      // Older viewers require integer file times. Use that same precision for sorting and paging so ties use the key.
      const remaining = list.filter(task => !live.has(task.key))
        .map(task => ({ ...task, updatedAt: Math.trunc(task.updatedAt) }))
        .filter(task => !after || sessionOrder(after, task) < 0).sort(sessionOrder)
      const page = remaining.slice(0, SESSION_PAGE_SIZE)
      const last = page.at(-1)
      return { report: { kind: 'session-page', catalog: query.catalog,
        tasks: sharePhoneSummaries(page, false).map(task => ({ ...task, canRead: true })),
        ...(last && remaining.length > page.length ? { next: { key: last.key, updatedAt: last.updatedAt } } : {}) } }
    }
    const accountUsage = desktopUsage || this.access.phoneSeesUsage(pass)
    if (query.kind === 'usage' && !accountUsage) {
      if (pass.role === 'phone') return { report: { kind: 'usage', agents: [] } }
      return
    }
    const includeTerminalHistory = this.access.shareTerminalHistory && query.kind === 'session'
    const local = await this.viewableTasks(query.kind === 'session' && !includeTerminalHistory ? 'managed' : undefined).catch((): TaskView[] => [])
    if (!allowed()) return
    const tasks = this.sharesAllSessions() ? local : includeTerminalHistory ? recentTasks(local, this.now) : this.reportTasks(local)
    const shareQueue = () => pass.role === 'phone' &&
      this.access.holds('control', pass.device) && this.access.holds('chat', pass.device)
    const includeQueue = shareQueue()
    const installed = accountUsage && query.kind === 'usage' && this.options.tasks?.status
      ? (await this.options.tasks.status().catch(() => [])).filter(agent => agent.installed) : []
    const picture = query.kind === 'session' && query.view === 'chat' &&
      (pass.role === 'computer' || (pass.role === 'phone' && query.pictures === true)) && this.options.attachmentFolder
      ? (source: PictureSource) => this.offerPicture(pass.device, query.task, revision, source) : undefined
    const cacheKey = (task: string, token: string) => JSON.stringify([pass.device, task, revision, token])
    const read = query.kind === 'session' && typeof query.cursorToken === 'string'
      ? { ...query, since: this.chatCursors.get(cacheKey(query.task, query.cursorToken)) ?? null } : query
    let result: Awaited<ReturnType<typeof phoneReport>>
    try {
      result = await phoneReport(this.options.tasks!.phone!, tasks, read, includeQueue, accountUsage,
        includeTerminalHistory, pass.role === 'computer', installed, picture)
    } catch (error) {
      if (retry && error instanceof ReportSessionChanged && query.kind === 'session' && !query.older && allowed())
        return this.readScopedReport(pass, query, revision, allowed, false)
      return
    }
    const report = result?.report
    if (query.kind === 'session' && result?.cursor && allowed()) {
      const key = cacheKey(query.task, result.cursor.token)
      this.chatCursors.delete(key)
      this.chatCursors.set(key, result.cursor)
      while (this.chatCursors.size > CHAT_CURSOR_LIMIT) this.chatCursors.delete(this.chatCursors.keys().next().value!)
    }
    if (includeQueue && report?.kind === 'session' && !shareQueue()) return { ...result, report: { ...report, queue: undefined } }
    return result
  }

  private offerPicture(device: string, task: string, revision: number, source: PictureSource): string {
    const id = createHash('sha256').update(JSON.stringify([this.startEpoch, device, task, revision, source])).digest('base64url')
    this.sharedPictures.delete(id)
    this.sharedPictures.set(id, { device, task, revision, source, expires: this.now + 10 * 60_000 })
    while (this.sharedPictures.size > 1024) this.sharedPictures.delete(this.sharedPictures.keys().next().value!)
    return id
  }

  private async pictureChunk(pass: Pass, act: Extract<AttachmentAction, { what: 'attachment-picture' }>): Promise<PictureChunk<AttachmentData> | null> {
    const profile = this.options.attachmentFolder
    if (!profile || pass.role === 'server' || !pictureId(act.picture) ||
        !Number.isSafeInteger(act.offset) || act.offset < 0 || act.offset >= ATTACHMENT_BYTES) return null
    const offered = this.sharedPictures.get(act.picture)
    if (!offered || offered.device !== pass.device || offered.task !== act.task) return null
    const allowed = () => offered.revision === this.sharingRevision && offered.expires > this.now &&
      this.access.mayRead(pass)
    if (!allowed()) return null
    let reading = this.pictureBytes.get(act.picture)
    if (!reading) {
      // This grant represents a message in a recently reported, scoped conversation. Check its task again before reading the file.
      const task = (await this.viewableTasks()).find(item => item.key === act.task && (item.mine || this.access.shareTerminalHistory))
      if (!task || !allowed()) return null
      const source = offered.source
      reading = source.kind === 'file' ? readAttachmentPicture(source.value, profile, { conversationFolder: task.folder }) :
        (this.options.tasks?.phone?.picture?.(task.key, source.value) ?? Promise.resolve(null)).then(found => {
          if (!found || !previewType(found.type) || found.data.length > Math.ceil(ATTACHMENT_BYTES / 3) * 4) return null
          const bytes = Buffer.from(found.data, 'base64')
          return bytes.length && bytes.length <= ATTACHMENT_BYTES ? { type: found.type, bytes } : null
        })
      this.pictureBytes.set(act.picture, reading)
      while (this.pictureBytes.size > 3) this.pictureBytes.delete(this.pictureBytes.keys().next().value!)
    }
    const found = await reading.catch(() => null)
    if (!found || act.offset >= found.bytes.length || !allowed()) return null
    const largeChunks = act.binary === true && act.largeChunks === true
    const chunkSize = largeChunks ? LARGE_ATTACHMENT_CHUNK : ATTACHMENT_CHUNK
    const bytes = found.bytes.subarray(act.offset, act.offset + chunkSize)
    if (act.offset + chunkSize >= found.bytes.length) this.pictureBytes.delete(act.picture)
    return { type: found.type, size: found.bytes.length, data: act.binary === true ? bytes : bytes.toString('base64url'),
      ...(largeChunks ? { largeChunks: true } : {}) }
  }

  private async publishAttachments(batch: StagedAttachments, pass: Pass, purpose: 'Chat' | 'Terminal' | 'a new task'): Promise<string[]> {
    const { paths, firstSave } = await batch.publish()
    if (firstSave) {
      const files = paths.length === 1 ? 'file' : 'files'
      this.recordActivity(pass, `Uploaded ${paths.length} ${files} for ${purpose}`)
      this.emit('changed')
    }
    return paths
  }

  private async sendPhoneMessage(pass: Pass, act: Extract<RemoteAct, { what: 'send-message' }>): Promise<{ delivery: PhoneDelivery; repeated: boolean }> {
    const profile = this.options.attachmentFolder
    if (act.attachments !== undefined && (!profile || pass.role !== 'computer' || this.access.holdsAs('chat', pass.device) === 'phone' ||
        !fileOffers(act.attachments)))
      throw new Error('This device is not accepting these attachments.')
    if (typeof act.id !== 'string' || !/^[a-f0-9]{24}$/.test(act.id) || typeof act.text !== 'string' ||
      (!act.text.trim() && !act.attachments) || act.text.length > 4_000 || /[\x00-\x08\x0b\x0c\x0e-\x1f\x7f-\x9f]/.test(act.text) ||
      (act.quote !== undefined && (typeof act.quote !== 'string' || act.quote.length > 500))) throw new Error('Enter a message of up to 4,000 characters.')
    const key = `${pass.device}:${act.id}`
    const created = act.createdAt ?? this.now
    const now = this.now
    if (!Number.isSafeInteger(created) || created + PHONE_RETRY_MS <= now)
      throw new Error('This message is too old to retry. Check the conversation on your computer.')
    if (created > now + ACT_FRESH_MS) throw new Error(REQUEST_TIME_ERROR)
    const request = replyReceiptDigest(act)
    const previous = this.phoneSends.get(key)
    if (previous) {
      if (previous.request !== request) throw new Error('That message was already sent.')
      return { delivery: await previous.delivery, repeated: true }
    }
    if (this.sendingToTasks.has(act.task)) throw new Error('This session is receiving a message. Try again in a moment.')
    this.sendingToTasks.add(act.task)
    const revision = this.sharingRevision
    let repeated = false
    const dispatch = async (): Promise<PhoneDelivery> => {
      const until = created + PHONE_RETRY_MS
      const batch = profile && act.attachments
        ? await this.attachmentInbox.stage(profile, pass.device, act.id, act.task, revision, act.attachments, this.now) : undefined
      const checkAccess = () => {
        if (!this.access.holds('control', pass.device)) throw new Error(VIEW_ONLY)
        if (!this.access.holds('chat', pass.device)) throw new Error(CHAT_REPLIES_OFF)
        if (revision !== this.sharingRevision || this.legacyBinding || this.accountPaused() || !this.actOnThis ||
            !this.access.takesReplies() || !this.connectedDevice(pass.device, pass.role)) throw new Error('Remote access to this task is unavailable.')
      }
      try {
        const prior = await this.phoneReceipt(key, request, until)
        if (prior) {
          repeated = true
          return prior
        }
        let paths: string[] = []
        try {
          checkAccess()
          if (batch) {
            paths = await this.publishAttachments(batch, pass, 'Chat')
            checkAccess()
          }
        } catch (error) {
          await this.phoneReceipt(key, request, until, 'rejected')
          throw error
        }
        const words = withFilePaths(act.text.replace(/\r\n?/g, '\n'), paths)
        const delivery = await this.options.tasks!.phoneMessage!(act.task, words, act.quote, ...(act.ifLogin ? [act.ifLogin] : [])).catch(async error => {
          if (error instanceof PhoneMessageNotDispatched) await this.phoneReceipt(key, request, until, 'rejected')
          throw error
        })
        await this.phoneReceipt(key, request, until, delivery)
        return delivery
      } finally { await batch?.discard() }
    }
    const delivery = dispatch()
    this.phoneSends.set(key, { request, delivery })
    try {
      return { delivery: await delivery, repeated }
    } finally {
      this.phoneSends.delete(key)
      this.sendingToTasks.delete(act.task)
    }
  }

  private async matchReplyReceipts(pass: Pass, checks: ReplyReceiptCheck[]): Promise<ReplyReceiptMatch[]> {
    const allowed = () => !this.accountPaused() && !this.legacyBinding && this.access.mayReply(pass) &&
      this.connectedDevice(pass.device, pass.role)
    if (!allowed()) return []
    const saved = await this.readPhoneReceipts()
    if (!allowed()) return []
    return checks.flatMap(({ id, digest }) => {
      const receipt = saved.get(`${pass.device}:${id}`)
      return receipt?.delivery && receipt.request === digest ? [{ id, digest, delivery: receipt.delivery }] : []
    })
  }

  private async readPhoneReceipts(): Promise<Map<string, PhoneReceipt>> {
    const saved = await this.options.store.read<[string, PhoneReceipt][]>('reach-phone-receipts').catch(unavailablePhoneReceipt)
    if (saved !== null && (!Array.isArray(saved) || !saved.every(row => Array.isArray(row) && row.length === 2 &&
      typeof row[0] === 'string' && typeof row[1]?.request === 'string' && Number.isSafeInteger(row[1].until) &&
      (row[1].delivery === undefined || row[1].delivery === 'sent' || row[1].delivery === 'queued')))) unavailablePhoneReceipt()
    const now = this.now
    return new Map((saved ?? []).filter(([, receipt]) => receipt.until > now))
  }

  /** Reserve before dispatch and persist the acknowledgment after it. If the host stopped between them,
   * a retry reports uncertainty. Only request digests and delivery states go to the encrypted store. */
  private phoneReceipt(key: string, request: string, until: number, outcome?: PhoneDelivery | 'rejected'): Promise<PhoneDelivery | undefined> {
    const update = this.savingReceipts.then(async () => {
      const receipts = await this.readPhoneReceipts()
      const previous = receipts.get(key)
      if (previous) {
        if (previous.request !== request) throw new Error('That message was already sent.')
        if (previous.delivery) return previous.delivery
        if (!outcome) throw new Error('Delivery could not be confirmed. Check the conversation on your computer.')
      } else if (outcome || until <= this.now || receipts.size >= 4096) {
        throw new Error('This computer cannot record another message receipt right now.')
      }
      if (outcome === 'rejected') receipts.delete(key)
      else receipts.set(key, { request, until, delivery: outcome })
      await this.options.store.write('reach-phone-receipts', [...receipts]).catch(unavailablePhoneReceipt)
      return outcome === 'rejected' ? undefined : outcome
    })
    this.savingReceipts = update.then(() => undefined, () => undefined)
    return update
  }

  /** Persist the receipt before dispatch so a reconnect or crash cannot execute the same action twice. */
  private rememberAction(key: string, expires: number): Promise<boolean> {
    const save = this.savingReceipts.then(async () => {
      for (const [id, end] of this.seen) if (end < this.now) this.seen.delete(id)
      if (this.seen.has(key) || this.seen.size >= 2048 || expires < this.now) return false
      this.seen.set(key, expires)
      await this.options.store.write('reach-action-receipts', [...this.seen])
      return true
    })
    this.savingReceipts = save.then(() => undefined, () => undefined)
    return save.catch(() => false)
  }

  /** This host checks the sending device's role and the current request before acting. */
  private async canDispatch(pass: Pass, note: Extract<Note, { kind: 'act' }>): Promise<boolean> {
    const at = note.at
    const link = this.link
    if (!this.access.mayControl(pass.device) || link?.state !== 'member') return false
    const key = `${pass.device}:${note.n}`
    const previous = this.seen.get(key)
    if (previous !== undefined && previous >= this.now) return false
    const receipt = this.rememberAction(key, at + ACT_FRESH_MS)
    const online = link.confirmPeerOnline(pass.device, pass.role)
    const confirmed = await receipt && await online
    if (!requestIsFresh(at, this.now, ACT_FRESH_MS)) throw new Error(REQUEST_TIME_ERROR)
    return confirmed && this.link === link && !this.legacyBinding && !this.accountPaused() && this.access.mayControl(pass.device) && this.connectedDevice(pass.device, pass.role)
  }

  private saveActivity(entries: ActedHere[]): Promise<void> {
    const saved = this.savingActivity.then(() => this.options.store.write(FILES.acted, entries)).catch(() => undefined)
    this.savingActivity = saved
    return saved
  }

  private recordActivity(pass: Pass, what: string): { record: ActedHere; saved: Promise<void> } {
    const record = safeActivity({ at: this.now, device: pass.device, name: pass.name, what })
    const entries = [record, ...this.acted].slice(0, ACTIVITY_LIMIT)
    this.acted = entries
    return { record, saved: this.saveActivity(entries) }
  }

  private async actOn(pass: Pass, note: Extract<Note, { kind: 'act' }>): Promise<void> {
    const act = note.act
    const answer = (ok: boolean, message?: string, result?: ActResult): Promise<void> => {
      if (ok && !result && canRecoverActionReceipt(act.what)) this.actionReceipts.remember(pass.device, note.n, note.at + ACT_FRESH_MS)
      if (!ok && !result && act && canRecoverActionReceipt(act.what)) {
        return this.sendMail(pass.device, { kind: 'acted', n: note.n, ok: false, message, at: this.now },
          () => this.access.mayControl(pass.device) && requestIsFresh(note.at, this.now, ACT_FRESH_MS)).catch(() => undefined)
      }
      return this.send(pass.device, { kind: 'acted', n: note.n, ok, ...(message ? { message } : {}), ...result, at: this.now }).catch(() => undefined)
    }
    if (typeof note.n !== 'string' || !note.n.length || note.n.length > 40 || !Number.isFinite(note.at)) return
    if (pass.role === 'server') return answer(false, 'A server only runs agents. It can’t act on your other devices.')
    if (!requestIsFresh(note.at, this.now, ACT_FRESH_MS)) {
      if (this.seen.has(`${pass.device}:${note.n}`)) return
      return answer(false, REQUEST_TIME_ERROR)
    }
    if (act?.what === 'agent-setup') {
      const actions = this.options.tasks?.agentSetup
      const root = this.access.sharingFolder()
      const unavailable = 'Agent setup is unavailable on this device.'
      if (!root || !actions || !setupRequest(act) || pass.role !== 'computer')
        return answer(false, unavailable)
      const allowed = () => this.access.mayManageHost(pass.device) && this.access.mayUseTerminal(pass.device) &&
        this.access.mayControl(pass.device) && this.access.sharingFolder() === root && this.startToken(pass.device, root) === act.token
      try {
        if (!allowed() || !await this.canDispatch(pass, note) || !allowed()) return answer(false, unavailable)
        if (act.action !== 'submit' && act.action !== 'cancel') {
          const offer = await this.startOffer(pass.device)
          if (!offer?.setup || offer.token !== act.token || !allowed()) return answer(false, unavailable)
          if (act.action === 'install' || act.action === 'add') {
            const supported = act.action === 'install' ? offer.setup.install : offer.setup.profiles
            if (!setupAgent(act.runner) || !supported.includes(act.runner)) return answer(false, unavailable)
          } else if (act.action === 'upgrade') {
            const plan = act.plan
            if (!offer.setup.upgrades?.some(item => sameUpgrade(item,plan))) return answer(false, upgradeChanged)
          } else if (act.action === 'rename') {
            if (!offer.setup.rename || !offer.agents.some(a => a.runner === act.runner && a.profile)) return answer(false, unavailable)
          } else if (!offer.setup.claude || !offer.agents.some(a => a.runner === act.runner && a.login?.state === 'signed-out')) {
            return answer(false, unavailable)
          }
        }
        const result = await this.agentSetup.request(pass.device, act, actions, allowed)
        if (!allowed()) return answer(false, unavailable)
        if (act.action === 'install' || act.action === 'add') this.recordActivity(pass,
          (act.action === 'install' ? 'Installed ' : 'Added a profile for ') + (act.runner === 'codex' ? 'Codex' : 'Claude Code'))
        if (act.action === 'upgrade') this.recordActivity(pass,
          (act.plan.kind === 'restart' && !act.plan.pin ? 'Restarted ' : 'Updated ') + agentTitle(act.plan.agent) + ' to ' + act.plan.to)
        if (act.action === 'rename') this.recordActivity(pass, 'Renamed an agent profile')
        if (act.action === 'sign-in') this.recordActivity(pass, 'Requested Claude Code sign-in')
        return answer(true, undefined, result)
      } catch (error) {
        if (act.action === 'upgrade') return answer(false, upgradeMessage(error))
        return answer(false, act.action === 'install' ? 'The agent could not be installed. Check network access and disk space on that device.'
          : act.action === 'rename' ? 'Choose a different name for this account.'
          : act.action === 'add' ? 'The device could not add an account. Check the profile list.' : unavailable)
      }
    }
    if (act?.what === 'codex-login' || act?.what === 'codex-login-callback') {
      const launch = this.options.tasks?.codexLogin
      const root = this.access.sharingFolder()
      const unavailable = 'Codex sign-in is unavailable on this host.'
      const identity = act.what === 'codex-login' ? act : { id: act.id, token: act.token, runner: act.runner, action: 'browser' }
      if (!root || !launch || !codexLoginRequest(identity) || pass.role !== 'computer')
        return answer(false, unavailable)
      const allowed = () => this.access.mayManageHost(pass.device) && this.access.mayUseTerminal(pass.device) &&
        this.access.sharingFolder() === root && this.startToken(pass.device, root) === act.token
      try {
        if (!allowed() || !await this.canDispatch(pass, note) || !allowed()) return answer(false, unavailable)
        if (act.what === 'codex-login-callback') {
          const ok = await this.codexLogin.callback(pass.device, act)
          return ok ? answer(true) : answer(false, unavailable)
        }
        if (act.action !== 'cancel') {
          const offer = await this.startOffer(pass.device)
          if (!offer?.codexDeviceLogin || (act.action === 'browser' && !offer.codexBrowserLogin) || offer.token !== act.token ||
              !offer.agents.some(a => a.runner === act.runner && a.login?.state === 'signed-out')) return answer(false, unavailable)
          this.groupAccess(pass, root, act.token)
        }
        const challenge = await this.codexLogin.request(pass.device, act, launch, allowed)
        if (!challenge) return answer(true)
        this.recordActivity(pass, 'Requested Codex sign-in')
        return answer(true, undefined, act.action === 'browser' ? { codexAuthUrl: challenge } : { codexCode: challenge })
      } catch { return answer(false, unavailable) }
    }
    if (act?.what === 'update-host') {
      const updates = this.options.hostUpdates
      const allowed = () => this.options.kind === 'server' && this.access.mayManageHost(pass.device)
      if (!updates || !allowed() || typeof act.version !== 'string' || !versionOf(act.version) ||
          (act.mode !== 'now' && act.mode !== 'when-idle')) return answer(false, 'That host update is unavailable.')
      try {
        if (!await this.canDispatch(pass, note) || !allowed()) return answer(false, 'That host update is unavailable.')
        updates.request(act.version, act.mode, allowed)
        return answer(true)
      } catch (error) { return answer(false, (error as Error).message) }
    }
    if (act?.what === 'host-phone-access' || act?.what === 'host-phone-terminal') {
      const terminal = act.what === 'host-phone-terminal'
      if (!isDeviceId(act.phone) || typeof act.allow !== 'boolean') return answer(false, HOST_PHONE_ACCESS_UNAVAILABLE)
      const allowed = () => this.access.maySetPhoneAccess(pass.device) && this.connectedDevice(pass.device, 'computer') &&
        (!terminal || this.access.mayUseTerminal(pass.device)) &&
        this.book?.trusted(act.phone, this.now)?.role === 'phone'
      if (!allowed()) return answer(false, HOST_PHONE_ACCESS_UNAVAILABLE)
      try {
        if (!await this.canDispatch(pass, note) || !allowed()) return answer(false, HOST_PHONE_ACCESS_UNAVAILABLE)
        if (terminal) await this.changePhoneTerminal(act.phone, act.allow, allowed)
        else await this.changePhoneAccess(act.phone, act.allow, allowed)
        const name = this.book?.get(act.phone)?.name ?? 'the phone'
        const { record, saved } = this.recordActivity(pass,
          terminal ? `${act.allow ? 'Allowed' : 'Revoked'} Terminal and YOLO for ${name}` :
          act.allow ? `Allowed replies and task controls for ${name}` : `Made ${name} view only`)
        await saved
        this.emit('acted', record)
        this.emit('changed')
        return answer(true)
      } catch (error) { return answer(false, (error as Error).message) }
    }
    if (act?.what === 'attachment-picture') {
      const picture = await this.pictureChunk(pass, act).catch(() => null)
      return answer(true, undefined, { picture })
    }
    if (!this.access.holds('control', pass.device)) return answer(false, VIEW_ONLY)
    if (act?.what === 'attachment-begin' || act?.what === 'attachment-chunk' || act?.what === 'attachment-terminal') {
      const revision = this.sharingRevision
      const scope = act.what === 'attachment-terminal' ? 'terminal' : act.scope
      const profile = this.options.attachmentFolder
      const fail = () => answer(false, 'This device is not accepting files for this session.')
      if (!profile || pass.role !== 'computer' || !this.connectedDevice(pass.device, pass.role) ||
          !attachmentId(act.id) || typeof act.task !== 'string' || !act.task.length || act.task.length > 200)
        return answer(false, 'This device is not accepting files for this session.')
      try {
        if (scope === undefined ? !this.access.takesChatFrom(pass.role, 'send-message') || !this.access.takesReplies() ||
            this.access.holdsAs('chat', pass.device) !== 'computer' :
          (scope !== 'start' && scope !== 'terminal') || !this.access.mayUseTerminal(pass.device)) return fail()
        const slot = scope ? `${scope}:${act.task}` : act.task
        if (act.what === 'attachment-chunk') {
          if (!Number.isSafeInteger(act.file) || !Number.isSafeInteger(act.offset)) return answer(false, 'The attachment transfer is invalid.')
          this.attachmentInbox.chunk(pass.device, act.id, slot, revision, act.file, act.offset, act.data, this.now, act.transfer)
          return answer(true)
        }
        if (!fileOffers(act.files) || (act.what === 'attachment-begin' && act.transfer !== undefined && !attachmentId(act.transfer))) return fail()
        if (scope === 'start') {
          const root = this.access.sharingFolder()
          if (!root || !this.options.tasks?.start) return fail()
          this.groupAccess(pass, root, act.task)
        } else {
          const task = (await (scope === 'terminal' ? this.localTasks() : this.viewableTasks())).find(item => item.key === act.task)
          if (!task || (scope === 'terminal' ? !task.mine || (!task.screen && !task.terminal && !task.folderTerminal) : !canMessageFromPhone(task))) return fail()
        }
        if (!await this.canDispatch(pass, note) || revision !== this.sharingRevision ||
            (scope === undefined && this.access.holdsAs('chat', pass.device) !== 'computer')) return fail()
        if (act.what === 'attachment-terminal') {
          const batch = await this.attachmentInbox.stage(profile, pass.device, act.id, slot, revision, act.files, this.now)
          try {
            if (revision !== this.sharingRevision || !this.access.mayUseTerminal(pass.device)) return fail()
            const paths = await this.publishAttachments(batch, pass, 'Terminal')
            return revision === this.sharingRevision && this.access.mayUseTerminal(pass.device) ? answer(true, undefined, { paths }) : fail()
          } finally { await batch.discard() }
        }
        const largeChunks = act.transfer !== undefined && act.binary === true && act.largeChunks === true
        this.attachmentInbox.begin(pass.device, act.id, slot, revision, act.files, this.now, act.transfer, largeChunks)
        return answer(true, undefined, { attachmentTransfer: act.transfer, ...(act.binary === true ? { attachmentBinary: true } : {}),
          ...(largeChunks ? { largeAttachmentChunks: true } : {}) })
      } catch (error) {
        return answer(false, error instanceof Error ? error.message : 'The attachments could not be received.')
      }
    }
    const phoneControls = this.access.hasPhoneControls(pass)
    const chatAct = act?.what === 'send-message' || act?.what === 'manage-queue' || (phoneControls && act?.what === 'stop')
    if (chatAct && (!this.access.takesChatFrom(pass.role, act.what === 'stop' ? 'send-message' : act.what)))
      return answer(false, 'This device can only select an answer to a Codex question.')
    const chatContinuation = act?.what === 'take-over' && (pass.role === 'phone' || this.options.kind === 'computer')
    const approval = act?.what === 'allow-once' || act?.what === 'refuse-approval'
    const phoneApproval = pass.role === 'phone' && approval
    const phoneTerminal = pass.role === 'phone' && (act?.what === 'change-pane' || act?.what === 'set-yolo') &&
      this.access.mayDrivePhoneTerminal(pass)
    if (phoneControls && act?.what !== 'reply-choice' && !chatAct && !chatContinuation && !phoneApproval && !phoneTerminal) {
      return answer(false, pass.role === 'phone' ? 'A phone can only select an answer to a Codex question.' :
        'Ask the host to give this desktop permission to use this control.')
    }
    if (!this.actOnThis) return answer(false, `${this.book?.get(this.identity!.device)?.name ?? 'That computer'} doesn’t take answers from other devices right now.`)
    if (act?.what === 'reply-choice' && !this.access.takesAnswers()) return answer(false, 'This computer is not accepting remote answers to Codex questions.')
    if (chatAct && !this.access.holds('chat', pass.device)) return answer(false, CHAT_REPLIES_OFF)
    if (chatAct && !this.access.takesReplies()) return answer(false, 'Continue this conversation on its computer.')
    const tasks = this.options.tasks
    if (!tasks || !act || typeof act !== 'object' || ('task' in act && typeof act.task !== 'string')) return answer(false, 'That task is not here.')
    try {
      const revision = this.sharingRevision
      const needsWorkFolder = (approval && !phoneApproval) || act.what === 'set-yolo' || act.what === 'change-pane'
      const task = 'task' in act ? (await (needsWorkFolder ? this.localTasks() : this.viewableTasks())).find(item => item.key === act.task) : undefined
      const expected = 'ifLogin' in act ? act.ifLogin : undefined
      if (expected !== undefined && (typeof expected !== 'string' || !/^[a-f0-9]{32}$/.test(expected) ||
          !task || !tasks.checkSessionAccount || task.origin && expected !== task.origin))
        return answer(false, 'The agent sign-in changed. Review this session again.')
      if (task && (expected || task.origin) && act.what !== 'stop' && act.what !== 'refuse' && !(act.what === 'set-yolo' && !act.enabled))
        await tasks.checkSessionAccount?.(task.key, expected ?? task.origin)
      if (!await this.canDispatch(pass, note) || revision !== this.sharingRevision || phoneControls !== this.access.hasPhoneControls(pass))
        return answer(false, 'Remote access to this task is unavailable.')
      if ('ifUpdatedAt' in act && act.ifUpdatedAt !== undefined && task?.updatedAt !== act.ifUpdatedAt)
        return answer(false, 'This turn changed. Review the session again.')
      let what: string
      let result: ActResult | undefined
      if (act.what === 'list-folders') {
        return answer(true, undefined, { folders: await this.foldersFrom(pass, act) })
      } else if (act.what === 'create-folder') {
        const root = this.access.sharingFolder()
        if (!root || !this.shareSubfolders) throw new Error('The host isn’t sharing subfolders.')
        this.groupAccess(pass, root, act.token)
        const { folder, created } = createSharedFolder(root, act.parent, act.name)
        result = { createdFolder: folder }
        if (!created) return answer(true, undefined, result)
        what = `Created folder ${hideSecrets(act.name)}`
      } else if (act.what === 'start-task') {
        const started = await this.startFrom(pass, act)
        result = { startedTask: started.key }
        if (started.title === undefined) return answer(true, undefined, result)
        what = `Started ${started.title}`
      } else if (act.what === 'check-start') {
        return answer(true, undefined, { startedTask: await this.checkStartFrom(pass, act) })
      } else if (act.what === 'task-group') {
        await this.changeGroupsFrom(pass, act)
        what = 'Updated an agent group'
      } else if (chatAct) {
        if (!this.access.holds('chat', pass.device)) return answer(false, CHAT_REPLIES_OFF)
        if (!this.access.takesReplies() || !this.connectedDevice(pass.device, pass.role) || !task || !canMessageFromPhone(task))
          return answer(false, 'Continue this conversation on its computer.')
        if (act.what === 'send-message') {
          const { delivery, repeated } = await this.sendPhoneMessage(pass, act)
          result = { delivery }
          if (repeated) return answer(true, undefined, result)
          what = `${delivery === 'queued' ? 'Queued' : 'Sent'} a message in ${task.title}`
        } else if (act.what === 'manage-queue') {
          if (!tasks.phoneQueue || typeof act.revision !== 'string' || !/^[A-Za-z0-9_-]{43}$/.test(act.revision) ||
            (act.action !== 'send' && act.action !== 'remove')) return answer(false, 'The queue has changed. Open it again.')
          await tasks.phoneQueue(task.key, act.revision, act.action, act.index)
          what = `${act.action === 'send' ? 'Sent queued messages' : 'Removed a queued message'} in ${task.title}`
        } else {
          if (task.state !== 'working' && task.state !== 'waiting') return answer(false, 'Nothing is running in this session.')
          await tasks.stop(task.key)
          what = `Stopped ${task.title}`
        }
      } else if (act.what === 'take-over') {
        const handoff = tasks.terminalHandoff
        const allowed = () => revision === this.sharingRevision && (chatContinuation ? this.access.mayContinueFromChat(pass) :
          pass.role === 'computer' && this.options.kind === 'server' && this.shareTerminalSessions &&
          this.access.takesReplies() && this.access.sharesConversationsWith('computer') && this.access.mayControl(pass.device) &&
          this.connectedDevice(pass.device, 'computer') && (this.access.mayUseTerminal(pass.device) || this.book?.manages(pass.device) === true))
        if (!allowed() || !task || task.mine || !handoff || typeof act.token !== 'string' || !/^[A-Za-z0-9_-]{43}$/.test(act.token))
          return answer(false, 'This terminal session is no longer available for handoff.')
        if (chatContinuation && !canReopenChat(task)) return answer(false, 'Continue this session on its host.')
        const offer = await handoff.offer(task, chatContinuation)
        if (!offer || offer.token !== act.token) return answer(false, 'This terminal session changed. Check it and try again.')
        const codex = offer.kind === 'saved' && profileAgent(task.runner) === 'codex'
        if (codex && (!this.mayContinueCodex(pass, task) || act.interrupt !== undefined))
          return answer(false, 'Continuing this Codex session requires Chat and Terminal access on this device.')
        if (chatContinuation && (act.interrupt !== undefined || chatContinueToken(offer) !== act.token))
          return answer(false, 'Continue this session on its host.')
        const root = codex && this.access.sharingFolder()
        const folder = root && await realpath(task.folder).catch(() => null)
        const canOpen = () => {
          if (!allowed() || (offer.needsTerminal && !this.access.mayUseTerminal(pass.device))) return false
          if (!codex) return true
          if (!root || !folder || !this.mayContinueCodex(pass, task) || !withinFolder(root, folder) ||
              (!this.shareSubfolders && folder !== root)) return false
          try { return realpathSync(root) === root && realpathSync(task.folder) === folder } catch { return false }
        }
        if (!canOpen()) return answer(false, 'This session needs Terminal access on the host.')
        if (offer.interrupts && act.interrupt !== true)
          return answer(false, 'Confirm that you want to stop the current turn and take control.')
        const reviewKey = `${pass.device}:${act.token}`
        try {
          await handoff.takeOver(task, act.token, canOpen, chatContinuation)
        } catch (error) {
          if (chatContinuation && error instanceof Error && error.message === CLAUDE_FOLDER_TRUST_REQUIRED) {
            const where = this.options.kind === 'computer' ? 'on its computer' : 'from your managing computer'
            throw new Error(`Continue this session ${where} to review the folder, then reply here.`)
          }
          if (error instanceof Error && error.message === CLAUDE_FOLDER_TRUST_REQUIRED && offer.kind === 'saved' &&
              profileAgent(task.runner) === 'claude' && tasks.reviewFolder && this.access.mayUseTerminal(pass.device) && canOpen()) {
            const root = this.access.sharingFolder()!
            const workspace = path.resolve(root)
            const folder = realpathSync(task.folder)
            const checkAccess = (): void => {
              if (!canOpen() || !this.access.mayUseTerminal(pass.device) ||
                  realpathSync(root) !== workspace || realpathSync(task.folder) !== folder || !withinFolder(workspace, folder) ||
                  (!this.shareSubfolders && folder !== workspace)) throw new Error('Terminal access changed on the host.')
            }
            checkAccess()
            this.rememberFolderReview(reviewKey, folder, checkAccess, task.runner)
          }
          throw error
        }
        this.folderReviews.delete(reviewKey)
        what = `${chatContinuation || codex ? 'Continued' : 'Took control of'} ${task.title}`
      } else if (act.what === 'reply-choice') {
        if (!this.access.takesAnswers() || this.book?.trusted(pass.device, this.now)?.role !== pass.role)
          return answer(false, 'This computer is not accepting remote answers to Codex questions.')
        const question = task && answerableQuestion(task)
        if (!task || !question || question.id !== act.request) return answer(false, 'That Codex question is no longer available.')
        if (!Number.isSafeInteger(act.choice) || act.choice < 0 || act.choice >= question.choices.length) return answer(false, 'Select one of the answers shown.')
        await tasks.replyChoice(task.key, question.id, act.choice)
        what = `Answered a Codex question in ${task.title}`
      } else if (!task) return answer(false, 'That task is gone.')
      else if (!task.mine) return answer(false, 'Togle doesn’t run that task, so it is answered where it runs.')
      else if (act.what === 'change-pane') {
        const allowed = () => revision === this.sharingRevision &&
          (pass.role === 'computer' ? this.access.mayUseTerminal(pass.device) : this.access.mayDrivePhoneTerminal(pass))
        if (!allowed() || !tasks.changePane || task.background || !task.paneKeys ||
            remotePaneToken(task, { device: pass.device, revision }) !== act.token ||
            (act.close !== undefined && (!paneId(act.close) || !task.paneKeys.includes(act.close))))
          return answer(false, 'Terminal access or the open panes changed. Check the session and try again.')
        const inFolder = await this.checkedTerminalFolder(task, allowed)
        await tasks.changePane(task.key, task.folder, inFolder, act.close)
        what = (act.close ? 'Closed a terminal in ' : 'Opened a terminal in ') + task.title
      }
      // A terminal Togle only watches is answered at its computer. A background task uses the agent's own controls.
      else if (task.terminal && !task.screen) return answer(false, 'That task runs in a terminal. It is answered only at its own computer.')
      else if (approval) {
        const allowed = phoneApproval ? this.access.mayApproveFromPhone(pass) : this.access.mayUseTerminal(pass.device)
        if (!tasks.decideApproval || !allowed || (phoneApproval && (task.state !== 'waiting' || !canMessageFromPhone(task))))
          return answer(false, 'This host has not granted approval access to this device.')
        if (typeof act.request !== 'string' || typeof act.token !== 'string' || !/^[A-Za-z0-9_-]{43}$/.test(act.token))
          return answer(false, 'Check the current permission request and try again.')
        const decision = act.what === 'allow-once' ? 'allow-once' : 'refuse'
        tasks.decideApproval(task.key, act.request, decision, request =>
          remoteApproval(request, task.key, { device: pass.device, revision })?.approval === act.token)
        what = decision === 'allow-once' ? `Allowed a request once in ${task.title}` : `Refused a request in ${task.title}`
      }
      else if (act.what === 'set-yolo') {
        if (!tasks.setYolo || (pass.role === 'computer' ? !this.access.mayUseTerminal(pass.device) :
          !this.access.mayDrivePhoneTerminal(pass) || !!task.background || act.lease !== undefined))
          return answer(false, 'This host has not granted YOLO access to this device.')
        const { yolo } = task
        if (!yolo || typeof act.enabled !== 'boolean' || remoteYoloToken(yolo, task.key, { device: pass.device, revision }) !== act.token)
          return answer(false, 'The session’s YOLO setting changed. Check the session and try again.')
        const lease = act.lease
        if (lease !== undefined && (typeof lease !== 'string' || !/^[a-f0-9]{24}$/.test(lease)))
          return answer(false, 'That temporary setting is invalid.')
        const allowed = () => revision === this.sharingRevision &&
          (pass.role === 'phone' ? this.access.mayDrivePhoneTerminal(pass) : this.access.holdsTerminal(pass.device)) &&
          (!lease || this.connectedDevice(pass.device, 'computer'))
        // Keep the grant attached to the same real folder for every automatic
        // decision. Turning it off must still work when the folder disappears.
        const grant = act.enabled ? await this.checkedTerminalFolder(task, allowed) : allowed
        tasks.setYolo(task.key, act.enabled, yolo.version, grant, lease && pass.device + '/' + lease)
        what = `Turned YOLO mode ${act.enabled ? 'on' : 'off'} in ${task.title}`
      }
      else if (act.what === 'refuse') {
        const request = task.pending.find((item) => item.id === act.request)
        if (!request || request.kind === 'question') return answer(false, 'That request was answered already.')
        tasks.answer(task.key, request.id, 'refuse')
        what = `Refused ${request.connector ?? request.command ?? 'a change'} in ${task.title}`
      } else if (act.what === 'stop') {
        if (task.turnOver && task.state === 'working') return answer(false, 'The agent’s turn has already ended.')
        await tasks.stop(task.key)
        what = `Stopped ${task.title}`
      } else if (act.what === 'end-commands') {
        await tasks.endCommands(task.key)
        what = `Ended the commands of ${task.title}`
      } else return answer(false, 'From another device, a task can be refused or stopped.')
      const { record, saved } = this.recordActivity(pass, what)
      await saved
      this.emit('acted', record)
      this.tasksChanged()
      this.emit('changed')
      await answer(true, undefined, result)
    } catch (error) {
      if (act.what === 'start-task' && error instanceof RemoteStartUnconfirmed) await answer(true)
      else await answer(false, (error as Error).message)
    }
  }

  // ---- Keeping --------------------------------------------------------------------------------------------------------------

  private resetServerSharing(): void {
    this.sharingKey = undefined
    this.serverRegistration = undefined
    this.sharedFolder = undefined
    this.shareSubfolders = false
    this.shareTerminalSessions = false
    this.terminalHistoryScope = undefined
    this.terminalPeers.clear()
    this.closeTerminals()
    this.actOnThis = false
    this.sharingRevision++
  }

  /** This device is no longer one of the person's devices: what it knew of them goes. Its own keys stay. */
  private letGo(): void {
    if (this.standing !== 'removed') this.removedDevice = this.identity?.device
    this.actionReceipts.clear()
    this.receiptResumePeers.clear()
    this.folderReviews.clear()
    this.deviceSessions?.disconnect()
    this.taskDelivery.clear()
    this.chatFollower.close()
    this.chatHost.clear()
    this.relayPass = undefined
    this.standing = 'removed'
    this.terminalPeers.clear()
    this.terminalOwner = undefined
    this.closeTerminals()
    if (this.options.kind === 'server') this.resetServerSharing()
    this.invite = undefined
    this.adding = undefined
    this.recovery = undefined
    void this.options.store.write('reach-recovery', null).catch(() => undefined)
    this.boundAccount = undefined
    this.legacyBinding = false
    this.verifyingAccount = undefined
    this.book = undefined
    this.recoveryNotice = undefined
    this.bookRenewal = undefined
    if (this.options.kind === 'computer') void this.outbox.discard().catch(() => undefined)
    this.remote.clear()
    this.hostUpdates.clear()
    this.sentHostUpdates.clear()
    this.resetTaskPeers()
    this.phoneSends.clear()
    this.online.clear()
    this.checkRemoteRequests()
    this.keys.clear()
    this.problem = undefined
    void this.saveBook().catch(() => undefined)
    this.emit('changed')
  }

  private saveBook(): Promise<void> {
    return this.writeBook({
      standing: this.standing,
      account: this.boundAccount ?? null,
      deviceAccessScope: this.deviceAccessScope,
      ...(this.standing === 'removed' && this.removedDevice ? { removedDevice: this.removedDevice } : {}),
      ...(this.relayPass ? { relayPass: this.relayPass } : {}),
      ...(this.standing === 'member' && this.serverRegistration ? { serverRegistration: this.serverRegistration } : {}),
      ...(this.book ? { book: this.book.data() } : {}),
      ...(this.sharingKey ? { sharingKey: this.sharingKey } : {})
    })
  }

  private writeBook(snapshot: SavedBook): Promise<void> {
    const saved = this.savingBook.then(() => this.options.store.write(FILES.book, snapshot))
    this.savingBook = saved.catch(() => undefined)
    return saved
  }

  private async until(check: () => boolean, ms: number): Promise<void> {
    const began = Date.now()
    while (!check()) {
      if (Date.now() - began > ms) throw new CourierError('later', 'The device connection timed out. Try again.')
      await new Promise((resolve) => setTimeout(resolve, 50))
    }
  }
}

