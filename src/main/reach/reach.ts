// Reach on this device: its keys, its place among the person's devices, its connection to Studio's courier, adding a
// device by its code, and what passes between devices. Everything between two devices is locked for the two of them;
// the courier carries it and reads only who it is from and for.
//
// Between devices pass: the book (who is in the group, renewed passes, removals), the tasks a computer shares, and acts
// on a task from another device. A desktop with Terminal access can approve a single request after reviewing it in Chat.
//
// Hosted device access is limited to the beta accounts authorized by the relay.
import { EventEmitter } from 'node:events'
import { createHash, createHmac, randomBytes } from 'node:crypto'
import { realpathSync } from 'node:fs'
import { realpath } from 'node:fs/promises'
import path from 'node:path'
import { setTimeout as wait } from 'node:timers/promises'
import { isDeviceId, MAX_RESTORE_PASSES, type Box, type DeviceKind } from '@shared/courier-protocol'
import { ActionReceipts, canRecoverActionReceipt, probeActionReceipt } from '@shared/action-receipts'
import type { DeviceNote } from '@shared/device-note'
import { PairingApproval, type PairingApprovalNote } from '@shared/pairing-approval'
import { DeviceSessions, isSessionNote } from '@shared/device-sessions'
import type { AdmissionTiming, ConnectionTiming } from '@shared/reach-timing'
import { TaskReadinessTiming, type TasksReadyTiming } from '@shared/task-readiness'
import { REPLACEMENT_INVITATION, verifiesGroupRecovery, type GroupRecoveryProof } from '@shared/reach-recovery'
import { approveHandoff, handoffKey, listHandoffs, RECOVERY_WAITING, RECOVERY_WINDOW_MS, recoveryScope, RecoveryWaiting, requestHandoff, verifiesReturningPass } from '@shared/reach-handoff'
import { REQUEST_TIME_ERROR, requestIsFresh } from '@shared/reach-time'
import { isHostUpdateStatus, versionOf } from '@shared/update-release'
import type { HostUpdateMode, HostUpdateStatus } from '@shared/updates'
import { decodeSessionReport, isChatCursor, isHistoryCursor, isPhoneQuery, isUsageReport, type ChatCursor, type ChatFollowEvent, type HistoryCursor, type PhoneDelivery, type PhoneQuery, type PhoneReport, type PhoneSessionReport, type PhoneUsageReport } from '@shared/phone-report'
import { remoteChildFolder, remoteFolderName, remoteFolderPath, type ActedHere, type DeviceTasks, type ReachDevice, type ReachState, type RemoteAct, type RemoteFolderCreate, type RemoteFolderRead, type RemoteFolders, type RemoteGroupAction, type RemoteGroupChange, type RemoteReplyResult, type RemoteStart, type RemoteStartOffer, type RemoteTask, type ReplyOutboxSnapshot, type SessionHandoff } from '@shared/reach'
import { isPhoneAccessLevel, type HostPhoneAccess, type PhoneAccessLevel } from '@shared/reach'
import { canOpenRemoteTaskScreen, CLAUDE_FOLDER_TRUST_REQUIRED, type RunnerStatus, type StartRequest, type TaskView, type ViewRequest } from '@shared/runner'
import { NO_GROUPS, type GroupChange, type TaskGroups } from '@shared/task-groups'
import { TERMINAL_DISCONNECTED, terminalFrame, terminalId, terminalRequest, type RemoteTerminalFrame, type RemoteTerminalRequest, type TerminalSize } from '@shared/remote-terminal'
import { ATTACHMENT_BYTES, ATTACHMENT_CHUNK, ATTACHMENT_COUNT, LARGE_ATTACHMENT_CHUNK, attachmentId, attachmentName, fileOffers, pictureId, previewType, type AttachmentAction, type AttachmentScope, type FileInput, type FileOffer, type PictureChunk } from '@shared/remote-attachments'
import { withFilePaths } from '@shared/pasted-pictures'
import { deviceId, issuePass, lock, lockBytes, makeIdentity, normalCode, pairKey, passHolds, signedBy, signWith, unlock, unlockBytes, type Identity, type Pass } from './crypto'
import { Book, isPass, type BookData } from './book'
import { CourierError, CourierLink, type ConnectionResumeReason, type LinkAdmission, type LinkOptions } from './link'
import { formatRecoveryKey, makeRecoveryKey, parseRecoveryKey, recoveryPublicKey, signedRecoveryAnchor, type RecoveryKey } from './recovery'
import { Adding, Joining, codeFor, isCandidate, isCode, roomOf, type Candidate, type Welcome } from './pairing'
import { chatCursorToken } from '@shared/chat-cursor-token'
import { ChatFollower, isChatFollowId, type ChatFollowNote } from '@shared/chat-follow'
import { ChatHost } from './chat-follow'
import { PhoneMessageNotDispatched, phoneReport, ReportSessionChanged, type PhoneReportSources } from './phone-report'
import { canMessageFromPhone, hideSecrets, pilotQuestion, prepareTaskReport, recentTasks, remoteApproval, remoteYoloToken, sharePhoneSummaries, sharePhoneTasks, shareTasks } from './share'
import type { StudioAccount } from './studio-account'
import { acceptRelayPass, issueRelayPass, requestCloudflareAdmission, requestCloudflareAdmissionDetails, requestCloudflareGroup, type RelayPass } from './cloudflare'
import { cloudflareInviteCode, isCloudflareInvite, publicDeviceKeys, readCloudflareInvite, readServerRegistration, relayHttp, RelayResponseError, requestCloudflareAdmissionDetails as admitCloudflare, requestCloudflarePair, type RelayAdmissionTiming } from '@shared/cloudflare-client'
import { expandTerminalFrame, TerminalHost, type HostedTerminal } from './terminal'
import { receivedGroups, shareGroupList } from './groups'
import { createSharedFolder, FOLDER_PAGE_SIZE, readSharedFolders, resolveSharedFolder, sharedFolderRef } from './folders'
import { AttachmentInbox, attachmentChunkBytes, fileDigest, readAttachmentPicture, type PictureData, type PictureSource, type StagedAttachments } from './attachments'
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
  type TaskDeliveryNote, type TaskDeliveryOptions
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
  start?(request: StartRequest, checkAccess: () => void): Promise<TaskView>
  reviewFolder?(folder: string, checkAccess: () => void): Promise<HostedTerminal>
  groups?: { get(): TaskGroups; change(change: GroupChange): Promise<unknown> | unknown }
  answer(key: string, request: string, decision: 'refuse'): void
  approve?(key: string, request: string, matches: (request: ViewRequest) => boolean): void
  setYolo?(key: string, enabled: boolean, version: string, allowed: () => boolean): void
  replyChoice(key: string, inputId: string, choice: number): void
  stop(key: string): Promise<void>
  endCommands(key: string): Promise<number>
  phone?: PhoneReportSources
  phoneMessage?(key: string, text: string, quote?: string): Promise<PhoneDelivery>
  phoneQueue?(key: string, revision: string, action: 'send' | 'remove', index?: number): Promise<void>
  terminalHandoff?: {
    offer(task: TaskView): SessionHandoff | undefined
    takeOver(task: TaskView, token: string, allowed: () => boolean): Promise<void>
  }
  terminal?(key: string, folder: string, size?: TerminalSize): Promise<HostedTerminal>
}

export interface ReachOptions {
  hostedBeta?: boolean
  approveDeviceChange?: (operation: 'enable' | 'recover' | 'save') => Promise<void>
  courier: string
  cloudflareOnly?: boolean
  deviceSessions?: false
  cloudflareRelay?: string
  store: ReachStore
  /** What this install is: the app on a computer you sit at, or the connector on a server. */
  kind: DeviceKind
  /** This device's name, as the person's other devices list it. */
  name: () => string
  account?: StudioAccount
  tasks?: ReachTasks
  hostUpdates?: { status(): HostUpdateStatus; request(version: string, mode: HostUpdateMode, allowed: () => boolean): void }
  attachmentFolder?: string
  /** Opt-in for listed Codex answers from paired controllers in the private pilot. */
  phonePilot?: boolean
  /** Independent opt-in to share scoped session activity and provider usage with a paired phone. */
  phoneActivity?: boolean
  /** Also share this host’s provider-wide totals and limits outside the shared folder. */
  accountUsage?: boolean
  /** Shares scoped conversations with paired computers in the development pilot. */
  desktopActivity?: boolean
  /** Opt-in to typed replies and their controls in a development host's shared folder. */
  phoneMessages?: boolean
  /** When supplied in the pilot, only this exact absolute workspace is shared or acted upon. */
  pilotFolder?: string
  now?: () => number
  open?: LinkOptions['open']
  delays?: number[]
  presence?: LinkOptions['presence']
  timing?: (value: ConnectionTiming | AdmissionTiming | TasksReadyTiming) => void
}

/** What passes between two devices, inside a locked box. */
type CheckStart = { what: 'check-start'; id: string; token: string }
type UpdateHost = { what: 'update-host'; version: string; mode: HostUpdateMode }
type SetHostPhoneAccess = { what: 'host-phone-access'; phone: string; allow: boolean }
type AttachmentData = string | Buffer
type DeviceAction = RemoteAct | RemoteStart | CheckStart | UpdateHost | SetHostPhoneAccess | RemoteGroupAction | RemoteFolderRead | RemoteFolderCreate | AttachmentAction<AttachmentData>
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
type FolderReview = { folder: string; until: number; checkAccess(): void }
type SharedPicture = { device: string; task: string; revision: number; expires: number; source: PictureSource }
type SharingSettings = { actOnThis?: boolean; sharedFolder?: string; shareSubfolders?: boolean; shareTerminalSessions?: boolean; shareTerminalHistory?: boolean; terminalHistoryScope?: string | null; terminalPeers?: string[]; terminalOwner?: string }
type DeviceAccess = { owner: string; devices: string[]; blocked?: string[]; scope?: string }
const DEVICE_ACCESS_KINDS = ['chat', 'control', 'usage'] as const
type DeviceAccessKind = typeof DEVICE_ACCESS_KINDS[number]
export const DEVICE_ACCESS_FILES: Record<DeviceAccessKind, string> = {
  chat: 'reach-chat-access', control: 'reach-control-access', usage: 'reach-usage-access'
}
const CHAT_REPLIES_OFF = 'This host has turned off Chat replies from this device.'
const VIEW_ONLY = 'This device has view-only access on the host.'
const HOST_PHONE_ACCESS_UNAVAILABLE = 'Phone access is unavailable on this device.'
const RENEW_EVERY_MS = 6 * 3600_000
const TASKS_WAIT_MS = 400
const ATTACHMENT_REQUESTS_AT_ONCE = 3
// Leave room on the relay for Chat, Terminal and other device messages.
const ATTACHMENT_REQUESTS_PER_SECOND = 20
const ATTACHMENT_HEADER_BYTES = 2_048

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
  return readReachNote(unlockBytes(key, box))
}

function readReachNote(plain: Buffer): Note {
  if (plain[0] !== 0) return JSON.parse(plain.toString('utf8')) as Note
  const end = plain.indexOf(0, 1)
  const length = plain.length - end - 1
  if (end <= 1 || end - 1 > ATTACHMENT_HEADER_BYTES || length <= 0 || length > LARGE_ATTACHMENT_CHUNK)
    throw new Error('That attachment chunk is invalid.')
  const note = JSON.parse(plain.toString('utf8', 1, end)) as Note
  const bytes = plain.subarray(end + 1)
  if (note?.kind === 'act' && note.act?.what === 'attachment-chunk' && note.act.data === undefined) note.act.data = bytes
  else if (note?.kind === 'acted' && note.ok === true && note.picture && typeof note.picture === 'object' &&
    !Array.isArray(note.picture) && note.picture.data === undefined) note.picture.data = bytes
  else throw new Error('That attachment chunk is invalid.')
  return note
}

function startOfferValid(offer: RemoteStartOffer | undefined): offer is RemoteStartOffer {
  return !!offer && typeof offer.token === 'string' && /^[A-Za-z0-9_-]{43}$/.test(offer.token) &&
    typeof offer.folder === 'string' && offer.folder.length > 0 && offer.folder.length <= 180 &&
    Array.isArray(offer.agents) && offer.agents.length > 0 && offer.agents.length <= 40 &&
    offer.agents.every(agent => agent && typeof agent.runner === 'string' && /^[\w.-]{1,100}$/.test(agent.runner) &&
      typeof agent.name === 'string' && agent.name.length <= 120)
}

function withinFolder(workspace: string, folder: string): boolean {
  const relative = path.relative(workspace, folder)
  return relative !== '..' && !relative.startsWith('..' + path.sep) && !path.isAbsolute(relative)
}

function readHostPhoneAccess(value: unknown): HostPhoneAccess[] | undefined {
  if (!Array.isArray(value) || value.length > 60 || !value.every(item => isDeviceId(item?.device) && isPhoneAccessLevel(item.access)) ||
    new Set(value.map(item => item.device)).size !== value.length) return
  return value.map(({ device, access }) => ({ device, access }))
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
  private identity?: Identity
  private removedDevice?: string
  private serverRegistration?: string
  private book?: Book
  private bookRenewal?: BookRenewal
  private savingBook: Promise<void> = Promise.resolve()
  private link?: CourierLink
  private cloudflare?: CourierLink
  private readonly cloudflareOnline = new Set<string>()
  private relayPass?: unknown
  private admissionDenied = false
  private recoveryNotice?: { book: Book; proof: GroupRecoveryProof; grant: string; since: number }
  private acceptingRecovery = false
  private readonly returningDevices = new Map<string, Pass>()
  private reviewingRecovery?: AbortController
  private joiningInvite?: { link: CourierLink; room: string; timer: ReturnType<typeof setTimeout>; joining?: Joining; committing?: boolean }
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
  private terminalOwner?: string
  private readonly deviceAccess: Partial<Record<DeviceAccessKind, DeviceAccess>> = {}
  /** The local pairing that owns these grants. Existing groups use null. */
  private deviceAccessScope: string | null = null
  private savingDeviceAccess: Promise<void> = Promise.resolve()
  private readonly terminalHost = new TerminalHost()
  private readonly terminalStreams = new Map<string, string>()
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
  private readonly phoneSends = new Map<string, { request: string; delivery: Promise<PhoneDelivery> }>()
  private readonly sendingToTasks = new Set<string>()
  private sharing?: TaskSharing
  private renewing?: ReturnType<typeof setInterval>
  private code?: { room: string; joining: Joining; expiresAt: number; joined: boolean; problem?: string }
  private openingRoom?: Promise<void>
  private codeWanted = false
  private codeTries = 0
  /** A device being added here: its room, and the exchange once the room is joined. */
  private adding?: { room: string; adding?: Adding; stage: NonNullable<ReachState['adding']>['stage']; candidate?: Candidate; expected?: Candidate['kind']; message?: string; alreadyPaired?: boolean }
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
    if (options.timing) this.taskReadiness = new TaskReadinessTiming(options.kind, options.timing)
    this.startReceipts = new StartReceipts(options.store, () => this.now)
    this.outbox = new ReplyOutbox(options.store, () => this.now, () => this.emit('changed'),
      (device, task) => this.queuedReplyReadiness(device, task), async (device, message) => (await this.requestAct(device, message)).delivery)
    if (options.cloudflareOnly && options.deviceSessions !== false) this.deviceSessions = new DeviceSessions({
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
        await this.sendBox(device, box, false)
      },
      ready: device => {
        // Noise v1 peers also support sequenced reports and receipts.
        this.taskDelivery.suspend(device)
        this.taskDelivery.advertise(device, true, true)
        this.outbox.wake(device)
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
  private managingDesktop(): string | undefined {
    return this.book?.list().find(pass => this.book?.manages(pass.device))?.device
  }

  terminalSetup(): { device: string; name: string; allowed: boolean } | undefined {
    if (this.options.kind !== 'server' || this.standing !== 'member' || !this.options.tasks?.terminal) return
    const device = this.managingDesktop()
    const peer = device && this.book?.trusted(device, this.now)
    if (peer && peer.role === 'computer') {
      return { device: peer.device, name: peer.name, allowed: this.terminalOwner === peer.device && this.terminalPeers.has(peer.device) }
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
    if (this.options.cloudflareOnly || this.options.kind === 'server') this.relayPass = saved?.relayPass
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
    const loadSharing = !this.options.hostedBeta || this.options.kind !== 'server' ||
      (this.standing === 'member' && settings?.sharingKey === this.sharingKey)
    if (loadSharing && this.standing === 'member' && settings?.terminalOwner && settings.terminalOwner === this.managingDesktop() &&
      Array.isArray(settings.terminalPeers)) {
      this.terminalOwner = settings.terminalOwner
      this.terminalPeers = new Set(settings.terminalPeers.filter(isDeviceId).slice(0, 60))
    }
    if (this.options.tasks && this.options.kind !== 'phone' && this.standing === 'member' && (loadSharing || this.deviceAccessScope !== null)) {
      await this.loadDeviceAccess(saved?.deviceAccessScope === undefined)
    }
    this.actOnThis = this.options.hostedBeta || this.options.kind === 'server'
      ? loadSharing && settings?.actOnThis === true : settings?.actOnThis !== false
    if (loadSharing && this.options.hostedBeta && typeof settings?.sharedFolder === 'string' && path.isAbsolute(settings.sharedFolder)) {
      this.sharedFolder = settings.sharedFolder
      this.shareSubfolders = settings.shareSubfolders === true
      this.shareTerminalSessions = this.options.kind === 'server' && settings.shareTerminalSessions === true
      if (settings.shareTerminalHistory === true && (this.shareTerminalSessions ||
        (this.options.kind === 'computer' && settings.terminalHistoryScope === this.deviceAccessScope))) {
        this.terminalHistoryScope = this.deviceAccessScope
      }
    }
    if (this.options.hostedBeta && this.options.kind === 'server' && !this.sharedFolder) this.actOnThis = false
    this.acted = (await this.options.store.read<ActedHere[]>(FILES.acted)) ?? []
    if (this.options.kind === 'computer') {
      const muted = await this.options.store.read<unknown>(FILES.muted).catch(() => null)
      if (Array.isArray(muted)) this.mutedNotifications = new Set(muted.filter(isDeviceId).slice(0, 60))
    }
    this.link = this.createLink(this.identity)
    if (this.standing === 'member' && !this.accountPaused()) {
      if (this.needsCloudflareInvitation()) this.problem = 'Ask the managing computer for an invitation to continue on Cloudflare.'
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
      admission: this.options.cloudflareOnly ? signal => this.admitCloudflareMember(signal) : undefined,
      memberOnly: this.options.cloudflareOnly,
      accountToken: async () => {
        if (!this.boundAccount && !this.legacyBinding) return undefined
        const user = this.options.account?.who()?.user
        const token = await this.options.account?.token()
        if (!token || !user || user !== this.options.account?.who()?.user || this.accountPaused()) throw new Error('Sign in to resume remote access.')
        return token
      }
    })
    this.wire(link)
    return link
  }

  resumeConnection(reason: ConnectionResumeReason = 'wake'): void {
    this.link?.resumeConnection(reason)
    this.cloudflare?.resumeConnection(reason)
    if (!this.options.cloudflareOnly || this.options.kind !== 'computer' || this.accountPaused() ||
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
    this.stopCloudflare()
    this.link?.stop()
    this.terminalHost.close()
    this.checkRemoteRequests()
  }

  // ---- What the window shows ------------------------------------------------------------------------------------------

  state(): ReachState {
    if (this.accountPaused() || this.legacyBinding) return { available: true, standing: 'alone', link: 'off', devices: [], acted: [], actOnThis: false, accountPaused: true }
    const me = this.identity && this.book?.get(this.identity.device)
    const manages = this.options.kind === 'computer' && !!me && this.book?.manages(me.device) === true
    const devices: ReachDevice[] = (this.book?.list() ?? []).map((pass) => {
      const phoneAccess = pass.device === me?.device && this.canManageLocalPhoneAccess()
        ? this.phoneAccessRoster() : manages ? this.currentHostPhoneAccess(pass.device) : undefined
      return {
        device: pass.device, name: pass.name, role: pass.role, me: pass.device === this.identity?.device,
        online: pass.device === this.identity?.device ? this.link?.state === 'member' : this.online.has(pass.device),
        ...(this.deviceSessions?.updateRequired(pass.device) ? { updateRequired: true } : {}),
        ...(pass.role === 'server' && this.hostUpdates.has(pass.device) ? { update: this.hostUpdates.get(pass.device)!.status } : {}),
        ...(phoneAccess ? { phoneAccess } : {}),
        ...(pass.role === 'phone' ? { starts: !!pass.starts }
          : manages && pass.device !== me?.device ? { notifications: !this.mutedNotifications.has(pass.device) } : {}),
        ...(pass.device !== me?.device && this.canConfigureDeviceAccess('chat', pass.role) ? { chatReplies: this.deviceAllowed('chat', pass.device) } : {}),
        ...(pass.device !== me?.device && this.canConfigureDeviceAccess('control', pass.role) ? { remoteControl: this.deviceAllowed('control', pass.device) } : {}),
        ...(this.canConfigureDeviceAccess('usage', pass.role) ? { agentUsage: this.phoneUsageFor(pass) } : {})
      }
    })
    const who = this.options.account?.who()
    return {
      available: true,
      ...(this.options.hostedBeta ? { hostedBeta: true, sharedFolder: this.sharedFolder } : {}),
      ...(this.shareSubfolders ? { shareSubfolders: true } : {}),
      ...(this.shareTerminalSessions ? { shareTerminalSessions: true } : {}),
      ...(this.shareTerminalHistory ? { shareTerminalHistory: true } : {}),
      ...(this.options.tasks?.terminal ? { terminalPeers: [...this.terminalPeers] } : {}),
      ...(this.options.phonePilot && this.options.kind === 'computer' ? { phonePilot: true } : {}),
      ...(who ? { account: { email: who.email } } : {}),
      link: this.link?.state ?? 'off',
      ...(this.link?.state === 'member' && this.link.welcome?.connection ? { connection: this.link.welcome.connection } : {}),
      standing: this.standing,
      ...(this.options.cloudflareOnly ? { cloudflareOnly: true, ...(this.needsCloudflareInvitation() ? { needsInvitation: true } : {}),
        ...(this.joiningInvite ? { joiningInvitation: true } : {}),
        ...(this.recoveryNotice && !this.joiningInvite ? { waitingForRecovery: true } : {}) } : {}),
      canManageDevices: !!this.identity && !!this.book?.manages(this.identity.device),
      ...(this.options.cloudflareOnly && this.standing === 'member' && me ? { canPairDevices: true } : {}),
      ...(this.reconnectManager() ? { canReconnectDevices: true } : {}),
      ...(this.invite && this.link?.state === 'member' ? { invite: this.invite } : {}),
      ...(this.addFromAnother ? { addFromAnother: true } : {}),
      ...(me ? { me: { device: me.device, name: me.name, role: me.role } } : this.identity ? { me: { device: this.identity.device, name: this.options.name(), role: this.options.kind } } : {}),
      devices: devices.sort((a, b) => Number(b.me) - Number(a.me) || a.name.localeCompare(b.name)),
      ...(this.code ? { code: { code: this.code.joining.code, expiresAt: this.code.expiresAt, joined: this.code.joined, ...(this.code.problem ? { problem: this.code.problem } : {}) } } : {}),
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
      list.push({
        device, name: pass.name, role: pass.role, online: !updateRequired && this.online.has(device) && (!shared || this.hasCurrentTaskReport(device)),
        tasks: shared?.tasks ?? [], at: shared?.at ?? 0,
        ...(updateRequired ? { updateRequired } : {}),
        ...(shared?.canAct === undefined ? {} : { canAct: shared.canAct }),
        ...(shared?.phoneReports ? { phoneReports: true } : {}),
        ...(shared?.phoneChatChanges ? { phoneChatChanges: true } : {}),
        ...(shared?.chatFollow ? { chatFollow: true } : {}),
        ...(shared?.desktopReports ? { desktopReports: true } : {}),
        ...(shared?.attachments ? { attachments: true } : {}),
        ...(shared?.fileActions ? { fileActions: true } : {}),
        ...(shared?.agentUsage ? { agentUsage: true } : {}),
        ...(shared?.start ? { start: shared.start } : {}),
        ...(shared?.groups ? { groups: shared.groups } : {})
      })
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

  private mayManageHost(controller: string): boolean {
    return this.options.kind !== 'phone' && this.standing === 'member' && this.link?.welcome?.connection === 'on' &&
      !this.accountPaused() && !this.legacyBinding && this.book?.trusted(controller, this.now)?.role === 'computer' &&
      this.book.manages(controller) && this.canActFrom(controller)
  }

  private mayManagePhoneAccess(controller: string): boolean {
    return this.options.hostedBeta === true && this.mayManageHost(controller) && this.phoneChatOn() &&
      this.acceptsChat('computer', 'send-message') && this.deviceAllowed('chat', controller)
  }

  private canManageLocalPhoneAccess(): boolean {
    return this.options.kind === 'computer' && this.options.hostedBeta === true && this.canConfigureDeviceAccess('chat', 'phone')
  }

  private phoneAccessLevel(device: string): PhoneAccessLevel {
    if (!this.deviceAllowed('control', device)) return 'view'
    return this.deviceAllowed('chat', device) ? 'chat' : 'control'
  }

  private currentHostPhoneAccess(host: string): HostPhoneAccess[] | undefined {
    const role = this.book?.trusted(host, this.now)?.role
    if ((role === 'computer' || role === 'server') && this.connectedDevice(host, role) && this.hasCurrentTaskReport(host))
      return this.remote.get(host)?.phoneAccess
  }

  private phoneAccessRoster(): HostPhoneAccess[] {
    const book = this.book
    return (book?.list() ?? []).filter(peer => peer.role === 'phone' && book?.trusted(peer.device, this.now))
      .slice(0, 60).map(peer => ({ device: peer.device, access: this.phoneAccessLevel(peer.device) }))
  }

  private changePhoneAccess(phone: string, allow: boolean, authorized?: () => boolean): Promise<void> {
    // Control gates both capabilities, so a failed Chat write cannot grant task controls.
    return this.saveDeviceAccess(allow ? ['chat', 'control'] : 'control', { device: phone, on: allow }, authorized)
  }

  async setHostPhoneAccess(host: string, phone: string, allow: boolean): Promise<void> {
    if (this.options.kind !== 'computer' || !this.identity || !this.book ||
      this.book.trusted(phone, this.now)?.role !== 'phone' || typeof allow !== 'boolean')
      throw new Error(HOST_PHONE_ACCESS_UNAVAILABLE)
    if (host === this.identity.device && this.canManageLocalPhoneAccess()) {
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
      const status = { ...current, canUpdate: current.canUpdate && this.mayManageHost(device) }
      const snapshot = JSON.stringify(status)
      if (!only && this.sentHostUpdates.get(device) === snapshot) continue
      this.sentHostUpdates.set(device, snapshot)
      void this.send(device, { kind: 'host-update', status, at: this.now }).catch(() => {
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
        this.cancelCode()
      }
      const token = await this.options.account?.token()
      if (!token || account !== this.options.account?.who()?.user) throw new Error('Sign in to your Togle account first.')
      if (this.options.cloudflareOnly) {
        await this.connectCloudflareGroup(account, token, resuming, previous)
        return
      }
      this.problem = undefined
      this.verifyingAccount = account
      this.claimingOwner = !resuming
      const recovery = resuming ? undefined : recoveryPublicKey(await this.localRecoveryKey(account))
      if (account !== this.options.account?.who()?.user) throw new Error('Sign in with your Togle account first.')
      this.link.signInWith(token, resuming ? {} : { recovery, previous })
      this.emit('changed')
      if (!resuming) {
        await this.until(() => this.link?.state === 'refused' || this.standing === 'member', 20_000)
        if (this.standing !== 'member') throw new Error(this.problem ?? 'Togle couldn’t connect your computer.')
      }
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

  private async connectCloudflareGroup(account: string, token: string, resuming: boolean, previous?: RecoveryKey): Promise<void> {
    if (resuming && this.needsCloudflareInvitation() && !this.recoveryNotice) throw new Error('Ask the managing computer for an invitation to continue on Cloudflare.')
    if (!resuming) {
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
      if (this.link?.state !== 'member') throw new Error(this.problem ?? 'Togle could not connect to Cloudflare.')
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
    if (this.options.cloudflareOnly && identity && book && proof && proof.owner.device === identity.device &&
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
    if (!this.options.cloudflareOnly || !identity || !book?.manages(identity.device) || !recovery || recovery.account !== boundAccount ||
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
      this.codeWanted = false
      this.code = undefined
      this.adding = undefined
      this.invite = undefined
      this.rejectActionReplies(new Error('Remote access is paused.'))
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

  // ---- Showing a code (the new device) -----------------------------------------------------------------------------------

  /** Shows a code to type into a computer of the group; a new one comes by itself after a wrong try or when time is up. */
  async showCode(): Promise<void> {
    if (this.options.cloudflareOnly) throw new Error('Use an invitation from the managing computer.')
    if (this.accountPaused()) throw new Error('Sign in with the Togle account that connected this computer.')
    if (this.standing === 'member') throw new Error('This device is one of your devices already.')
    this.codeWanted = true
    this.codeTries = 0
    this.problem = undefined
    if (this.code) {
      this.link?.say({ t: 'room-close', room: this.code.room })
      this.code = undefined
      this.emit('changed')
    }
    await this.openRoom()
  }

  cancelCode(): void {
    this.endCloudflareInvitation()
    if (this.recoveryNotice && !this.accountPaused()) this.link?.start()
    this.codeWanted = false
    if (this.code) this.link?.say({ t: 'room-close', room: this.code.room })
    this.code = undefined
    if (this.standing !== 'member' && !this.options.account?.who()) this.link?.stop()
    this.emit('changed')
  }

  private openRoom(): Promise<void> {
    this.openingRoom ??= this.createRoom().finally(() => { this.openingRoom = undefined })
    return this.openingRoom
  }

  private async createRoom(): Promise<void> {
    const link = this.link!
    if (link.state !== 'guest' && link.state !== 'member') {
      const user = this.options.account?.who()?.user
      if (user) {
        const token = await this.options.account?.token()
        if (!token || user !== this.options.account?.who()?.user || !this.codeWanted) throw new Error('Sign in again to pair this computer.')
        link.signInWith(token, { pairOnly: true })
      } else link.start()
      await this.until(() => link.state === 'guest' || link.state === 'member' || link.state === 'refused', 20_000)
    }
    if (link.state === 'refused') throw new Error(link.refusal?.message ?? 'This computer couldn’t connect to your devices.')
    const session = randomBytes(16)
    if (!this.codeWanted || this.accountPaused()) return
    const opened = await link.request({ t: 'room-open', session: session.toString('base64url') })
    if (!this.codeWanted || this.accountPaused()) {
      if (opened.room) link.say({ t: 'room-close', room: opened.room })
      return
    }
    if (!opened.room) throw new Error('We couldn’t get a pairing code. Try again.')
    const code = codeFor(opened.room)
    const { device, sign, agree } = this.identity!
    const me: Candidate = { device, sign, agree, kind: this.options.kind, name: this.options.name().slice(0, 60) || 'Computer' }
    this.code = { room: opened.room, joining: new Joining(code, session, me), expiresAt: opened.expiresAt ?? this.now + 600_000, joined: false }
    this.emit('changed')
  }

  /** The code's room ended without the device being added: another code, while the person still wants one. */
  private codeEnded(problem?: string): void {
    const had = this.code
    this.code = undefined
    if (!this.codeWanted || this.standing === 'member') { this.emit('changed'); return }
    if (++this.codeTries > 20) { this.codeWanted = false; this.problem = problem ?? 'No computer took the code. Show a new one when you are ready.'; this.emit('changed'); return }
    this.emit('changed')
    setTimeout(() => {
      if (!this.codeWanted || this.code) return
      void this.openRoom().then(() => {
        if (problem && this.code) { this.code.problem = problem; this.emit('changed') }
      }, (error: Error) => { this.problem = error.message; this.emit('changed') })
    }, had ? 500 : 0).unref?.()
  }

  // ---- Inviting and approving a device ---------------------------------------------------------------------------------

  /** Creates a one-time invitation. The secret in its QR code stays off the relay. */
  async openInvite(): Promise<void> {
    const { link, identity, book } = this
    const manages = !!identity && book?.manages(identity.device)
    if (link?.state !== 'member' || link.welcome?.connection !== 'on' || !identity || !book?.trusted(identity.device, this.now) ||
        (!manages && !this.options.cloudflareOnly)) {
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
      const code = room && (this.options.cloudflareOnly ? cloudflareInviteCode(room, secret)
        : /^[A-Za-z0-9_-]{22}$/.test(room) ? `togle-pair:v1:${room}:${secret}` : undefined)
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

  /** Joins a Cloudflare invitation while leaving any saved group untouched until the encrypted welcome arrives. */
  async joinInvitation(value: string): Promise<void> {
    const invite = readCloudflareInvite(value)
    let identity = this.identity
    if (!this.options.cloudflareOnly || !invite || !identity) throw new Error('Use the Cloudflare invitation from your managing computer.')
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
        const token = this.options.kind === 'server' ? undefined : await this.options.account?.token()
        if (this.options.kind !== 'server' && !token) throw new Error('Sign in with the managing computer’s Togle account.')
        return requestCloudflarePair(this.options.courier, room, identity, this.options.kind, token, signal)
      }
    })
    const timer = setTimeout(() => this.endCloudflareInvitation('This invitation expired. Ask for a new one.'), 10 * 60_000)
    timer.unref?.()
    const attempt = { link, room, timer } as NonNullable<Reach['joiningInvite']>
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
    const account = this.options.kind === 'server' ? undefined : this.options.account?.who()?.user
    if (!book || !credential || attempt.link.welcome?.owner !== welcome.adder.device ||
        (this.options.kind !== 'server' && account !== credential.account)) {
      throw new Error('The managing computer’s invitation could not be verified.')
    }
    if (this.book && !this.book.allowsRecovery(welcome.book, welcome.adder, credential.account,
        new URL(relayHttp(this.options.courier)).origin, this.now)) {
      throw new Error('The saved recovery key could not verify this managing computer.')
    }
    if (!await this.installCloudflareMembership(book, credential, () => this.joiningInvite === attempt)) return
    if (confirmation) attempt.link.say({ t: 'room-say', room: attempt.room, data: confirmation })
    this.endCloudflareInvitation()
    this.link?.start()
    this.emit('changed')
  }

  private async installCloudflareMembership(book: Book, credential: RelayPass, current: () => boolean, registration?: string): Promise<boolean> {
    const account = this.options.kind === 'server' ? undefined : credential.account
    const sameGroup = this.book?.issuers()[0]?.device === book.issuers()[0]?.device
    const sharingKey = this.options.kind === 'server' ? (sameGroup ? this.sharingKey : randomBytes(16).toString('base64url')) : undefined
    const deviceAccessScope = sameGroup ? this.deviceAccessScope : randomBytes(16).toString('hex')
    const savedRegistration = registration ?? (sameGroup ? this.serverRegistration : undefined)
    await this.writeBook({ standing: 'member', account: account ?? null, book: book.data(), deviceAccessScope,
      relayPass: credential, ...(sharingKey ? { sharingKey } : {}),
      ...(savedRegistration ? { serverRegistration: savedRegistration } : {}) })
    if (!current()) return false
    if (this.options.kind === 'server' && !sameGroup) this.resetServerSharing()
    if (!sameGroup) {
      this.terminalPeers.clear()
      this.terminalOwner = undefined
      this.terminalHost.close()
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

  /** The person typed another device's code: joins its room and runs the exchange, up to the person's yes. */
  async addByCode(typed: string, expected?: Candidate['kind']): Promise<void> {
    if (this.options.cloudflareOnly) throw new Error('Send an invitation from the managing computer instead.')
    if (!this.identity || !this.book?.manages(this.identity.device)) throw new Error('Add devices on the computer that manages this group.')
    if (this.options.kind !== 'computer' || this.standing !== 'member') throw new Error('Add a device at a computer that is one of your devices.')
    if (!isCode(typed)) throw new Error('A code is eight letters and digits, like 7F3K-92QD.')
    if (this.adding && this.adding.stage !== 'added' && this.adding.stage !== 'failed') throw new Error('A device is being added already.')
    const link = this.link
    if (link?.state !== 'member' || link.welcome?.connection !== 'on') throw new Error('This computer is not connected to your devices.')
    if (expected && (!this.options.hostedBeta || !this.options.account?.who() || this.accountPaused() || this.legacyBinding)) {
      throw new Error('Sign in to Togle on the computer that manages this group.')
    }
    const code = normalCode(typed)
    const current: NonNullable<Reach['adding']> = { room: roomOf(code), stage: 'joining', expected }
    this.adding = current
    this.emit('changed')
    let joined
    try { joined = await link.request({ t: 'room-join', room: current.room }) } catch (error) {
      if (this.adding !== current) return
      current.stage = 'failed'
      current.message = (error as Error).message
      this.emit('changed')
      throw error
    }
    if (this.adding !== current || current.stage !== 'joining') return
    const session = Buffer.from(joined.session ?? '', 'base64url')
    if (session.length < 16) {
      current.stage = 'failed'
      current.message = 'We couldn’t start pairing with that code. Try again.'
      this.emit('changed')
      return
    }
    current.adding = new Adding(code, session)
    link.say({ t: 'room-say', room: current.room, data: current.adding.open() })
    this.emit('changed')
  }

  private addingState(current: NonNullable<Reach['adding']>): NonNullable<ReachState['adding']> {
    const { candidate, message, stage, alreadyPaired } = current
    if (!candidate) return { stage, message }
    return {
      stage, message, alreadyPaired, name: candidate.name, role: candidate.kind, device: candidate.device,
      ...(this.options.cloudflareOnly ? { canShareAccess: !alreadyPaired && candidate.kind !== 'server' } : {
        canAllowControl: !alreadyPaired && this.canConfigureDeviceAccess('control', candidate.kind),
        canAllowChat: !alreadyPaired && this.canConfigureDeviceAccess('chat', candidate.kind)
      })
    }
  }

  /** Approves the device shown on the add screen, with optional permissions on this computer. */
  async confirmAdd(device?: string, allowControl = false, shareAccess = false): Promise<void> {
    const { identity, book, link } = this
    if (!identity || !book?.trusted(identity.device, this.now) || !link) throw new Error('Connect this device to Togle before approving a device.')
    const manages = book.manages(identity.device)
    if (!manages && !this.options.cloudflareOnly) throw new Error('Add devices on the computer that manages this group.')
    const current = this.adding
    if (!current?.adding || current.stage !== 'confirm' || !current.candidate) throw new Error('There is no device waiting to be added.')
    const { candidate, adding } = current
    if ((device !== undefined || allowControl) && device !== candidate.device) throw new Error('Review the device shown before adding it.')
    const canAllowControl = manages && !current.alreadyPaired && this.canConfigureDeviceAccess('control', candidate.kind)
    if (allowControl && !canAllowControl) throw new Error('Remote control is unavailable for this device.')
    const admission = link.welcome
    const stillAdding = () => this.adding === current && current.stage === 'adding' && this.book === book && this.link === link &&
      link.state === 'member' && link.welcome === admission
    current.stage = 'adding'
    this.emit('changed')
    try {
      const owner = book.issuers()[0]
      const pairedBy = shareAccess && this.options.cloudflareOnly ? identity.device : undefined
      const welcome = manages
        ? await this.enrollDevice(candidate, stillAdding, pairedBy)
        : this.checkedPairWelcome(candidate, owner, await this.pairingApproval.request(current.room, () =>
          this.send(owner.device, { kind: 'pair-approval', room: current.room, candidate })))
      if (!stillAdding()) return
      if (!welcome) throw new Error('The managing computer could not verify this device. Try a new invitation.')
      if (manages && allowControl) {
        try {
          if (this.canConfigureDeviceAccess('chat', candidate.kind)) await this.setChatAccess(candidate.device, true)
          if (!stillAdding()) return
          await this.setControlAccess(candidate.device, true)
        } catch {
          current.message = `Togle couldn’t save remote control for ${candidate.name}. Review its permissions in Devices.`
        }
      }
      if (!stillAdding()) return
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

  private enrollDevice(candidate: Candidate, current: () => boolean, pairedBy?: string, room?: string): Promise<Welcome> {
    const { identity, book, link } = this
    return this.changeMembership(async () => {
      if (!identity || !link || !book?.manages(identity.device) || !current()) throw new Error('The invitation closed.')
      if (room && book.wasRemoved(candidate.device)) throw new Error('Approve this previously removed device on your managing computer.')
      await link.request({ t: 'enroll', device: candidate.device, sign: candidate.sign, agree: candidate.agree, kind: candidate.kind,
        ...(room ? { room, approvedBy: pairedBy } : {}) })
      if (!current()) throw new Error('The invitation closed.')
      const previous = book.get(candidate.device)
      const parent = previous ? previous.pairedBy : pairedBy
      const pass = issuePass(identity, {
        device: candidate.device, sign: candidate.sign, agree: candidate.agree, name: candidate.name, role: candidate.kind,
        ...(candidate.presence ? { presence: candidate.presence } : {}), ...(candidate.kind === 'phone' ? { starts: false } : {}),
        ...(parent ? { pairedBy: parent } : {})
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
    if (!this.options.cloudflareOnly || !identity || !book?.manages(identity.device) || !isCloudflareInvite(note.room) || !isCandidate(note.candidate)) return
    const admission = link?.welcome
    const current = () => this.book === book && this.link === link && link?.welcome === admission &&
      this.connectedDevice(peer.device, peer.role) && !this.accountPaused() && !this.legacyBinding
    let welcome: Welcome
    try {
      welcome = await this.enrollDevice(note.candidate, current, peer.device, note.room)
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
      const branch = new Set([device])
      for (const parent of branch) for (const pass of book.list()) {
        if (pass.pairedBy === parent && pass.device !== identity.device) branch.add(pass.device)
      }
      try {
        for (const member of [...branch].reverse()) {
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

  setUsageAccess(device: string, on: boolean): Promise<void> {
    return this.saveDeviceAccess('usage', { device, on })
  }

  private async loadDeviceAccess(legacy: boolean): Promise<void> {
    const book = this.book
    const owner = this.managingDesktop()
    if (!book || !owner) return
    await Promise.all(DEVICE_ACCESS_KINDS.map(async kind => {
      if (kind === 'chat' && !this.options.phoneMessages) return
      const file = DEVICE_ACCESS_FILES[kind]
      const saved = await this.options.store.read<DeviceAccess>(file).catch(() => undefined)
      if (saved && saved.owner === owner && (saved.scope ?? null) === this.deviceAccessScope &&
        Array.isArray(saved.devices) && saved.devices.every(isDeviceId) &&
        (saved.blocked === undefined || (Array.isArray(saved.blocked) && saved.blocked.every(isDeviceId)))) {
        this.deviceAccess[kind] = saved
      } else if (legacy && saved === null && kind !== 'usage') {
        // Freeze the permissions inherited by the old roster before connecting to the relay.
        const devices = book.list()
          .filter(peer => peer.device !== this.identity?.device && this.canConfigureDeviceAccess(kind, peer.role))
          .map(peer => peer.device)
        const access = { owner, devices }
        await this.options.store.write(file, access).then(() => { this.deviceAccess[kind] = access }, () => undefined)
      }
    }))
  }

  private currentDeviceAccess(kind: DeviceAccessKind): DeviceAccess | undefined {
    const access = this.deviceAccess[kind]
    if (access && this.book?.manages(access.owner) && (access.scope ?? null) === this.deviceAccessScope) return access
  }

  private saveDeviceAccess(kind: DeviceAccessKind | DeviceAccessKind[], change?: { device: string; on: boolean },
    authorized?: () => boolean): Promise<void> {
    const kinds = typeof kind === 'string' ? [kind] : kind
    const book = this.book
    const update = this.savingDeviceAccess.then(async () => {
      const owner = this.managingDesktop()
      if (!owner || !book || book !== this.book) throw new Error('The device group changed. Open Devices and try again.')
      if (change) {
        if (!this.link) throw new Error('Wait for Devices to load before changing access.')
        const peer = book.trusted(change.device, this.now)
        if (!peer || peer.device === this.identity?.device || !kinds.every(kind => this.canConfigureDeviceAccess(kind, peer.role)) ||
          this.standing !== 'member' || this.accountPaused() || this.legacyBinding) throw new Error('Choose a paired desktop or phone.')
      }
      const previousChat = this.currentDeviceAccess('chat')
      const changed = new Set<DeviceAccessKind>()
      try {
        for (const kind of kinds) {
          if (authorized && !authorized()) throw new Error(HOST_PHONE_ACCESS_UNAVAILABLE)
          const saved = this.currentDeviceAccess(kind)
          if (!change && !saved) continue
          const devices = new Set(saved?.devices.filter(device => book.get(device)))
          const blocked = new Set(saved?.blocked?.filter(device => book.get(device)))
          if (change?.on) {
            devices.add(change.device)
            blocked.delete(change.device)
          } else if (change) {
            devices.delete(change.device)
            if (kind !== 'usage' && book.get(change.device)?.pairedBy) blocked.add(change.device)
          }
          const access: DeviceAccess = { owner, devices: [...devices], ...(blocked.size ? { blocked: [...blocked] } : {}),
            ...(this.deviceAccessScope ? { scope: this.deviceAccessScope } : {}) }
          await this.options.store.write(DEVICE_ACCESS_FILES[kind], access)
          if (book !== this.book) throw new Error('The device group changed. Open Devices and try again.')
          this.deviceAccess[kind] = access
          changed.add(kind)
          if (kind === 'control') this.terminalHost.check()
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

  private async pruneDeviceAccess(): Promise<void> {
    for (const kind of DEVICE_ACCESS_KINDS) {
      const access = this.currentDeviceAccess(kind)
      if (access && [...access.devices, ...(access.blocked ?? [])].some(device => this.book?.wasRemoved(device))) {
        await this.saveDeviceAccess(kind).catch(() => undefined)
      }
    }
  }

  async setTerminalAccess(device: string | undefined, on: boolean): Promise<void> {
    const target = device ?? this.managingDesktop()
    if (!this.options.tasks?.terminal || !target || !isDeviceId(target) || target === this.identity?.device)
      throw new Error('Choose a paired desktop.')
    if (on && (this.standing !== 'member' || this.book?.trusted(target, this.now)?.role !== 'computer')) throw new Error('Choose a paired desktop.')
    if (on && (!this.canActFrom(target) || !this.sharingFolder())) throw new Error('Share a folder and enable remote control for this desktop first.')
    await this.saveSharingSettings({ terminalAccess: { device: target, on } })
  }

  async setSharedFolder(folder: string | null, options: {
    includeSubfolders?: boolean
    includeTerminal?: boolean
    includeTerminalHistory?: boolean
    actOnThis?: boolean
    managingControl?: string
    managingTerminal?: { device: string; on: boolean }
  } = {}): Promise<void> {
    if (!this.options.hostedBeta || (folder !== null && !path.isAbsolute(folder))) throw new Error('Choose a local folder to share.')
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
      if (this.canConfigureDeviceAccess('chat', 'computer') && !this.currentDeviceAccess('chat')) await this.setChatAccess(managingControl, true)
      if (book !== this.book) throw new Error('The managing desktop changed. Run setup again to confirm remote control.')
      await this.setControlAccess(managingControl, true)
    }
  }

  /** Explicitly share a project's recent conversations, including sessions started in a terminal. */
  async shareRecentSessions(folder: string, useCurrent = false): Promise<void> {
    if (this.options.kind !== 'computer' || !this.options.hostedBeta || !path.isAbsolute(folder))
      throw new Error('Choose a local folder to share.')
    if (useCurrent) {
      await this.saveSharingSettings({ expectedFolder: folder, shareSubfolders: true, shareTerminalHistory: true })
    } else {
      await this.setSharedFolder(folder, { includeSubfolders: true, includeTerminalHistory: true })
    }
  }

  private saveSharingSettings(change: Omit<SharingSettings, 'sharedFolder'> & {
    sharedFolder?: string | null
    expectedFolder?: string
    terminalAccess?: { device: string; on: boolean; managingOnly?: true }
  }): Promise<void> {
    const book = this.book
    const scopedServer = this.options.hostedBeta && this.options.kind === 'server'
    const groupChanged = (): void => {
      if (scopedServer && book !== this.book) throw new Error('This server’s device group changed. Open setup again.')
      if (change.expectedFolder !== undefined && (book !== this.book || this.sharedFolder !== change.expectedFolder))
        throw new Error('The shared folder changed. Check it and try again.')
    }
    const save = this.savingSharing.then(async () => {
      groupChanged()
      const actOnThis = change.actOnThis ?? this.actOnThis
      const sharedFolder = change.sharedFolder === undefined ? this.sharedFolder : change.sharedFolder ?? undefined
      const shareSubfolders = change.shareSubfolders ?? this.shareSubfolders
      const shareTerminalSessions = change.shareTerminalSessions ?? this.shareTerminalSessions
      const shareTerminalHistory = (this.options.kind === 'computer' ? !!sharedFolder : shareTerminalSessions) &&
        (change.shareTerminalHistory ?? (sharedFolder === this.sharedFolder && this.shareTerminalHistory))
      const terminalHistoryScope = shareTerminalHistory ? this.deviceAccessScope : undefined
      const owner = this.managingDesktop()
      const terminalPeers = new Set(change.sharedFolder === null || this.terminalOwner !== owner
        ? [] : [...this.terminalPeers].filter(device => !this.book?.wasRemoved(device)))
      const access = change.terminalAccess
      if (access?.managingOnly && (this.options.kind !== 'server' || !this.options.tasks?.terminal || access.device !== owner))
        throw new Error('The managing desktop changed. Run setup again to confirm Terminal access.')
      if (access?.on) {
        if (!owner || book !== this.book || this.standing !== 'member' || this.book?.trusted(access.device, this.now)?.role !== 'computer' ||
          !actOnThis || !(this.options.hostedBeta ? sharedFolder : this.options.pilotFolder)) throw new Error('Remote terminal access is unavailable.')
        terminalPeers.add(access.device)
      } else if (access) terminalPeers.delete(access.device)
      if (scopedServer && (actOnThis || sharedFolder) && this.standing !== 'member') throw new Error('Approve this server on your managing computer first.')
      await this.options.store.write(FILES.settings, {
        actOnThis, sharedFolder,
        ...(shareSubfolders ? { shareSubfolders } : {}),
        ...(shareTerminalSessions ? { shareTerminalSessions } : {}),
        ...(shareTerminalHistory ? { shareTerminalHistory } : {}),
        ...(this.options.kind === 'computer' && terminalHistoryScope !== undefined ? { terminalHistoryScope } : {}),
        ...(terminalPeers.size ? { terminalPeers: [...terminalPeers], terminalOwner: owner } : {}),
        ...(this.sharingKey ? { sharingKey: this.sharingKey } : {})
      })
      groupChanged()
      this.actOnThis = actOnThis
      this.sharedFolder = sharedFolder
      this.shareSubfolders = shareSubfolders
      this.shareTerminalSessions = shareTerminalSessions
      this.terminalHistoryScope = terminalHistoryScope
      this.terminalPeers = terminalPeers
      this.terminalOwner = terminalPeers.size ? owner : undefined
      this.sharingRevision++
      this.terminalHost.check()
      this.tasksChanged()
      this.emit('changed')
    })
    this.savingSharing = save.catch(() => undefined)
    return save
  }

  /** Share the first change right away and combine changes that arrive between snapshots. */
  tasksChanged(): void {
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

  async sendFiles(device: string, act: Extract<RemoteAct, { what: 'send-message' }>, files: FileInput[]): Promise<PhoneDelivery | undefined> {
    const host = this.remote.get(device)
    if (this.options.kind !== 'computer' || !host?.attachments || host.canAct !== true || !host.tasks.some(task => task.key === act.task && task.canSend))
      throw new Error('This device isn’t accepting attachments for this session.')
    const offers = await this.uploadFiles(device, act.task, act.id, files)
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
    let failed = false
    const allowed = () => !failed && this.canReadSession(device, task) && this.remote.get(device)?.attachments === true
    if (!pictureId(picture) || !allowed()) return null
    const read = async (offset: number, largeChunks: boolean) => {
      const reply = await this.requestAttachmentChunk(device, { what: 'attachment-picture', task, picture, offset, binary: true,
        ...(largeChunks ? { largeChunks: true } : {}) }, allowed)
      const chunk = reply?.picture
      if (!allowed() || !chunk || !previewType(chunk.type) || !Number.isSafeInteger(chunk.size) ||
          chunk.size <= 0 || chunk.size > ATTACHMENT_BYTES || (chunk.largeChunks === true && (!largeChunks || !Buffer.isBuffer(chunk.data)))) return
      const chunkSize = chunk.largeChunks === true ? LARGE_ATTACHMENT_CHUNK : ATTACHMENT_CHUNK
      const bytes = attachmentChunkBytes(chunk.data)
      if (bytes?.length === Math.min(chunkSize, chunk.size - offset)) return { type: chunk.type, size: chunk.size, bytes, chunkSize }
    }
    const first = await read(0, true)
    if (!first) return null
    const { size, type, chunkSize } = first
    const largeChunks = chunkSize === LARGE_ATTACHMENT_CHUNK
    const count = Math.ceil(size / chunkSize)
    const parts = [first.bytes]
    let next = 1
    const receive = async (): Promise<void> => {
      while (!failed && next < count) {
        const index = next++
        const chunk = await read(index * chunkSize, largeChunks)
        if (!chunk || chunk.size !== size || chunk.type !== type || chunk.chunkSize !== chunkSize) { failed = true; return }
        parts[index] = chunk.bytes
      }
    }
    try {
      await Promise.all(Array.from({ length: Math.min(ATTACHMENT_REQUESTS_AT_ONCE, count - 1) }, receive))
    } catch (error) {
      failed = true
      throw error
    }
    return allowed() ? `data:${type};base64,${Buffer.concat(parts, size).toString('base64')}` : null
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
      const timeout = act.what === 'start-task' ? 150_000 : act.what === 'take-over' ? 60_000 : 15_000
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
    const token = cursor?.token && chatCursorToken(cursor) === cursor.token ? cursor.token : undefined
    const n = randomBytes(12).toString('base64url')
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => this.finishSessionRead(n), older ? 60_000 : 15_000)
      timer.unref?.()
      this.sessionReads.set(n, { device, task, older, since: cursor, received, resolve, reject, timer })
      void this.send(device, { kind: 'phone-read', n, at: this.now,
        query: { kind: 'session', task, view: 'chat', longReplies: true, ...(older ? { older } : {}),
          ...(cursor !== undefined ? { since: token ? null : cursor && { ...cursor, usageToken: undefined }, cursorToken: token ?? true } : {}),
          ...(cursor === null ? { livePreview: true } : {}),
          ...(cursor?.usageToken ? { usageToken: cursor.usageToken } : {}) } })
        .catch(() => this.finishSessionRead(n))
    })
  }

  private canReadSession(device: string, task: string): boolean {
    const role = this.book?.trusted(device, this.now)?.role
    if (this.options.kind !== 'computer' || (role !== 'computer' && role !== 'server') || !this.connectedDevice(device, role) ||
        !this.hasCurrentTaskReport(device)) return false
    const shared = this.remote.get(device)
    return shared?.desktopReports === true && shared.tasks.some(item => item.key === task && (item.mine || item.canRead === true))
  }

  followChat(token: string, device: string, task: string, recent?: unknown): boolean {
    const allowed = () => !!this.options.cloudflareOnly && !this.accountPaused() && !this.legacyBinding &&
      this.remote.get(device)?.chatFollow === true && this.canReadSession(device, task)
    const decode = (value: unknown, since?: ChatCursor | null) => decodeSessionReport(value, task, since)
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
    return !this.options.cloudflareOnly || this.receivedReports.has(device)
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
    if (decoded && (read.older ? decoded.history?.before === read.older.before && decoded.history.session === read.older.session &&
      decoded.history.recorded === read.older.recorded && decoded.history.earlier !== read.older.before : decoded.history?.before === undefined)) {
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
    this.terminalHost.check()
    for (const device of this.terminalStreams.keys())
      if (!this.terminalLink(device)) this.terminalStreams.delete(device)
    for (const [id, read] of this.terminalReads)
      if (!this.terminalLink(read.device)) this.finishTerminalRead(id)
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
      if ('review' in request) {
        const offered = attachmentId(request.review) ? host?.start?.reviewClaudeFolder
          : host?.tasks.some(task => task.handoff?.reviewClaudeFolder && task.handoff.token === request.review)
        if (!offered) throw new Error('This host cannot review this folder from Togle.')
      } else if (!host?.tasks.some(task => task.key === request.task && task.remoteTerminal === true)) {
        throw new Error('This device has not shared that terminal with you.')
      }
    }
    const id = randomBytes(16).toString('base64url')
    const outgoing: RemoteTerminalRequest = request.op === 'open' ? { ...request, screenCompression: true } : request
    const note: Note = { kind: 'terminal-request', id, request: outgoing, at: this.now }
    if (request.op === 'receipt') {
      if (this.terminalStreams.get(device) === request.lease) await this.send(device, note, 2_000)
      return
    }
    if (request.op === 'close') {
      if (this.terminalStreams.get(device) === request.lease) this.terminalStreams.delete(device)
      for (const [pendingId, read] of this.terminalReads)
        if (read.device === device && read.lease === request.lease) this.finishTerminalRead(pendingId)
      await this.send(device, note)
      return
    }
    if (this.terminalReads.size >= 8) throw new Error('Too many terminal requests are in progress.')
    const frame = await new Promise<RemoteTerminalFrame>((resolve, reject) => {
      const timer = setTimeout(() => this.finishTerminalRead(id), request.op === 'open' ? 22_000 : 6_000)
      timer.unref?.()
      this.terminalReads.set(id, { device, lease: request.op === 'open' ? undefined : request.lease, resolve, reject, timer })
      void this.send(device, note).catch(() => this.finishTerminalRead(id))
    })
    if (request.op === 'open' && frame.streaming) this.terminalStreams.set(device, frame.lease)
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

  private hasTerminalGrant(device: string): boolean {
    return this.standing === 'member' && !this.legacyBinding && !this.accountPaused() && this.canActFrom(device) && !!this.options.tasks?.terminal &&
      this.link?.welcome?.connection === 'on' &&
      this.terminalPeers.has(device) && this.terminalOwner === this.managingDesktop() &&
      this.book?.trusted(device, this.now)?.role === 'computer' && !!this.sharingFolder()
  }

  private canHostTerminal(device: string): boolean {
    return this.hasTerminalGrant(device) && this.connectedDevice(device, 'computer')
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
    if (!this.canHostTerminal(pass.device) || this.startToken(pass.device, root) !== token)
      throw new Error('The host’s shared project or Terminal access changed. Choose the device again.')
    try { if (realpathSync(root) === root) return } catch { /* Folder disappeared. */ }
    throw new Error('The shared project is unavailable. Check its folder on the host.')
  }

  private async changeGroupsFrom(pass: Pass, { token, change }: RemoteGroupAction): Promise<void> {
    const root = this.sharingFolder()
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
    const folder = this.sharingFolder()
    if (!folder || !tasks?.start || !tasks.status || !this.canHostTerminal(device)) return
    const token = this.startToken(device, folder)
    const status = await tasks.status().catch((): RunnerStatus[] => [])
    const agents = status.filter(agent => agent.installed && /^[\w.-]{1,100}$/.test(agent.runner))
      .slice(0, 40).map(({ runner, name }) => ({ runner, name: hideSecrets(name).slice(0, 120) }))
    if (agents.length && this.canHostTerminal(device) && this.startToken(device, folder) === token)
      return { token, folder: hideSecrets(path.basename(folder) || 'Shared project').slice(0, 180), agents, startReceipts: true,
        ...(this.shareSubfolders ? { browseFolders: true, createFolders: true } : {}),
        ...(tasks.reviewFolder && agents.some(agent => agent.runner === 'claude') ? { reviewClaudeFolder: true } : {}) }
  }

  private async foldersFrom(pass: Pass, act: RemoteFolderRead): Promise<RemoteFolders> {
    const root = this.sharingFolder()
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
    const root = this.sharingFolder()
    if (!root || !attachmentId(act.id)) throw new Error('This task start is unavailable.')
    this.groupAccess(pass, root, act.token)
    const receipt = await this.startReceipts.find(`${pass.device}:${act.id}`)
    this.groupAccess(pass, root, act.token)
    if (receipt?.scope === this.startReceiptScope(root)) return receipt.task
  }

  private rememberFolderReview(key: string, folder: string, checkAccess: () => void): void {
    const now = this.now
    for (const [id, review] of this.folderReviews) if (review.until <= now) this.folderReviews.delete(id)
    if (this.folderReviews.has(key) || this.folderReviews.size < 2_048) {
      this.folderReviews.set(key, { folder, checkAccess, until: now + ACT_FRESH_MS })
    }
  }

  private async startFrom(pass: Pass, act: RemoteStart): Promise<StartedTask> {
    const root = this.sharingFolder()
    const start = this.options.tasks?.start
    if (!root || !start || !this.canHostTerminal(pass.device)) throw new Error('This host has not granted Terminal access to your desktop.')
    const profile = this.options.attachmentFolder
    if (act.attachments !== undefined && (!profile || !fileOffers(act.attachments))) throw new Error('The task attachments are unavailable.')
    if (!attachmentId(act.id) || typeof act.runner !== 'string' || typeof act.text !== 'string' ||
      (!act.text.trim() && !act.attachments) || act.text.length > 4_000 || /[\x00-\x08\x0b\x0c\x0e-\x1f\x7f-\x9f]/.test(act.text))
      throw new Error('Choose an agent and enter a task of up to 4,000 characters.')
    if (act.group !== undefined && (typeof act.group !== 'string' || !/^[A-Za-z0-9_-]{43}$/.test(act.group))) throw new Error('Choose a group shared by the host.')
    if (act.folder !== undefined && !remoteFolderPath(act.folder)) throw new Error('Choose a folder shared by the host.')
    this.groupAccess(pass, root, act.token)
    const request = createHash('sha256').update(JSON.stringify([act.token, act.runner, act.text, act.group, act.folder, ...(act.attachments ? [act.attachments] : [])])).digest('base64url')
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
          view = await start({ folder, runner: act.runner, prompt: withFilePaths(act.text, paths), asks: true }, checkAccess)
        } catch (error) {
          if (act.runner === 'claude' && error instanceof Error && error.message === CLAUDE_FOLDER_TRUST_REQUIRED) {
            requiresReview = true
            this.rememberFolderReview(key, folder, checkAccess)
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

  private async terminalFrom(pass: Pass, { id, at, request }: Extract<Note, { kind: 'terminal-request' }>): Promise<void> {
    if (pass.role !== 'computer' || !terminalId(id) || !terminalRequest(request) || !Number.isFinite(at)) return
    const fresh = requestIsFresh(at, this.now, TERMINAL_REQUEST_MS)
    if (request.op === 'close') {
      if (fresh) this.terminalHost.release(pass.device, request.lease)
      return
    }
    if (request.op === 'receipt') {
      if (fresh && this.canHostTerminal(pass.device)) this.terminalHost.receipt(pass.device, request.lease, request.from)
      return
    }
    const respond = (data: { frame?: RemoteTerminalFrame; error?: string }) =>
      this.send(pass.device, { kind: 'terminal-response', id, ...data }).catch(() => undefined)
    try {
      if (!fresh) {
        if (request.op === 'open' && this.seen.has(`${pass.device}:terminal:${id}`)) return
        throw new Error(REQUEST_TIME_ERROR)
      }
      if (!this.deviceAllowed('control', pass.device)) throw new Error(VIEW_ONLY)
      if (!this.canHostTerminal(pass.device)) throw new Error('This host has not allowed terminal access for your desktop.')
      const sendOutput = (frame: RemoteTerminalFrame) => this.send(pass.device, { kind: 'terminal-output', frame })
      if (request.op === 'watch' || request.op === 'keep') {
        const frame = request.op === 'watch'
          ? this.terminalHost.watch(pass.device, request.lease, request.from, sendOutput)
          : this.terminalHost.keep(pass.device, request.lease, request.from, request.queued === true)
        await respond({ frame })
        return
      }
      if (request.op === 'read' || request.op === 'sync') {
        const frame = request.op === 'read' ? this.terminalHost.read(pass.device, request)
          : await this.terminalHost.sync(pass.device, request, request.watch ? sendOutput : undefined)
        await respond({ frame })
        return
      }
      const revision = this.sharingRevision
      const link = this.link!
      const welcome = link.welcome
      const sameConnection = () => this.link === link && link.welcome === welcome
      const canOpen = () => sameConnection() && revision === this.sharingRevision && this.canHostTerminal(pass.device)
      const key = `${pass.device}:terminal:${id}`
      const previous = this.seen.get(key)
      if (previous !== undefined && previous >= this.now) throw new Error('Open the terminal again.')
      const receipt = this.rememberAction(key, at + TERMINAL_REQUEST_MS)
      const online = link.confirmPeerOnline(pass.device, 'computer')
      if (!await receipt) throw new Error('Open the terminal again.')
      if (!canOpen()) throw new Error('Terminal access ended on the host.')
      const frame = await this.terminalHost.open(pass.device, async () => {
        const verified = await online
        if (!requestIsFresh(at, this.now, TERMINAL_REQUEST_MS)) throw new Error(REQUEST_TIME_ERROR)
        if (!verified) throw new Error('Could not verify this desktop’s connection.')
        if (!canOpen()) throw new Error('Terminal access ended on the host.')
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
          return { terminal: await openReview(review.folder, review.checkAccess), allowed }
        }
        const task = (await this.localTasks()).find(item => item.key === request.task && item.mine && (item.screen || item.terminal))
        if (!task) throw new Error('This session has no terminal shared with your desktop.')
        const root = this.sharingFolder()!
        const [workspace, folder] = await Promise.all([realpath(root), realpath(task.folder)])
        if (workspace !== path.resolve(root) || !withinFolder(workspace, folder)) throw new Error('This terminal is outside the shared folder.')
        const allowed = () => {
          if (revision !== this.sharingRevision || !this.canHostTerminal(pass.device)) return false
          try { return realpathSync(root) === workspace && realpathSync(task.folder) === folder } catch { return false }
        }
        if (!sameConnection() || !allowed()) throw new Error('Terminal access ended on the host.')
        const terminal = await this.options.tasks!.terminal!(task.key, task.folder, request.size)
        return { terminal, allowed, sized: request.size !== undefined }
      }, request.cursor, request.resume, request.outputReceipts === true, request.screenCompression === true)
      if (!canOpen()) {
        this.terminalHost.release(pass.device, frame.lease)
        throw new Error('Terminal access ended on the host.')
      }
      if (request.resume === undefined) {
        this.recordActivity(pass, 'review' in request ? 'Opened remote Terminal for folder review' : 'Opened remote Terminal')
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
      // Pairing rooms are tied to the socket that opened them.
      if (link.state === 'connecting' && this.code && this.standing !== 'member') this.codeEnded()
      if (link.state !== 'member') {
        this.pairingApproval.cancel()
        this.stopCloudflare()
        this.online.clear()
        this.deviceSessions?.disconnect()
        this.taskDelivery.suspend()
        this.resetTaskPeers(link.state === 'connecting')
        if (this.invite) {
          this.invite = undefined
          this.adding = undefined
        } else if (this.adding && ['joining', 'confirm', 'adding'].includes(this.adding.stage)) {
          this.adding.stage = 'failed'
          this.adding.message = 'The connection was interrupted. Open the current setup link from the other device.'
        }
      }
      this.checkRemoteRequests()
      this.emit('changed')
    })
    link.on('welcome', (welcome) => void this.welcomed(welcome.member, !!welcome.first, !!welcome.group, welcome.online, welcome.owner))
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
    link.on('forgotten', () => { if (!this.options.cloudflareOnly) this.letGo() })
    link.on('room-peer', (room) => {
      if (this.code?.room === room) { this.code.joined = true; this.emit('changed') }
      const current = this.adding
      if (!this.invite || this.invite.joined || current?.room !== room || !current.adding) return
      this.invite = { ...this.invite, joined: true }
      link.say({ t: 'room-say', room, data: current.adding.open() })
      this.emit('changed')
    })
    link.on('room-say', (room, data) => this.roomSaid(room, data))
    link.on('room-closed', (room, reason) => {
      if (this.code?.room === room) return this.codeEnded(reason === 'expired' ? undefined : 'That code was used or closed. Here is a new one.')
      if (this.adding?.room === room && this.adding.stage !== 'added' && this.adding.stage !== 'failed') {
        this.pairingApproval.cancel()
        this.invite = undefined
        this.adding.stage = 'failed'
        this.adding.message = reason === 'expired' ? 'The code ran out of time. Show a new one on the other device.' : 'The other device closed its code.'
        this.emit('changed')
      }
    })
  }

  private async welcomed(member: boolean, first: boolean, group: boolean, online: string[], owner?: string): Promise<void> {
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
    if (member && mayStart && (first || !this.code)) {
      // This computer signed in and started the person's devices (or started them again).
      this.boundAccount = this.options.account?.who()?.user
      this.book = Book.start(identity, this.options.name().slice(0, 60) || 'Computer', undefined, this.now)
      this.deviceAccessScope = randomBytes(16).toString('hex')
      this.standing = 'member'
      this.problem = undefined
      this.remote.clear()
      await this.saveBook()
    } else if (member && this.code && !this.code.joining.finished) {
      // Added a moment ago: the welcome with the book is on its way through the room.
    } else if (member && !this.book?.get(identity.device)) {
      this.problem = 'This device lost its list. Remove it from the computer that manages your devices, then pair it again.'
    } else if (!member && this.standing === 'member' && !this.code) {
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
    this.connectCloudflare()
    if (member && this.standing === 'member' && this.link?.welcome?.connection === 'on') {
      this.pinSavedRecoveryKey()
      if (this.options.cloudflareOnly && this.link.welcome.restoreRoster === true) void this.restoreRoster(this.link).catch(() => undefined)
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
    if (this.code?.room === room) {
      const outcome = this.code.joining.receive(data)
      if (outcome.say) this.link?.say({ t: 'room-say', room, data: outcome.say })
      if (outcome.failed) {
        this.link?.say({ t: 'room-close', room })
        return this.codeEnded(outcome.failed)
      }
      if (outcome.result) void this.joined(room, outcome.result)
      return
    }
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
      if (current.expected && outcome.result.kind !== current.expected) {
        current.stage = 'failed'
        current.message = 'Open the setup link shown by the Linux computer you want to add.'
        this.link?.say({ t: 'room-say', room, data: current.adding.refuse() })
        this.link?.say({ t: 'room-close', room })
      } else {
        current.candidate = outcome.result
        current.alreadyPaired = this.book?.get(outcome.result.device) !== undefined
        current.stage = 'confirm'
      }
    }
    this.emit('changed')
  }

  /** This device was added: its book starts from the computer that added it. */
  private async joined(room: string, welcome: Welcome): Promise<void> {
    const book = Book.joined(this.identity!.device, welcome.adder, welcome.book, this.now)
    this.codeWanted = false
    this.code = undefined
    this.link?.say({ t: 'room-close', room })
    if (!book) {
      this.problem = 'The computer’s answer didn’t hold. Show a new code and try again.'
      this.emit('changed')
      return
    }
    if (this.link?.welcome?.owner !== welcome.adder.device) {
      this.problem = 'The pairing computer could not be verified. Show a new code.'
      this.emit('changed')
      return
    }
    this.boundAccount = this.options.account?.who()?.user
    if (this.options.hostedBeta && this.options.kind === 'server') {
      this.resetServerSharing()
      // A new approval needs a new grant, even when the same computer adds the server again.
      this.sharingKey = randomBytes(16).toString('base64url')
    }
    this.book = book
    this.deviceAccessScope = randomBytes(16).toString('hex')
    this.standing = 'member'
    this.problem = undefined
    try {
      await this.saveBook()
    } catch {
      if (this.book !== book) return
      this.letGo()
      this.problem = 'Togle could not save this connection. Remove the device on your managing computer and try again.'
      this.emit('changed')
      return
    }
    if (this.book !== book) return
    for (const device of this.online) if (this.book.trusted(device, this.now)) void this.greet(device)
    this.tasksChanged()
    this.emit('changed')
  }

  // ---- Between devices --------------------------------------------------------------------------------------------------

  private keyFor(pass: Pass): Buffer {
    let key = this.keys.get(pass.device)
    if (!key) { key = pairKey(this.identity!, pass); this.keys.set(pass.device, key) }
    return key
  }

  private cloudflareClaim(): { owner: Pass; credential: RelayPass } | undefined {
    const { identity, book } = this
    if (!identity || !book || this.standing !== 'member' || this.accountPaused() ||
        this.link?.state !== 'member' || this.link.welcome?.connection !== 'on') return
    const owner = book.issuers()[0]
    const me = book.trusted(identity.device, this.now)
    if (!owner || !me || this.link.welcome.owner !== owner.device) return
    if (this.options.kind === 'computer' && book.manages(identity.device) && this.boundAccount) {
      return { owner, credential: issueRelayPass(identity, this.boundAccount, me) }
    }
    if (this.options.kind === 'server') {
      const credential = acceptRelayPass(this.relayPass, owner, me, this.now)
      if (credential) return { owner, credential }
    }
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
    return !!this.options.cloudflareOnly && this.standing === 'member' && !!this.identity &&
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
      throw new Error('Ask the managing computer for an invitation to continue on Cloudflare.')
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

  private connectCloudflare(): void {
    if (this.options.cloudflareOnly) return
    const relay = this.options.cloudflareRelay
    const identity = this.identity
    if (!relay || !identity) return
    if (!this.cloudflareClaim()) return this.stopCloudflare()
    if (this.cloudflare) return
    const fast = new CourierLink({
      url: relay, identity, kind: this.options.kind, open: this.options.open,
      delays: this.options.delays ?? [500, 1_000, 2_000, 5_000, 15_000],
      timing: this.options.timing,
      admission: async signal => {
        const claim = this.cloudflareClaim()
        if (!claim) throw new Error('The device group has no Cloudflare admission.')
        const { owner, credential } = claim
        const access = this.options.kind === 'server' ? identity : await this.options.account?.token()
        if (!access || signal.aborted || (typeof access === 'string' && this.options.account?.who()?.user !== credential.account)) {
          throw new Error('The device group could not authenticate to Cloudflare.')
        }
        return requestCloudflareAdmission(relay, owner, credential, access, signal)
      }
    })
    this.cloudflare = fast
    fast.on('state', state => { if (state !== 'member') this.cloudflareOnline.clear() })
    fast.on('welcome', welcome => {
      if (!welcome.member || welcome.owner !== this.book?.issuers()[0]?.device || welcome.connection !== 'on') return this.stopCloudflare()
      this.cloudflareOnline.clear()
      for (const device of welcome.online) this.cloudflareOnline.add(device)
    })
    fast.on('online', (device, online) => {
      if (online) this.cloudflareOnline.add(device)
      else this.cloudflareOnline.delete(device)
    })
    fast.on('box', (box, _at, receivedAt) => {
      if (fast.state === 'member' && this.canUseCloudflare(box.from)) void this.received(box, receivedAt).catch(() => undefined)
    })
    fast.start()
  }

  private stopCloudflare(): void {
    this.cloudflare?.stop()
    this.cloudflare = undefined
    this.cloudflareOnline.clear()
  }

  private canUseCloudflare(device: string): boolean {
    if (!this.online.has(device)) return false
    const role = this.book?.trusted(device, this.now)?.role
    return this.options.kind === 'server' ? role === 'computer' && this.book?.manages(device) === true : role === 'server'
  }

  private bookNote(member: Pass): Extract<Note, { kind: 'book' }> {
    const relayPass = (this.options.cloudflareOnly || (this.options.cloudflareRelay && member.role === 'server')) && this.identity && this.boundAccount &&
      this.book?.manages(this.identity.device) ? issueRelayPass(this.identity, this.boundAccount, member) : undefined
    return { kind: 'book', book: this.book!.for(member), ...(relayPass ? { relayPass } : {}),
      ...(this.deviceSessions ? { noise: 1 } : {}),
      ...(this.options.cloudflareOnly ? { ...TASK_DELIVERY_FEATURES, actionReceiptResume: true } : {}),
      ...(this.options.kind === 'computer' && member.role !== 'phone' ? TASK_SYNC_FEATURES : {}) }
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
    const transmit = (box: Box) => this.sendBox(device, box, keep, timeout)
    if (taskDelivery && this.options.cloudflareOnly && isTaskDeliveryNote(note)) {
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

  private async sendBox(device: string, box: Box, keep: boolean, timeout?: number): Promise<void> {
    if (this.link?.state !== 'member' || this.link.welcome?.connection !== 'on')
      throw new Error('Remote access to this device is unavailable.')
    if (!keep && this.cloudflare?.state === 'member' && this.cloudflareOnline.has(device) && this.canUseCloudflare(device)) {
      try {
        await this.cloudflare.request({ t: 'send', box }, timeout)
        return
      } catch (error) {
        // Only retry when the relay confirms that it could not deliver the message.
        if (!(error instanceof CourierError && error.fromRelay && error.code === 'later')) throw error
      }
    }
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
      if (this.options.cloudflareOnly) {
        // Task sync can begin before the relay acknowledges the book.
        await Promise.allSettled([
          book,
          pass.role !== 'server' && this.options.tasks ? this.greetTasks(pass, justConnected) : undefined,
          this.options.kind !== 'server' && pass.role !== 'phone' ? this.wantTasks(device, { greeting: true }) : undefined
        ])
        return
      }
      await book
      if (pass.role !== 'server' && this.options.tasks) await this.sendTasks(pass)
      if (this.options.kind !== 'server') await this.wantTasks(device)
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
    const peer = this.taskPeers.get(device)
    clearTimeout(peer?.recovery?.timer)
    clearTimeout(peer?.awaitingReport?.timer)
    clearTimeout(peer?.waitingForResume)
    if (!reconnecting || !this.options.cloudflareOnly) this.retainedTaskReports.delete(device)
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
      const checks = computer && this.options.cloudflareOnly && !this.receivedReports.has(device) ? this.outbox.receiptChecks(device) : []
      return this.send(device, {
        kind: 'want', at: this.now, ...(computer ? TASK_SYNC_FEATURES : {}),
        ...(computer && greeting ? { greeting: true } : {}), ...(base === undefined ? {} : { base }), ...(resume ? { resume } : {}),
        ...(checks.length ? { replyChecks: checks } : {})
      }, this.options.cloudflareOnly ? TASK_REPORT_WAIT_MS : undefined)
    }
    if (computer && greeting && this.options.cloudflareOnly && pass && pass.role !== 'phone' &&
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
    const read = peer.sending && updated ? () => this.localTasks() : updated
    const publish = () => this.publishTasks(pass, peer, read, revision, deltaFrom, resume, replyChecks)
    const sending = peer.sending ? peer.sending.catch(() => undefined).then(publish) : publish()
    peer.sending = sending
    return sending.finally(() => {
      if (peer.sending !== sending) return
      peer.sending = undefined
      if (peer.updatePending && this.taskPeers.get(pass.device) === peer) this.shareTasks()
    })
  }

  private async publishTasks(pass: Pass, peer: TaskPeer, updated: (() => Promise<TaskView[]>) | undefined, revision: number,
    deltaFrom?: true | number, resume?: TaskResumeRequest, replyChecks?: ReplyReceiptCheck[]): Promise<void> {
    const canAct = this.canActFrom(pass.device)
    const current = () => revision === this.sharingRevision && this.taskPeers.get(pass.device) === peer && canAct === this.canActFrom(pass.device)
    if (!current()) return
    const phone = pass.role === 'phone'
    const choices = canAct && this.pilotChoicesOn()
    const canView = this.canViewSessionsFrom(pass)
    const reports = phone && canView && this.canShareReports('phone')
    const desktopReports = pass.role === 'computer' && canView && this.canShareReports('computer')
    const desktopChat = canAct && desktopReports && this.acceptsChat('computer', 'send-message') && this.phoneChatOn()
    const receiptLookup = replyChecks ? this.matchReplyReceipts(pass, replyChecks).catch(() => []) : undefined
    const list = !canView || (phone && !choices && !reports) ? [] : await (updated ? updated() : this.localTasks())
    if (!current() || canView !== this.canViewSessionsFrom(pass)) return
    const terminalAllowed = pass.role === 'computer' && this.canHostTerminal(pass.device)
    const controls = terminalAllowed ? { device: pass.device, revision, approve: !!this.options.tasks?.approve, yolo: !!this.options.tasks?.setYolo } : undefined
    const chatRole = this.deviceAccessRole('chat', pass.device)
    const chatAllowed = chatRole !== undefined
    const phoneControls = pass.role === 'computer' && this.phoneTaskControls(pass)
    const allowAttachments = desktopReports && !!this.options.attachmentFolder && chatRole !== 'phone'
    const tasks = reports ? sharePhoneSummaries(this.shareTerminalSessions || this.shareTerminalHistory ? recentTasks(list, this.now) : this.reportTasks(list), choices, canAct && this.phoneChatOn() && chatAllowed)
      : phone ? sharePhoneTasks(list) : shareTasks(list, this.now, choices, desktopChat && chatAllowed, controls)
    const terminalHandoff = desktopChat && this.shareTerminalSessions && (terminalAllowed || this.book?.manages(pass.device))
      ? this.options.tasks?.terminalHandoff : undefined
    const localByKey = terminalHandoff ? new Map(list.map(task => [task.key, task])) : undefined
    const terminals = terminalAllowed
      ? new Set(list.filter(task => task.mine && (task.terminal ||
        (task.screen && canOpenRemoteTaskScreen(task.runner, task.state, task.setup)))).map(task => task.key))
      : undefined
    for (const task of tasks) {
      if (task.mine) {
        if (phoneControls) {
          task.canRefuse = false
          task.canEndCommands = false
          task.canStop = desktopChat && chatAllowed
        }
        if (terminals?.has(task.key)) task.remoteTerminal = true
        continue
      }
      if (this.shareTerminalHistory && (reports || desktopReports)) task.canRead = true
      const local = localByKey?.get(task.key)
      const offer = local && terminalHandoff?.offer(local)
      if (offer?.needsTerminal && !terminalAllowed) continue
      if (offer) task.handoff = offer.kind === 'saved' && offer.token && local?.runner === 'claude' &&
        terminalAllowed && this.options.tasks?.reviewFolder ? { ...offer, reviewClaudeFolder: true } : offer
      if (offer?.kind === 'terminal' && offer.token && !offer.interrupts) task.takeOverToken = offer.token
    }
    const start = terminalAllowed ? await this.startOffer(pass.device) : undefined
    const receipts = receiptLookup && await receiptLookup
    if (!current() || canView !== this.canViewSessionsFrom(pass) || chatRole !== this.deviceAccessRole('chat', pass.device) ||
        (pass.role === 'computer' && phoneControls !== this.phoneTaskControls(pass))) return
    const root = this.sharingFolder()
    const groups = root && pass.role === 'computer' && this.options.tasks?.groups
      ? this.groupList(recentTasks(list, this.now), root).map(row => row.group) : undefined
    const agentUsage = reports ? this.phoneUsageFor(pass) : desktopReports && this.desktopUsageFor(pass)
    const manager = this.managingDesktop()
    const canManagePhones = !!manager && this.mayManagePhoneAccess(manager)
    const phoneAccess = canManagePhones && pass.device === manager ? this.phoneAccessRoster() : undefined
    const managerIsHere = manager === this.identity?.device && this.canManageLocalPhoneAccess()
    const settings = { ...(reports ? { phoneReports: true, phoneChatChanges: true as const, canAct: choices } : phone ? {} : { canAct }),
      ...(this.options.cloudflareOnly && peer.chatFollow && (reports || desktopReports) ? { chatFollow: true as const } : {}),
      ...(reports || agentUsage ? { agentUsage } : {}),
      ...(phoneAccess ? { phoneAccess } : {}),
      ...(reports && (canManagePhones || managerIsHere) ? { phoneAccessViaManager: this.phoneAccessLevel(pass.device) } : {}),
      ...(allowAttachments ? { attachments: true } : {}),
      ...(terminalAllowed && this.options.attachmentFolder ? { fileActions: true } : {}),
      ...(desktopReports ? { desktopReports: true } : {}), ...(start ? { start } : {}), ...(groups ? { groups } : {}) }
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
    const confirmsReports = this.options.cloudflareOnly && this.taskDelivery.canConfirmReports(pass.device)
    // A missing receipt leaves the reader's current version unknown. Send a full list if it has not named a base.
    const previous = confirmsReports && (updated || deltaFrom === true) && !sent?.confirmed ? undefined : sent
    const previousReply = previous?.resumeReply
    const timeout = this.options.cloudflareOnly ? TASK_REPORT_WAIT_MS : undefined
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

  private pilotChoicesOn(): boolean {
    return this.options.kind !== 'phone' && this.options.phonePilot === true && this.actOnThis
      && path.isAbsolute(this.sharingFolder() ?? '')
  }

  private canShareReports(role: DeviceKind): boolean {
    return this.reportsEnabled(role) && path.isAbsolute(this.sharingFolder() ?? '')
  }

  private reportsEnabled(role: DeviceKind): boolean {
    const enabled = role === 'computer' ? this.options.desktopActivity === true
      : role === 'phone' && this.options.phonePilot === true && this.options.phoneActivity === true
    return enabled && this.options.kind !== 'phone' && !!this.options.tasks?.phone
  }

  private canConfigureDeviceAccess(kind: DeviceAccessKind, role: DeviceKind): boolean {
    if (kind === 'usage') return role === 'phone' && this.options.hostedBeta === true && this.reportsEnabled('phone')
    if (kind === 'control') return !!this.options.tasks && this.options.kind !== 'phone' &&
      (role === 'computer' || (role === 'phone' && this.options.phonePilot === true))
    return this.options.phoneMessages === true && this.reportsEnabled('phone') && !!this.options.tasks?.phoneMessage &&
      (role === 'phone' || (role === 'computer' && (this.options.kind === 'server' || this.options.hostedBeta === true) && this.reportsEnabled('computer')))
  }

  private canViewSessionsFrom(pass: Pass): boolean {
    if (pass.role === 'server') return false
    if (!this.options.cloudflareOnly || !pass.pairedBy) return true
    const book = this.book
    if (!book?.trusted(pass.device, this.now)) return false
    const control = this.currentDeviceAccess('control')
    const chat = this.currentDeviceAccess('chat')
    for (let peer = book.get(pass.device); peer; peer = peer.pairedBy ? book.get(peer.pairedBy) : undefined) {
      if (peer.device === this.identity?.device ||
          control?.devices.includes(peer.device) || chat?.devices.includes(peer.device)) return true
      if (peer.role === 'server' || (peer.device !== pass.device && peer.role === 'phone' && !this.canShareReports('phone'))) return false
    }
    return true
  }

  private deviceAllowed(kind: DeviceAccessKind, device: string): boolean {
    return this.deviceAccessRole(kind, device) !== undefined
  }

  private deviceAccessRole(kind: DeviceAccessKind, device: string): DeviceKind | undefined {
    const access = this.currentDeviceAccess(kind)
    const book = this.book
    const member = book?.get(device)
    if (access?.devices.includes(device)) return member?.role
    if (kind === 'usage' || !this.options.cloudflareOnly || !member?.pairedBy || !book?.trusted(device, this.now)) return
    let role = member.role
    for (let peer: Pass | undefined = member; peer; peer = peer.pairedBy ? book.get(peer.pairedBy) : undefined) {
      if (peer.device === this.identity?.device) return role
      if (!this.canConfigureDeviceAccess(kind, peer.role) || access?.blocked?.includes(peer.device)) return
      if (peer.role === 'phone') role = 'phone'
      if (access?.devices.includes(peer.device)) return role
    }
  }

  private phoneTaskControls(pass: Pass): boolean {
    return pass.role === 'phone' || (this.deviceAccessRole('control', pass.device) === 'phone' && !this.hasTerminalGrant(pass.device))
  }

  private canActFrom(device: string): boolean {
    return this.actOnThis && this.deviceAllowed('control', device)
  }

  private phoneChatOn(): boolean {
    return this.options.phoneMessages === true && this.canShareReports('phone') && this.pilotChoicesOn() && !!this.options.tasks?.phoneMessage
  }

  private acceptsChat(role: DeviceKind, what: RemoteAct['what']): boolean {
    return role === 'phone' || (role === 'computer' && what === 'send-message' &&
      (this.options.kind === 'server' || this.options.hostedBeta === true) && this.canShareReports('computer'))
  }

  private desktopUsageFor(pass: Pass): boolean {
    return pass.role === 'computer' && this.options.hostedBeta === true && this.book?.manages(pass.device) === true &&
      !!this.options.tasks?.status
  }

  private phoneUsageFor(pass: Pass): boolean {
    return pass.role === 'phone' && ((!pass.pairedBy && this.options.accountUsage === true) || this.deviceAllowed('usage', pass.device))
  }

  private reportTasks(tasks: TaskView[]): TaskView[] {
    return recentTasks(tasks.filter(task => task.mine), this.now)
  }

  private sharingFolder(): string | undefined {
    return this.options.hostedBeta ? this.sharedFolder : this.options.pilotFolder
  }

  private get shareTerminalHistory(): boolean {
    return this.terminalHistoryScope !== undefined &&
      (this.options.kind === 'server' || this.terminalHistoryScope === this.deviceAccessScope)
  }

  private async localTasks(view?: 'managed'): Promise<TaskView[]> {
    const folder = this.sharingFolder()
    const server = this.options.kind === 'server'
    if ((this.options.hostedBeta || server) && !folder) return []
    const tasks = await this.options.tasks!.list(view)
    if ((!server && !this.options.phonePilot && !this.options.desktopActivity) || folder === undefined) return tasks
    if (!path.isAbsolute(folder)) return []
    const workspace = path.resolve(folder)
    const eligible = tasks.filter(task => (!server || task.mine || this.shareTerminalSessions) && path.isAbsolute(task.folder))
    const inFolder = this.shareSubfolders ? eligible : eligible.filter(task => path.relative(workspace, task.folder) === '')
    const scoped = this.shareSubfolders || (!server && this.shareTerminalHistory)
      ? await tasksWithinFolder(workspace, inFolder) : inFolder
    // Terminal sessions contribute their title and status without output or pending requests.
    return server && this.shareTerminalSessions
      ? scoped.map(task => task.mine ? task : { ...task, line: '', pending: [], commandsRunning: false })
      : scoped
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
    const read = () => list ??= this.localTasks()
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
      note = plain ? readReachNote(plain) : openReachNote(this.keyFor(pass), box)
    } catch { return }
    if (!note || typeof note !== 'object' || (!trusted && note.kind !== 'book')) return
    if (isSessionNote(note)) {
      if (trusted && this.deviceSessions) await this.deviceSessions.receive(pass.device, note, protectedBySession)
      return
    }
    if (this.deviceSessions && !protectedBySession && note.kind !== 'book') return
    if (note.kind === 'task-delivery-ack') {
      if (this.options.cloudflareOnly) this.taskDelivery.confirm(pass.device, note.delivery, note.appliedAt)
      return
    }
    if (isTaskDeliveryNote(note)) {
      if (!this.options.cloudflareOnly || note.delivery === undefined) return this.receiveTaskReport(pass, note)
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
        if (this.options.cloudflareOnly && book.manages(pass.device)) this.pairingApproval.receive(note)
        return
      case 'book': {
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
        if (member && this.options.cloudflareOnly && note.actionReceiptResume === true) this.receiptResumePeers.add(pass.device)
        else this.receiptResumePeers.delete(pass.device)
        if (member) this.deviceSessions?.observeBook(pass.device, note.noise === 1)
        if (this.options.cloudflareOnly && !this.deviceSessions && member && this.online.has(pass.device))
          this.taskDelivery.advertise(pass.device, note.taskDelivery === 2, note.taskReportAck === true)
        if (pass.role !== 'server' && this.options.tasks && member) {
          const peer = this.taskPeer(pass.device)
          peer.changeOptions = taskChangeOptions(note)
          peer.chatFollow = note.chatFollow === true ? true : undefined
        }
        const me = book.trusted(this.identity.device, this.now)
        const incoming = (this.options.cloudflareOnly || (this.options.cloudflareRelay && this.options.kind === 'server')) &&
          me && book.manages(pass.device) ? acceptRelayPass(note.relayPass, pass, me, this.now) : undefined
        const current = me && acceptRelayPass(this.relayPass, pass, me, this.now)
        if (!changed && (!incoming || incoming.pass === current?.pass)) return
        const onlineAdditions = newlyTrusted.filter(device => device !== this.identity?.device && this.online.has(device))
        const previousRelayPass = this.relayPass
        if (incoming) this.relayPass = incoming
        this.checkRemoteRequests()
        if ([...this.terminalPeers].some(device => this.book?.wasRemoved(device))) {
          await this.saveSharingSettings({}).catch(() => undefined)
        }
        await this.pruneDeviceAccess()
        try { await this.saveBook() }
        catch (error) {
          if (incoming && this.relayPass === incoming) this.relayPass = previousRelayPass
          throw error
        }
        this.connectCloudflare()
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
        peer.canResume = this.options.cloudflareOnly && note.taskResume === true ? true : undefined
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
        const replyChecks = this.options.cloudflareOnly && isReplyReceiptChecks(note.replyChecks) ? note.replyChecks : undefined
        try { await this.sendTasks(pass, { deltaFrom, resume, replyChecks }) } catch { /* The peer can request another full list. */ }
        finally { if (key) requests.delete(key) }
        return
      }
      case 'act':
        await this.actOn(pass, note)
        return
      case 'act-receipt':
        if (!this.legacyBinding && !this.accountPaused() && this.canActFrom(pass.device) && this.connectedDevice(pass.device, pass.role) &&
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
        if (this.terminalLink(pass.device) && terminalFrame(note.frame) && this.terminalStreams.get(pass.device) === note.frame.lease) {
          const output = expandTerminalFrame(note.frame)
          if (output) this.emit('terminalOutput', pass.device, output)
        }
        return
      }
      case 'acted': {
        const waiter = this.asked.get(note.n)
        if (!waiter || waiter.pass.device !== pass.device) return
        this.takeActionReply(note.n)
        if (note.ok) waiter.resolve({ delivery: note.delivery, startedTask: note.startedTask, folders: note.folders,
          createdFolder: note.createdFolder, picture: note.picture, paths: note.paths, attachmentTransfer: note.attachmentTransfer,
          attachmentBinary: note.attachmentBinary, largeAttachmentChunks: note.largeAttachmentChunks })
        else waiter.reject(new RemoteReplyRefused(note.message ?? 'It wasn’t done.'))
        return
      }
    }
  }

  private watchChat(pass: Pass, { id, at, query }: Extract<ChatFollowNote, { kind: 'follow-chat' }>): void {
    if (!this.options.cloudflareOnly || pass.role === 'server' || !isChatFollowId(id) || !isPhoneQuery(query) ||
      query.kind !== 'session' || query.view !== 'chat' || query.older || query.since === undefined || query.cursorToken !== true) return
    const revision = this.sharingRevision
    const welcome = this.link?.welcome
    const book = this.book
    const owner = this.managingDesktop()
    const { chat, control } = this.deviceAccess
    const phoneUsage = this.phoneUsageFor(pass)
    const allowed = () => this.book === book && this.link?.welcome === welcome && !this.accountPaused() && !this.legacyBinding &&
      revision === this.sharingRevision && this.deviceAccess.chat === chat && this.deviceAccess.control === control &&
      phoneUsage === this.phoneUsageFor(pass) && this.managingDesktop() === owner &&
      this.canViewSessionsFrom(pass) && this.canShareReports(pass.role) && this.connectedDevice(pass.device, pass.role)
    const fresh = requestIsFresh(at, this.now, ACT_FRESH_MS)
    if (!fresh || !allowed()) {
      void this.send(pass.device, { kind: 'chat-ended', id, ...(!fresh ? { error: 'request-time' as const } : {}) }).catch(() => undefined)
      return
    }
    this.chatHost.open(pass.device, id, query, allowed, (read, current) => this.readScopedReport(pass, read, revision, current))
  }

  private async reportTo(pass: Pass, { n, at, query }: Extract<Note, { kind: 'phone-read' }>): Promise<void> {
    const now = this.now
    if (!this.canViewSessionsFrom(pass) || !this.canShareReports(pass.role) || !this.connectedDevice(pass.device, pass.role) || !isPhoneQuery(query) ||
      typeof n !== 'string' || !n.length || n.length > 40 || !Number.isFinite(at)) return
    if (pass.role === 'computer' && (query.kind === 'usage' ? !this.desktopUsageFor(pass) : query.view !== 'chat')) return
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
    const desktopUsage = this.desktopUsageFor(pass)
    const phoneUsage = this.phoneUsageFor(pass)
    const connected = () => !this.legacyBinding && !this.accountPaused() && this.connectedDevice(pass.device, pass.role)
    const allowed = () => connected() && revision === this.sharingRevision && this.canViewSessionsFrom(pass) && this.canShareReports(pass.role) &&
      (!desktopUsage || this.desktopUsageFor(pass)) && phoneUsage === this.phoneUsageFor(pass) && this.now < expires
    const result = await this.readScopedReport(pass, query, revision, allowed)
    if (connected()) await this.send(pass.device, { kind: 'phone-report', n, report: allowed() ? result?.report : undefined })
  }

  private async readScopedReport(pass: Pass, query: PhoneQuery, revision: number, allowed: () => boolean,
    retry = true): ReturnType<typeof phoneReport> {
    const desktopUsage = this.desktopUsageFor(pass)
    if (!allowed()) return
    const accountUsage = desktopUsage || this.phoneUsageFor(pass)
    if (query.kind === 'usage' && !accountUsage) {
      if (pass.role === 'phone') return { report: { kind: 'usage', agents: [] } }
      return
    }
    const includeTerminalHistory = this.shareTerminalHistory && query.kind === 'session'
    const local = await this.localTasks(query.kind === 'session' && !includeTerminalHistory ? 'managed' : undefined).catch((): TaskView[] => [])
    if (!allowed()) return
    const tasks = includeTerminalHistory ? recentTasks(local, this.now) : this.reportTasks(local)
    const shareQueue = () => pass.role === 'phone' && this.options.phoneMessages === true &&
      this.deviceAllowed('control', pass.device) && this.deviceAllowed('chat', pass.device)
    const includeQueue = shareQueue()
    const installed = accountUsage && query.kind === 'usage' && this.options.tasks?.status
      ? (await this.options.tasks.status().catch(() => [])).filter(agent => agent.installed) : []
    const picture = query.kind === 'session' && pass.role === 'computer' && this.options.attachmentFolder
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
    if (!profile || pass.role !== 'computer' || !this.canViewSessionsFrom(pass) || !this.canShareReports(pass.role) || !this.connectedDevice(pass.device, pass.role) ||
        !pictureId(act.picture) || !Number.isSafeInteger(act.offset) || act.offset < 0 || act.offset >= ATTACHMENT_BYTES) return null
    const offered = this.sharedPictures.get(act.picture)
    if (!offered || offered.device !== pass.device || offered.task !== act.task || offered.revision !== this.sharingRevision || offered.expires <= this.now) return null
    let reading = this.pictureBytes.get(act.picture)
    if (!reading) {
      // This grant represents a message in a recently reported, scoped conversation. Check its task again before reading the file.
      const task = (await this.localTasks()).find(item => item.key === act.task && (item.mine || this.shareTerminalHistory))
      if (!task || offered.revision !== this.sharingRevision || !this.connectedDevice(pass.device, pass.role)) return null
      const source = offered.source
      reading = source.kind === 'file' ? readAttachmentPicture(source.value, profile) :
        (this.options.tasks?.phone?.picture?.(task.key, source.value) ?? Promise.resolve(null)).then(found => {
          if (!found || !previewType(found.type) || found.data.length > Math.ceil(ATTACHMENT_BYTES / 3) * 4) return null
          const bytes = Buffer.from(found.data, 'base64')
          return bytes.length && bytes.length <= ATTACHMENT_BYTES ? { type: found.type, bytes } : null
        })
      this.pictureBytes.set(act.picture, reading)
      while (this.pictureBytes.size > 3) this.pictureBytes.delete(this.pictureBytes.keys().next().value!)
    }
    const found = await reading.catch(() => null)
    if (!found || act.offset >= found.bytes.length || offered.revision !== this.sharingRevision || !this.connectedDevice(pass.device, pass.role)) return null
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
    if (act.attachments !== undefined && (!profile || pass.role !== 'computer' || this.deviceAccessRole('chat', pass.device) === 'phone' ||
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
        if (!this.deviceAllowed('control', pass.device)) throw new Error(VIEW_ONLY)
        if (!this.deviceAllowed('chat', pass.device)) throw new Error(CHAT_REPLIES_OFF)
        if (revision !== this.sharingRevision || this.legacyBinding || this.accountPaused() || !this.actOnThis ||
            !this.phoneChatOn() || !this.connectedDevice(pass.device, pass.role)) throw new Error('Remote access to this task is unavailable.')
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
        const delivery = await this.options.tasks!.phoneMessage!(act.task, words, act.quote).catch(async error => {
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
    const allowed = () => !this.accountPaused() && !this.legacyBinding && this.canActFrom(pass.device) &&
      this.deviceAllowed('chat', pass.device) && this.phoneChatOn() && this.acceptsChat(pass.role, 'send-message') &&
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
    if (!this.canActFrom(pass.device) || link?.state !== 'member') return false
    const key = `${pass.device}:${note.n}`
    const previous = this.seen.get(key)
    if (previous !== undefined && previous >= this.now) return false
    const receipt = this.rememberAction(key, at + ACT_FRESH_MS)
    const online = link.confirmPeerOnline(pass.device, pass.role)
    const confirmed = await receipt && await online
    if (!requestIsFresh(at, this.now, ACT_FRESH_MS)) throw new Error(REQUEST_TIME_ERROR)
    return confirmed && this.link === link && !this.legacyBinding && !this.accountPaused() && this.canActFrom(pass.device) && this.connectedDevice(pass.device, pass.role)
  }

  private recordActivity(pass: Pass, what: string): { record: ActedHere; saved: Promise<void> } {
    const record: ActedHere = { at: this.now, device: pass.device, name: pass.name, what }
    const entries = [record, ...this.acted].slice(0, 50)
    this.acted = entries
    const saved = this.savingActivity.then(() => this.options.store.write(FILES.acted, entries)).catch(() => undefined)
    this.savingActivity = saved
    return { record, saved }
  }

  private async actOn(pass: Pass, note: Extract<Note, { kind: 'act' }>): Promise<void> {
    const act = note.act
    const answer = (ok: boolean, message?: string, result?: ActResult): Promise<void> => {
      if (ok && !result && canRecoverActionReceipt(act.what)) this.actionReceipts.remember(pass.device, note.n, note.at + ACT_FRESH_MS)
      return this.send(pass.device, { kind: 'acted', n: note.n, ok, ...(message ? { message } : {}), ...result, at: this.now }).catch(() => undefined)
    }
    if (typeof note.n !== 'string' || !note.n.length || note.n.length > 40 || !Number.isFinite(note.at)) return
    if (pass.role === 'server') return answer(false, 'A server only runs agents. It can’t act on your other devices.')
    if (!requestIsFresh(note.at, this.now, ACT_FRESH_MS)) {
      if (this.seen.has(`${pass.device}:${note.n}`)) return
      return answer(false, REQUEST_TIME_ERROR)
    }
    if (act?.what === 'update-host') {
      const updates = this.options.hostUpdates
      const allowed = () => this.options.kind === 'server' && this.mayManageHost(pass.device)
      if (!updates || !allowed() || typeof act.version !== 'string' || !versionOf(act.version) ||
          (act.mode !== 'now' && act.mode !== 'when-idle')) return answer(false, 'That host update is unavailable.')
      try {
        if (!await this.canDispatch(pass, note) || !allowed()) return answer(false, 'That host update is unavailable.')
        updates.request(act.version, act.mode, allowed)
        return answer(true)
      } catch (error) { return answer(false, (error as Error).message) }
    }
    if (act?.what === 'host-phone-access') {
      if (!isDeviceId(act.phone) || typeof act.allow !== 'boolean') return answer(false, HOST_PHONE_ACCESS_UNAVAILABLE)
      const allowed = () => this.mayManagePhoneAccess(pass.device) && this.connectedDevice(pass.device, 'computer') &&
        this.book?.trusted(act.phone, this.now)?.role === 'phone'
      if (!allowed()) return answer(false, HOST_PHONE_ACCESS_UNAVAILABLE)
      try {
        if (!await this.canDispatch(pass, note) || !allowed()) return answer(false, HOST_PHONE_ACCESS_UNAVAILABLE)
        await this.changePhoneAccess(act.phone, act.allow, allowed)
        const name = this.book?.get(act.phone)?.name ?? 'the phone'
        const { record, saved } = this.recordActivity(pass,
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
    if (!this.deviceAllowed('control', pass.device)) return answer(false, VIEW_ONLY)
    if (act?.what === 'attachment-begin' || act?.what === 'attachment-chunk' || act?.what === 'attachment-terminal') {
      const revision = this.sharingRevision
      const scope = act.what === 'attachment-terminal' ? 'terminal' : act.scope
      const profile = this.options.attachmentFolder
      const fail = () => answer(false, 'This device is not accepting files for this session.')
      if (!profile || pass.role !== 'computer' || !this.connectedDevice(pass.device, pass.role) ||
          !attachmentId(act.id) || typeof act.task !== 'string' || !act.task.length || act.task.length > 200)
        return answer(false, 'This device is not accepting files for this session.')
      try {
        if (scope === undefined ? !this.acceptsChat(pass.role, 'send-message') || !this.phoneChatOn() ||
            this.deviceAccessRole('chat', pass.device) !== 'computer' :
          (scope !== 'start' && scope !== 'terminal') || !this.canHostTerminal(pass.device)) return fail()
        const slot = scope ? `${scope}:${act.task}` : act.task
        if (act.what === 'attachment-chunk') {
          if (!Number.isSafeInteger(act.file) || !Number.isSafeInteger(act.offset)) return answer(false, 'The attachment transfer is invalid.')
          this.attachmentInbox.chunk(pass.device, act.id, slot, revision, act.file, act.offset, act.data, this.now, act.transfer)
          return answer(true)
        }
        if (!fileOffers(act.files) || (act.what === 'attachment-begin' && act.transfer !== undefined && !attachmentId(act.transfer))) return fail()
        if (scope === 'start') {
          const root = this.sharingFolder()
          if (!root || !this.options.tasks?.start) return fail()
          this.groupAccess(pass, root, act.task)
        } else {
          const task = (await this.localTasks()).find(item => item.key === act.task)
          if (!task || (scope === 'terminal' ? !task.mine || (!task.screen && !task.terminal) : !canMessageFromPhone(task))) return fail()
        }
        if (!await this.canDispatch(pass, note) || revision !== this.sharingRevision ||
            (scope === undefined && this.deviceAccessRole('chat', pass.device) !== 'computer')) return fail()
        if (act.what === 'attachment-terminal') {
          const batch = await this.attachmentInbox.stage(profile, pass.device, act.id, slot, revision, act.files, this.now)
          try {
            if (revision !== this.sharingRevision || !this.canHostTerminal(pass.device)) return fail()
            const paths = await this.publishAttachments(batch, pass, 'Terminal')
            return revision === this.sharingRevision && this.canHostTerminal(pass.device) ? answer(true, undefined, { paths }) : fail()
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
    const phoneControls = this.phoneTaskControls(pass)
    const chatAct = act?.what === 'send-message' || act?.what === 'manage-queue' || (phoneControls && act?.what === 'stop')
    if (chatAct && (!this.acceptsChat(pass.role, act.what === 'stop' ? 'send-message' : act.what) || this.options.phoneMessages !== true))
      return answer(false, 'This device can only select an answer to a Codex question.')
    if (phoneControls && act?.what !== 'reply-choice' && !chatAct) {
      return answer(false, pass.role === 'phone' ? 'A phone can only select an answer to a Codex question.' :
        'Ask the host to give this desktop permission to use this control.')
    }
    if (!this.actOnThis) return answer(false, `${this.book?.get(this.identity!.device)?.name ?? 'That computer'} doesn’t take answers from other devices right now.`)
    if (act?.what === 'reply-choice' && !this.pilotChoicesOn()) return answer(false, 'This computer is not accepting remote answers to Codex questions.')
    if (chatAct && !this.deviceAllowed('chat', pass.device)) return answer(false, CHAT_REPLIES_OFF)
    if (chatAct && !this.phoneChatOn()) return answer(false, 'Continue this conversation on its computer.')
    const tasks = this.options.tasks
    if (!tasks || !act || typeof act !== 'object' || ('task' in act && typeof act.task !== 'string')) return answer(false, 'That task is not here.')
    try {
      const revision = this.sharingRevision
      const task = 'task' in act ? (await this.localTasks()).find((item) => item.key === act.task) : undefined
      if (!await this.canDispatch(pass, note) || revision !== this.sharingRevision || phoneControls !== this.phoneTaskControls(pass))
        return answer(false, 'Remote access to this task is unavailable.')
      let what: string
      let result: ActResult | undefined
      if (act.what === 'list-folders') {
        return answer(true, undefined, { folders: await this.foldersFrom(pass, act) })
      } else if (act.what === 'create-folder') {
        const root = this.sharingFolder()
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
        if (!this.deviceAllowed('chat', pass.device)) return answer(false, CHAT_REPLIES_OFF)
        if (!this.phoneChatOn() || !this.connectedDevice(pass.device, pass.role) || !task || !canMessageFromPhone(task))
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
        const allowed = () => revision === this.sharingRevision && this.canActFrom(pass.device) && this.connectedDevice(pass.device, 'computer') &&
          (this.canHostTerminal(pass.device) || this.book?.manages(pass.device) === true)
        if (pass.role !== 'computer' || this.options.kind !== 'server' || !this.shareTerminalSessions ||
          !this.phoneChatOn() || !this.canShareReports('computer') || !allowed() ||
          !task || task.mine || !handoff || typeof act.token !== 'string' || !/^[A-Za-z0-9_-]{43}$/.test(act.token))
          return answer(false, 'This terminal session is no longer available for handoff.')
        const offer = handoff.offer(task)
        if (!offer || offer.token !== act.token) return answer(false, 'This terminal session changed. Check it and try again.')
        const canOpen = () => allowed() && (!offer.needsTerminal || this.canHostTerminal(pass.device))
        if (!canOpen()) return answer(false, 'This session needs Terminal access on the host.')
        if (offer.interrupts && act.interrupt !== true)
          return answer(false, 'Confirm that you want to stop the current turn and take control.')
        const reviewKey = `${pass.device}:${act.token}`
        try {
          await handoff.takeOver(task, act.token, canOpen)
        } catch (error) {
          if (error instanceof Error && error.message === CLAUDE_FOLDER_TRUST_REQUIRED && offer.kind === 'saved' &&
              task.runner === 'claude' && tasks.reviewFolder && this.canHostTerminal(pass.device) && canOpen()) {
            const root = this.sharingFolder()!
            const workspace = path.resolve(root)
            const folder = realpathSync(task.folder)
            const checkAccess = (): void => {
              if (!canOpen() || !this.canHostTerminal(pass.device) ||
                  realpathSync(root) !== workspace || realpathSync(task.folder) !== folder || !withinFolder(workspace, folder) ||
                  (!this.shareSubfolders && folder !== workspace)) throw new Error('Terminal access changed on the host.')
            }
            checkAccess()
            this.rememberFolderReview(reviewKey, folder, checkAccess)
          }
          throw error
        }
        this.folderReviews.delete(reviewKey)
        what = `Took control of ${task.title}`
      } else if (act.what === 'reply-choice') {
        if (!this.pilotChoicesOn() || this.book?.trusted(pass.device, this.now)?.role !== pass.role)
          return answer(false, 'This computer is not accepting remote answers to Codex questions.')
        const question = task && pilotQuestion(task)
        if (!task || !question || question.id !== act.request) return answer(false, 'That Codex question is no longer available.')
        if (!Number.isSafeInteger(act.choice) || act.choice < 0 || act.choice >= question.choices.length) return answer(false, 'Select one of the answers shown.')
        tasks.replyChoice(task.key, question.id, act.choice)
        what = `Answered a Codex question in ${task.title}`
      } else if (!task) return answer(false, 'That task is gone.')
      else if (!task.mine) return answer(false, 'Togle doesn’t run that task, so it is answered where it runs.')
      // A terminal Togle only watches is answered at its computer. A background task uses the agent's own controls.
      else if (task.terminal && !task.screen) return answer(false, 'That task runs in a terminal. It is answered only at its own computer.')
      else if (act.what === 'allow-once') {
        if (pass.role !== 'computer' || !tasks.approve || !this.canHostTerminal(pass.device))
          return answer(false, 'This host has not granted approval access to your desktop.')
        if (typeof act.request !== 'string' || typeof act.token !== 'string' || !/^[A-Za-z0-9_-]{43}$/.test(act.token))
          return answer(false, 'Check the current permission request and try again.')
        tasks.approve(task.key, act.request, request => remoteApproval(request, task.key, { device: pass.device, revision })?.approval === act.token)
        what = `Allowed a request once in ${task.title}`
      }
      else if (act.what === 'set-yolo') {
        if (pass.role !== 'computer' || !tasks.setYolo || !this.canHostTerminal(pass.device))
          return answer(false, 'This host has not granted YOLO access to your desktop.')
        const { yolo } = task
        if (!yolo || typeof act.enabled !== 'boolean' || remoteYoloToken(yolo, task.key, { device: pass.device, revision }) !== act.token)
          return answer(false, 'The session’s YOLO setting changed. Check the session and try again.')
        tasks.setYolo(task.key, act.enabled, yolo.version, () => revision === this.sharingRevision && this.hasTerminalGrant(pass.device))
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
    this.terminalHost.close()
    this.actOnThis = false
    this.sharingRevision++
  }

  /** This device is no longer one of the person's devices: what it knew of them goes. Its own keys stay. */
  private letGo(): void {
    if (this.standing !== 'removed') this.removedDevice = this.identity?.device
    this.actionReceipts.clear()
    this.receiptResumePeers.clear()
    this.folderReviews.clear()
    this.stopCloudflare()
    this.deviceSessions?.disconnect()
    this.taskDelivery.clear()
    this.chatFollower.close()
    this.chatHost.clear()
    this.relayPass = undefined
    this.standing = 'removed'
    this.terminalPeers.clear()
    this.terminalOwner = undefined
    this.terminalHost.close()
    if (this.options.hostedBeta && this.options.kind === 'server') this.resetServerSharing()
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

