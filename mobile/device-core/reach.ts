// Reach on this device: its keys, its place among the person's devices, its connection to Studio's courier, adding a
// device by its code, and what passes between devices. Everything between two devices is locked for the two of them;
// the courier carries it and reads only who it is from and for.
//
// Between devices pass: the book (who is in the group, renewed passes, removals), the tasks a computer shares, and acts
// on a task from another device. This first part carries the acts that need no proof that the person is there: Refuse,
// Stop and its second press. Allow and Start, which need that proof, come with the proof.
//
// Not reviewed yet: Reach stays out of every release until an outside review has tried to break it.
import { EventEmitter } from 'node:events'
import { randomBytes } from 'node:crypto'
import path from 'node:path'
import { isDeviceId, type Box, type DeviceKind } from '@shared/courier-protocol'
import { ActionReceipts, canRecoverActionReceipt, probeActionReceipt } from '../../src/shared/action-receipts'
import { readDeviceNote, type DeviceNote } from '../../src/shared/device-note'
import { readChatPicture } from '../../src/shared/attachment-read'
import { pictureId, type AttachmentAction, type PictureChunk } from '../../src/shared/remote-attachments'
import { PairingApproval } from '../../src/shared/pairing-approval'
import type { ActedHere, DeviceTasks as SharedDeviceTasks, ReachDevice, ReachState, RemoteAct, RemoteReplyResult, ReplyOutboxSnapshot } from '@shared/reach'
import { isPhoneAccessLevel } from '../../src/shared/reach'
import { TaskReadinessTiming, type TasksReadyTiming } from '../../src/shared/task-readiness'
import { REPLACEMENT_INVITATION, verifiesGroupRecovery, type GroupRecoveryProof } from '../../src/shared/reach-recovery'
import { handoffKey, RECOVERY_WAITING, RECOVERY_WINDOW_MS, recoveryScope, RecoveryWaiting, requestHandoff } from '../../src/shared/reach-handoff'
import type { TaskView } from '@shared/runner'
import { chatReadOptions } from '../../src/shared/chat-cursor-token'
import { DeviceSessions, isSessionNote } from '../../src/shared/device-sessions'
import { ChatFollower } from '../../src/shared/chat-follow'
import { phoneQueueToken } from '../../src/shared/phone-queue-token'
import { decodePhoneReport, fillRecentReport, isPhoneReport, recentChatCursor, shouldKeepCachedChatRows, type ChatCursor, type ChatFollowEvent,
  type PhoneDelivery, type PhoneQuery, type PhoneReport, type PhoneSessionReport } from '../../src/shared/phone-report'
import { issuePass, lock, makeIdentity, normalCode, pairKey, passHolds, signedBy, signWith, unlock, type Identity, type Pass } from './crypto'
import { Book, isPass, type BookData } from './book'
import { CourierError, CourierLink, type LinkAdmission, type LinkOptions } from './link'
import { Adding, Joining, codeFor, isCode, roomOf, type Candidate, type Welcome } from './pairing'
import { pilotQuestion, sharePhoneTasks, shareTasks } from './share'
import { readTaskSnapshot } from './task-summaries'
import {
  applyTaskChanges, matchesTaskResume, TASK_REPORT_MAX_RETRY_MS, TASK_REPORT_RETRY_MS, TASK_REPORT_WAIT_MS, TASK_SYNC_FEATURES,
  taskResumeRequest, validTaskChanges, waitForTaskReport, type TaskListRequest,
  type TaskResume, type TaskResumeRequest
} from '../../src/shared/task-changes'
import { taskReportTime } from '../../src/shared/task-summaries'
import {
  isTaskDeliveryNote, TASK_DELIVERY_FEATURES, TaskDelivery, type TaskDeliveryNote
} from '../../src/shared/task-delivery'
import { RemoteActionUnconfirmed, RemoteReplyRefused, ReplyOutbox } from '../../src/shared/reply-outbox'
import type { ReplyReceiptMatch } from '../../src/shared/reply-receipts'
import { acceptRelayPass, cloudflareInviteCode, readCloudflareInvite, relayHttp, RelayResponseError, requestCloudflareAdmissionDetails, requestCloudflarePair, type RelayPass } from '../../src/shared/cloudflare-client'
import { REQUEST_TIME_ERROR, requestIsFresh } from '../../src/shared/reach-time'

/** Where Reach keeps what it must remember, encrypted by the system's keystore in the app. */
export interface ReachStore {
  read<T>(name: string): Promise<T | null>
  write(name: string, value: unknown | null): Promise<void>
}

/** What Reach needs of the agents on this computer. */
export interface ReachTasks {
  list(): Promise<TaskView[]>
  answer(key: string, request: string, decision: 'refuse'): void
  replyChoice(key: string, inputId: string, choice: number): void
  stop(key: string): Promise<void>
  endCommands(key: string): Promise<number>
}

export interface ReachOptions {
  courier: string
  cloudflareOnly?: boolean
  deviceSessions?: false
  store: ReachStore
  /** What this install is: the app on a computer you sit at, or the connector on a server. */
  kind: DeviceKind
  /** This device's name, as the person's other devices list it. */
  name: () => string
  account?: { who(): { email: string; user?: string } | undefined; token(): Promise<string | undefined>; signOut?(): Promise<void> }
  tasks?: ReachTasks
  /** Opt-in for listed Codex answers from paired controllers in the private pilot. */
  phonePilot?: boolean
  /** When supplied in the pilot, only this exact absolute workspace is shared or acted upon. */
  pilotFolder?: string
  now?: () => number
  open?: LinkOptions['open']
  delays?: number[]
  timing?: (value: TasksReadyTiming) => void
}

type DeviceTasks = SharedDeviceTasks & { deltaBase?: true }
type TaskRecovery = { at: number; firstReport?: true; timer?: ReturnType<typeof setTimeout> }
type PhoneRead = {
  device: string
  query: PhoneQuery
  since?: ChatCursor | null
  recent?: PhoneSessionReport
  queue?: PhoneSessionReport['queue']
  resolve: (report: PhoneReport) => void
  reject: (error: Error) => void
  timer: ReturnType<typeof setTimeout>
}

/** What passes between two devices, inside a locked box. */
type PictureRead = Extract<AttachmentAction, { what: 'attachment-picture' }>
type ActResult = { delivery?: PhoneDelivery; picture?: PictureChunk<string | Buffer> | null }
type Note = DeviceNote<BookData, RemoteAct | PictureRead, ActResult>

/** An act counts only this soon after it was made, and only once. */
const ACT_FRESH_MS = 2 * 60_000
const RENEW_EVERY_MS = 6 * 3600_000
const TASKS_WAIT_MS = 400
const RECENT_TASK_REPORT_MS = 15_000

const FILES = { identity: 'reach-identity', book: 'reach-book', settings: 'reach-settings', acted: 'reach-acted' }

export class Reach extends EventEmitter<{ changed: []; acted: [ActedHere] }> {
  private readonly options: ReachOptions
  private identity?: Identity
  private removedDevice?: string
  private book?: Book
  private link?: CourierLink
  private relayPass?: unknown
  private admissionDenied = false
  private recoveryNotice?: { book: Book; proof: GroupRecoveryProof; grant: string; since: number }
  private acceptingRecovery = false
  private standing: ReachState['standing'] = 'alone'
  private addFromAnother = false
  private problem?: string
  private actOnThis = true
  private acted: ActedHere[] = []
  private readonly online = new Set<string>()
  private readonly remote = new Map<string, DeviceTasks>()
  private readonly taskDelivery = new TaskDelivery()
  private readonly taskReadiness?: TaskReadinessTiming
  private readonly chatFollower = new ChatFollower((device, note) => this.send(device, note, TASK_REPORT_WAIT_MS), () => this.now)
  /** Local receipt times for reports confirmed on the current connection. */
  private readonly receivedReports = new Map<string, number>()
  private readonly awaitingTaskReports = new Map<string, { resume?: TaskResume; timer: ReturnType<typeof setTimeout> }>()
  private readonly taskRecoveries = new Map<string, TaskRecovery>()
  private readonly taskRefreshes = new Map<string, { base?: number; sent: Promise<void> }>()
  private readonly keys = new Map<string, Buffer>()
  private readonly seen = new Map<string, number>()
  private savingReceipts: Promise<void> = Promise.resolve()
  private readonly actionReceipts = new ActionReceipts()
  private readonly receiptResumePeers = new Set<string>()
  private readonly asked = new Map<string, {
    device: string; name: string; resolve: (result: ActResult) => void; reject: (error: Error) => void
    timer: ReturnType<typeof setTimeout>; receiptProbe?: ReturnType<typeof probeActionReceipt>
  }>()
  private readonly outbox: ReplyOutbox
  private readonly deviceSessions?: DeviceSessions
  private readonly shared = new Map<string, string>()
  private bookVersion = 0
  private savingBook: Promise<void> = Promise.resolve()
  private readonly phoneReads = new Map<string, PhoneRead>()
  private sharing?: ReturnType<typeof setTimeout>
  private renewing?: ReturnType<typeof setInterval>
  private code?: { room: string; joining: Joining; expiresAt: number; joined: boolean; problem?: string }
  private invitation?: { room: string; joining?: Joining; link?: CourierLink; timer?: ReturnType<typeof setTimeout> }
  private preparingInvitation?: AbortController
  private codeWanted = false
  private codeAttempt = 0
  private codeTries = 0
  /** A device being added here: its room, and the exchange once the room is joined. */
  private adding?: { room: string; adding?: Adding; stage: NonNullable<ReachState['adding']>['stage']; candidate?: Candidate; message?: string }
  private outgoingInvite?: NonNullable<ReachState['invite']>
  private readonly pairingApproval = new PairingApproval()
  private claimingOwner = false
  private started = false
  private stopped = false

  constructor(options: ReachOptions) {
    super()
    this.options = options
    if (options.timing) this.taskReadiness = new TaskReadinessTiming(options.kind, options.timing)
    this.outbox = new ReplyOutbox(options.store, () => this.now, () => this.emit('changed'),
      (device, task) => this.queuedReplyReadiness(device, task), (device, message) => this.act(device, message))
    if (options.cloudflareOnly && options.deviceSessions !== false) this.deviceSessions = new DeviceSessions({
      store: options.store,
      sign: signWith, verify: signedBy,
      scope: () => {
        const identity = this.identity, group = this.book?.issuers()[0]?.device
        if (identity && group && !this.stopped && this.standing === 'member' &&
            this.link?.state === 'member' && this.link.welcome?.connection === 'on') return { identity, group }
      },
      trusted: device => this.book?.trusted(device, this.now),
      send: async (device, note, channel) => {
        const pass = this.book?.trusted(device, this.now), link = this.link
        if (!pass || !this.identity || link?.state !== 'member' || link.welcome?.connection !== 'on') return
        const box = channel?.seal(Buffer.from(JSON.stringify(note))) ?? lock(this.keyFor(pass), this.identity.device, device, note)
        await link.request({ t: 'send', box })
      },
      ready: device => {
        this.taskDelivery.suspend(device)
        this.taskDelivery.advertise(device, true)
        this.outbox.wake(device)
      },
      upgradeChanged: (device, required) => {
        if (required) {
          this.taskDelivery.suspend(device)
          this.receivedReports.delete(device)
          this.clearAwaitingTaskReport(device)
          this.clearTaskRecovery(device)
          this.checkPhoneRequests()
        } else if (this.online.has(device)) void this.greet(device)
        this.emit('changed')
      }
    })
  }

  private get now(): number { return (this.options.now ?? Date.now)() }

  // ---- Starting and stopping ----------------------------------------------------------------------------------------

  /** Loads this device's keys and book (making its keys the first time) and connects when it is one of a group. */
  async start(): Promise<void> {
    if (this.started || this.stopped) return
    this.started = true
    this.identity = (await this.options.store.read<Identity>(FILES.identity)) ?? undefined
    if (this.stopped) return
    if (!this.identity) {
      this.identity = makeIdentity()
      await this.options.store.write(FILES.identity, this.identity)
    }
    await this.deviceSessions?.load(this.identity.device)
    const saved = await this.options.store.read<{ standing?: ReachState['standing']; book?: BookData; relayPass?: unknown; removedDevice?: string }>(FILES.book)
    this.relayPass = saved?.relayPass
    if (saved?.book) this.book = new Book(this.identity.device, saved.book)
    if (saved?.standing === 'removed') {
      this.standing = 'removed'
      this.removedDevice = isDeviceId(saved.removedDevice) ? saved.removedDevice : this.identity.device
    }
    else if (this.book?.get(this.identity.device)) this.standing = 'member'
    const loadingQueue = this.options.kind === 'phone' && this.options.cloudflareOnly
      ? this.outbox.load().catch(() => undefined) : undefined
    const seen = await this.options.store.read<[string, number][]>('reach-action-receipts')
    for (const [key, expires] of seen ?? []) if (Number.isFinite(expires) && expires >= this.now) this.seen.set(key, expires)
    const settings = await this.options.store.read<{ actOnThis?: boolean }>(FILES.settings)
    this.actOnThis = settings?.actOnThis !== false
    this.acted = (await this.options.store.read<ActedHere[]>(FILES.acted)) ?? []
    if (this.stopped) return
    if (loadingQueue) {
      await loadingQueue
      if (this.stopped) return
      if (this.standing !== 'member' && this.outbox.list().length) await this.outbox.discard().catch(() => undefined)
      if (this.stopped) return
    }
    this.link = this.createLink(this.identity)
    if (this.standing === 'member' && !this.needsInvitation()) this.link.start()
    this.renewing = setInterval(() => void this.renew(), RENEW_EVERY_MS)
    this.renewing.unref?.()
    this.emit('changed')
  }

  private createLink(identity: Identity): CourierLink {
    const link = new CourierLink({
      url: this.options.courier, identity, kind: this.options.kind, open: this.options.open, delays: this.options.delays,
      accountToken: !this.options.cloudflareOnly && this.options.kind === 'phone' ? this.options.account?.token : undefined,
      admission: this.options.cloudflareOnly ? signal => this.admitCloudflare(signal) : undefined,
      memberOnly: this.options.cloudflareOnly
    })
    this.wire(link)
    return link
  }

  stop(): Promise<void> {
    this.pairingApproval.cancel()
    this.actionReceipts.clear()
    this.receiptResumePeers.clear()
    this.stopped = true
    this.deviceSessions?.disconnect()
    this.chatFollower.close()
    const savedReplies = this.outbox.stop()
    this.bookVersion++
    this.codeWanted = false
    this.code = undefined
    this.stopInvitation()
    clearInterval(this.renewing)
    clearTimeout(this.sharing)
    this.link?.stop()
    this.remote.clear()
    this.taskDelivery.clear()
    this.clearTaskSync()
    this.cancelPhoneReads()
    for (const n of this.asked.keys()) this.takeActionReply(n)?.reject(new Error('Togle is closing.'))
    return savedReplies
  }

  // ---- What the window shows ------------------------------------------------------------------------------------------

  state(): ReachState & { invitation?: 'waiting' } {
    const me = this.identity && this.book?.get(this.identity.device)
    const devices: ReachDevice[] = (this.book?.list() ?? []).map((pass) => ({
      device: pass.device, name: pass.name, role: pass.role, me: pass.device === this.identity?.device,
      online: pass.device === this.identity?.device ? this.link?.state === 'member' : this.online.has(pass.device),
      ...(this.deviceSessions?.updateRequired(pass.device) ? { updateRequired: true } : {}),
      ...(pass.role === 'phone' ? { starts: !!pass.starts } : {})
    }))
    const who = this.options.account?.who()
    return {
      available: true,
      ...(this.options.phonePilot && this.options.kind === 'computer' ? { phonePilot: true } : {}),
      ...(who ? { account: { email: who.email } } : {}),
      link: this.link?.state ?? 'off',
      ...(this.link?.state === 'member' && this.link.welcome?.connection ? { connection: this.link.welcome.connection } : {}),
      standing: this.standing,
      ...(this.needsInvitation() ? { needsInvitation: true } : {}),
      ...(this.recoveryNotice && !this.invitation ? { waitingForRecovery: true } : {}),
      ...(this.addFromAnother ? { addFromAnother: true } : {}),
      ...(me ? { me: { device: me.device, name: me.name, role: me.role } } : this.identity ? { me: { device: this.identity.device, name: this.options.name(), role: this.options.kind } } : {}),
      devices: devices.sort((a, b) => Number(b.me) - Number(a.me) || a.name.localeCompare(b.name)),
      ...(this.code ? { code: { code: this.code.joining.code, expiresAt: this.code.expiresAt, joined: this.code.joined, ...(this.code.problem ? { problem: this.code.problem } : {}) } } : {}),
      ...(this.invitation?.joining ? { invitation: 'waiting' as const } : {}),
      ...(this.options.cloudflareOnly && this.standing === 'member' && me ? { canPairDevices: true } : {}),
      ...(this.outgoingInvite && this.link?.state === 'member' ? { invite: this.outgoingInvite } : {}),
      ...(this.adding ? { adding: { stage: this.adding.stage, ...(this.adding.candidate ? {
        name: this.adding.candidate.name, role: this.adding.candidate.kind, device: this.adding.candidate.device
      } : {}), ...(this.adding.message ? { message: this.adding.message } : {}) } } : {}),
      actOnThis: this.actOnThis,
      acted: this.acted.slice(0, 20),
      ...(this.problem ? { problem: this.problem } : {})
    }
  }

  /** The tasks other devices shared, by device: computers and servers of the group whose passes hold. */
  remoteTasks(): DeviceTasks[] {
    if (this.standing !== 'member' || !this.book || this.options.kind === 'server') return []
    const peers = this.options.kind === 'computer' ? this.book.list().map(pass => pass.device) : this.remote.keys()
    const list: DeviceTasks[] = []
    for (const device of peers) {
      const pass = this.book.trusted(device, this.now)
      if (!pass || pass.device === this.identity?.device || pass.role === 'phone' || this.taskRecoveries.has(device)) continue
      const updateRequired = this.deviceSessions?.updateRequired(device)
      if (this.options.kind === 'phone' && !updateRequired && !this.receivedReports.has(device)) continue
      const shared = this.remote.get(device)
      list.push({
        device, name: pass.name, role: pass.role, online: !updateRequired && this.online.has(device),
        tasks: shared?.tasks ?? [], at: shared?.at ?? 0,
        ...(updateRequired ? { updateRequired } : {}),
        ...(shared?.canAct === undefined ? {} : { canAct: shared.canAct }),
        ...(shared?.phoneReports ? { phoneReports: true } : {}),
        ...(typeof shared?.agentUsage === 'boolean' ? { agentUsage: shared.agentUsage } : {}),
        ...(shared?.phoneAccessViaManager ? { phoneAccessViaManager: shared.phoneAccessViaManager } : {}),
        ...(shared?.chatFollow ? { chatFollow: true } : {}),
      })
    }
    return list.sort((a, b) => a.name.localeCompare(b.name))
  }

  // ---- Signing in, and the first computer -----------------------------------------------------------------------------

  /** Explicitly connect this computer after sign-in. An existing group still requires pairing. */
  async connectAccount(restart = false): Promise<void> {
    if (this.options.kind !== 'computer') throw new Error('Only a computer signs in. A server or a phone is added from a computer you use.')
    const token = await this.options.account?.token()
    if (!token) throw new Error('Sign in to your Togle account first.')
    this.problem = undefined
    this.claimingOwner = !this.book?.get(this.identity!.device)
    this.link!.signInWith(token, restart)
    this.emit('changed')
  }

  /** Signs out of the Togle account. This computer stays paired through its device key. */
  async signOut(): Promise<void> {
    await this.options.account?.signOut?.()
    this.accountChanged()
  }

  accountChanged(): void {
    if (!this.options.account?.who()) this.addFromAnother = false
    this.emit('changed')
  }

  // ---- Showing a code (the new device) -----------------------------------------------------------------------------------

  /** Shows a code to type into a computer of the group; a new one comes by itself after a wrong try or when time is up. */
  async showCode(): Promise<void> {
    if (this.options.cloudflareOnly) throw new Error('Use an invitation from the managing computer.')
    if (this.standing === 'member') throw new Error('This device is one of your devices already.')
    if (this.invitation) throw new Error('Cancel the current invitation first.')
    if (this.codeWanted) return
    this.codeWanted = true
    this.codeTries = 0
    this.problem = undefined
    const attempt = ++this.codeAttempt
    try {
      await this.openRoom(attempt)
    } catch (error) {
      if (this.codeAttempt !== attempt || !this.codeWanted) return
      this.codeWanted = false
      throw error
    }
  }

  cancelCode(): void {
    this.codeWanted = false
    const room = this.invitation?.room ?? this.code?.room
    if (room) (this.invitation?.link ?? this.link)?.say({ t: 'room-close', room })
    this.code = undefined
    this.stopInvitation()
    this.problem = undefined
    if (this.recoveryNotice) this.link?.start()
    if (this.standing !== 'member' && (this.options.kind === 'phone' || !this.options.account?.who())) this.link?.stop()
    this.emit('changed')
  }

  /** Join using the private invitation displayed on the managing computer. */
  async joinInvitation(value: string): Promise<void> {
    const legacy = !this.options.cloudflareOnly && /^togle-pair:v1:([A-Za-z0-9_-]{22}):([0-9A-F]{64})$/.exec(value.trim())
    const code = this.options.cloudflareOnly ? readCloudflareInvite(value) : legacy ? { room: legacy[1], secret: legacy[2] } : undefined
    if (!code) throw new Error('Use the pairing invitation shown in Togle on your managing computer.')
    let { identity } = this
    if (!identity || !this.link) throw new Error('The device connection is closed.')
    if (this.standing === 'member' && !this.needsInvitation()) throw new Error('This phone is already paired.')
    if (this.codeWanted || this.invitation || this.preparingInvitation || this.acceptingRecovery) throw new Error('Finish the current device connection first.')
    if (this.options.cloudflareOnly && this.standing === 'removed' && this.removedDevice === identity.device) {
      const preparation = new AbortController()
      this.preparingInvitation = preparation
      try {
        // Persist which key was removed before saving its replacement. A retry can keep the new key.
        await this.saveBook()
        if (preparation.signal.aborted) return
        identity = makeIdentity()
        await this.options.store.write(FILES.identity, identity)
        this.link.stop()
        this.identity = identity
        this.deviceSessions?.resetIdentity()
        this.link = this.createLink(identity)
        if (preparation.signal.aborted) return
      } finally { this.preparingInvitation = undefined }
    }
    const { room, secret } = code
    const attempt: NonNullable<Reach['invitation']> = { room }
    this.invitation = attempt
    if (this.recoveryNotice) this.link.stop()
    const link = this.options.cloudflareOnly ? this.invitationConnection(attempt, identity) : this.link
    this.problem = undefined
    try {
      if (link.state !== 'guest') {
        link.start()
        await this.until(() => ['guest', 'member', 'refused'].includes(link.state) || this.invitation !== attempt, 20_000)
      }
      if (this.invitation !== attempt) return
      if (link.state !== 'guest') throw new Error(link.refusal?.message ?? 'This phone could not open the pairing connection.')
      await link.request({ t: 'invite-join', room }, 15_000, (reply) => {
        if (this.invitation !== attempt) {
          link.say({ t: 'room-close', room })
          return
        }
        const session = typeof reply.session === 'string' && /^[A-Za-z0-9_-]{22,86}$/.test(reply.session)
          ? Buffer.from(reply.session, 'base64url') : undefined
        if (reply.room !== room || !session || session.length < 16 || session.length > 64 ||
          !Number.isFinite(reply.expiresAt) || reply.expiresAt! <= this.now) throw new Error('This invitation expired. Show a new QR code on your computer.')
        const { device, sign, agree } = identity
        attempt.joining = new Joining(secret, session, { device, sign, agree, kind: this.options.kind, name: this.options.name().slice(0, 60) || 'Phone' })
        this.emit('changed')
      })
    } catch (error) {
      if (this.invitation !== attempt) return
      if (link.state === 'guest') link.say({ t: 'room-close', room })
      this.stopInvitation()
      if (this.recoveryNotice) this.link.start()
      this.emit('changed')
      throw error
    }
  }

  private invitationConnection(attempt: NonNullable<Reach['invitation']>, identity: Identity): CourierLink {
    const link = new CourierLink({
      url: this.options.courier + '/pair', identity, kind: this.options.kind, open: this.options.open, delays: this.options.delays,
      admission: async signal => {
        const token = await this.options.account?.token()
        if (!token || signal.aborted) throw new Error('Sign in with the managing computer’s Togle account.')
        return requestCloudflarePair(this.options.courier, attempt.room, identity, 'phone', token, signal)
      }
    })
    attempt.link = link
    const ended = (problem: string): void => {
      if (this.invitation !== attempt) return
      this.stopInvitation()
      this.problem = problem
      if (this.recoveryNotice) this.link?.start()
      this.emit('changed')
    }
    attempt.timer = setTimeout(() => ended('This invitation expired. Show a new one on your computer.'), 10 * 60_000)
    attempt.timer.unref?.()
    link.on('room-say', (room, data) => {
      if (this.invitation === attempt) this.roomSaid(room, data, link)
    })
    link.on('room-closed', room => {
      if (room === attempt.room) ended('This invitation closed. Show a new one on your computer.')
    })
    link.on('state', state => {
      if (attempt.joining && state !== 'guest') ended('The invitation connection closed. Show a new one on your computer.')
    })
    return link
  }

  private stopInvitation(): void {
    this.preparingInvitation?.abort()
    const attempt = this.invitation
    this.invitation = undefined
    clearTimeout(attempt?.timer)
    attempt?.link?.stop()
  }

  private cloudflareMember(): { owner: Pass; credential: RelayPass } | undefined {
    const owner = this.book?.issuers()[0]
    const me = this.identity && this.book?.trusted(this.identity.device, this.now)
    const credential = owner && me && acceptRelayPass(this.relayPass, owner, me, this.now)
    if (owner && credential && credential.account === this.options.account?.who()?.user) return { owner, credential }
  }

  private needsInvitation(): boolean {
    return !!this.options.cloudflareOnly && this.standing === 'member' &&
      (this.admissionDenied || this.link?.refusal?.code === 'account' || !this.cloudflareMember())
  }

  private async admitCloudflare(signal: AbortSignal): Promise<LinkAdmission> {
    if (this.invitation || this.acceptingRecovery) throw new Error('Finishing the device connection.')
    const claim = this.cloudflareMember()
    if (!claim && this.recoveryNotice) this.stopRecoveryReconnect(REPLACEMENT_INVITATION)
    const token = claim && !signal.aborted ? await this.options.account?.token() : undefined
    if (!claim || !token || signal.aborted) throw new Error('Use an invitation from the managing computer.')
    if (this.recoveryNotice && this.recoveryNotice.book === this.book) return this.reconnectFromRecovery(this.recoveryNotice, claim, token, signal)
    try {
      const admission = await requestCloudflareAdmissionDetails(this.options.courier, claim.owner, claim.credential, token, signal)
      if (admission.reconnectUntil === undefined) return admission.token
      return { token: admission.token, reconnectUntil: admission.reconnectUntil,
        canReuse: () => !this.admissionDenied && this.cloudflareMember()?.credential.pass === claim.credential.pass }
    } catch (error) {
      if (!signal.aborted && !this.invitation && this.cloudflareMember()?.credential.pass === claim.credential.pass &&
          error instanceof RelayResponseError && error.status === 403) {
        const book = this.book
        const origin = new URL(relayHttp(this.options.courier)).origin
        if (book?.recognizesReplacement(error.recoveredFrom, claim.credential.account, origin, this.now)) {
          if (error.recoveryGrant) {
            this.admissionDenied = true
            const pending = { book, proof: error.recoveredFrom, grant: error.recoveryGrant, since: Date.now() }
            this.recoveryNotice = pending
            return this.reconnectFromRecovery(pending, claim, token, signal)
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

  private async reconnectFromRecovery(pending: NonNullable<Reach['recoveryNotice']>, claim: { owner: Pass; credential: RelayPass },
    token: string, signal: AbortSignal): Promise<string> {
    const { book: former, proof } = pending
    const { identity } = this
    const member = identity && former.trusted(identity.device, this.now)
    const reject = () => new RelayResponseError(403, REPLACEMENT_INVITATION)
    const current = () => !this.stopped && this.recoveryNotice === pending && this.book === former &&
      this.identity === identity && !this.invitation && this.options.account?.who()?.user === proof.account
    try {
      if (!identity || !member || this.now >= proof.at + RECOVERY_WINDOW_MS) throw reject()
      const scope = recoveryScope(proof)
      const key = handoffKey(pairKey(identity, proof.owner), scope)
      const request = lock(key, identity.device, proof.owner.device, { kind: 'recovery-request', member })
      const reply = await requestHandoff(this.options.courier, scope, identity, claim.owner, claim.credential, request, pending.grant, signal)
      if (signal.aborted || !current()) throw new Error('The device group changed.')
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
      const admission = await requestCloudflareAdmissionDetails(this.options.courier, welcome.adder, credential, token, signal)
      if (signal.aborted || !current()) throw new Error('The device group changed.')
      this.acceptingRecovery = true
      try {
        await this.saveBook(book, credential)
        if (!current()) throw new Error('The device group changed.')
        this.book = book
        this.relayPass = credential
        this.recoveryNotice = undefined
        this.admissionDenied = false
        this.problem = undefined
        this.remote.clear()
        this.online.clear()
        this.keys.clear()
        this.taskDelivery.clear()
        this.clearTaskSync()
        this.deviceSessions?.disconnect()
      } finally { this.acceptingRecovery = false }
      this.emit('changed')
      return admission.token
    } catch (error) {
      if (!signal.aborted && current() && error instanceof RelayResponseError && (error.status === 403 || error.status === 404)) {
        this.stopRecoveryReconnect(REPLACEMENT_INVITATION)
      }
      throw error
    }
  }

  private async openRoom(attempt: number): Promise<void> {
    const link = this.link!
    const current = () => this.codeWanted && this.codeAttempt === attempt && !this.stopped && this.standing !== 'member'
    if (link.state !== 'guest' && link.state !== 'member') {
      link.start()
      await this.until(() => !current() || link.state === 'guest' || link.state === 'member' || link.state === 'refused', 20_000)
    }
    if (!current()) return
    if (link.state === 'refused') throw new Error(link.refusal?.message ?? 'This phone couldn’t connect to your devices.')
    const session = randomBytes(16)
    const opened = await link.request({ t: 'room-open', session: session.toString('base64url') })
    if (!current()) {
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
    const attempt = this.codeAttempt
    setTimeout(() => {
      if (!this.codeWanted || this.code || this.codeAttempt !== attempt) return
      void this.openRoom(attempt).then(() => {
        if (problem && this.code && this.codeAttempt === attempt) { this.code.problem = problem; this.emit('changed') }
      }, (error: Error) => {
        if (this.codeAttempt !== attempt || !this.codeWanted) return
        this.codeWanted = false
        this.problem = error.message
        this.emit('changed')
      })
    }, had ? 500 : 0).unref?.()
  }

  // ---- Adding a device (a computer of the group) ----------------------------------------------------------------------

  /** The person typed another device's code: joins its room and runs the exchange, up to the person's yes. */
  async addByCode(typed: string): Promise<void> {
    if (!this.identity || !this.book?.manages(this.identity.device)) throw new Error('Add devices on the computer that manages this group.')
    if (this.options.kind !== 'computer' || this.standing !== 'member') throw new Error('Add a device at a computer that is one of your devices.')
    if (!isCode(typed)) throw new Error('A code is eight letters and digits, like 7F3K-92QD.')
    if (this.adding && this.adding.stage !== 'added' && this.adding.stage !== 'failed') throw new Error('A device is being added already.')
    const code = normalCode(typed)
    this.adding = { room: roomOf(code), stage: 'joining' }
    this.emit('changed')
    let joined
    try { joined = await this.link!.request({ t: 'room-join', room: roomOf(code) }) } catch (error) {
      this.adding = { ...this.adding, stage: 'failed', message: (error as Error).message }
      this.emit('changed')
      throw error
    }
    const session = Buffer.from(joined.session ?? '', 'base64url')
    if (session.length < 16) { this.adding = { ...this.adding, stage: 'failed', message: 'We couldn’t start pairing with that code. Try again.' }; this.emit('changed'); return }
    const adding = new Adding(code, session)
    this.adding = { room: roomOf(code), adding, stage: 'joining' }
    this.link!.say({ t: 'room-say', room: this.adding.room, data: adding.open() })
    this.emit('changed')
  }

  async openInvite(): Promise<void> {
    const { identity, book, link } = this
    if (!this.options.cloudflareOnly || !identity || !book?.trusted(identity.device, this.now) ||
        link?.state !== 'member' || link.welcome?.connection !== 'on') {
      throw new Error('Connect this phone to Togle before creating an invitation.')
    }
    const owner = book.issuers()[0]
    if (!owner) throw new Error('Reconnect this phone to Togle to add a device.')
    if (!this.online.has(owner.device)) throw new Error(`Open Togle on ${owner.name} to add a device.`)
    if (this.deviceSessions?.updateRequired(owner.device)) throw new Error(`Update Togle on ${owner.name} to add a device.`)
    if (this.adding && this.adding.stage !== 'added' && this.adding.stage !== 'failed' &&
        (this.outgoingInvite?.expiresAt ?? Infinity) > this.now) throw new Error('A device is being added already.')
    const session = randomBytes(16)
    const secret = randomBytes(32).toString('hex').toUpperCase()
    const pending: NonNullable<Reach['adding']> = { room: '', adding: new Adding(secret, session), stage: 'joining' }
    this.adding = pending
    this.outgoingInvite = undefined
    this.emit('changed')
    try {
      const { room, expiresAt } = await link.request({ t: 'invite-open', session: session.toString('base64url') })
      const code = room && cloudflareInviteCode(room, secret)
      if (!room || !code || !expiresAt) throw new Error('Togle could not create a pairing invitation.')
      if (link.state !== 'member' || this.link !== link || this.adding !== pending) {
        link.say({ t: 'room-close', room })
        return
      }
      pending.room = room
      this.outgoingInvite = { code, expiresAt, joined: false }
    } catch (error) {
      if (this.adding === pending) this.adding = undefined
      throw error
    } finally {
      this.emit('changed')
    }
  }

  /** The person said yes to the device the add screen showed. */
  async confirmAdd(device?: string): Promise<void> {
    if (this.options.cloudflareOnly) return this.confirmDelegatedAdd(device)
    if (!this.identity || !this.book?.manages(this.identity.device)) throw new Error('Add devices on the computer that manages this group.')
    const current = this.adding
    if (!current?.adding || current.stage !== 'confirm' || !current.candidate) throw new Error('There is no device waiting to be added.')
    const { candidate } = current
    current.stage = 'adding'
    this.emit('changed')
    try {
      await this.link!.request({ t: 'enroll', device: candidate.device, sign: candidate.sign, agree: candidate.agree, kind: candidate.kind })
      const pass = issuePass(this.identity!, {
        device: candidate.device, sign: candidate.sign, agree: candidate.agree, name: candidate.name, role: candidate.kind,
        ...(candidate.presence ? { presence: candidate.presence } : {}), ...(candidate.kind === 'phone' ? { starts: false } : {})
      }, this.now)
      if (!this.book!.add(pass, this.now)) throw new Error('The new device’s pass didn’t hold.')
      await this.saveBook()
      const welcome: Welcome = { pass, adder: this.book!.get(this.identity!.device)!, book: this.book!.for(pass) }
      this.link!.say({ t: 'room-say', room: current.room, data: current.adding!.welcome(welcome) })
      await this.sendBookToAll()
    } catch (error) {
      current.stage = 'failed'
      current.message = (error as Error).message
      this.link?.say({ t: 'room-close', room: current.room })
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
    this.outgoingInvite = undefined
    this.emit('changed')
  }

  private async confirmDelegatedAdd(device: string | undefined): Promise<void> {
    const { identity, book, link } = this
    const current = this.adding
    if (!current?.adding || current.stage !== 'confirm' || !current.candidate || current.candidate.device !== device)
      throw new Error('Review the device shown before adding it.')
    const owner = book?.issuers()[0]
    if (!identity || !book?.trusted(identity.device, this.now) || !owner || link?.state !== 'member' || link.welcome?.connection !== 'on')
      throw new Error('Connect this phone to Togle before approving a device.')
    const { candidate, adding } = current
    const admission = link.welcome
    current.stage = 'adding'
    this.emit('changed')
    const stillAdding = () => this.adding === current && current.stage === 'adding' && this.book === book && this.link === link &&
      link.state === 'member' && link.welcome === admission
    try {
      const welcome = await this.pairingApproval.request(current.room, () =>
        this.send(owner.device, { kind: 'pair-approval', room: current.room, candidate })) as Welcome | undefined
      if (!stillAdding()) return
      const pass = welcome?.pass
      if (!isPass(pass) || !isPass(welcome?.adder) || welcome.adder.device !== owner.device || pass.device !== candidate.device ||
          pass.sign !== candidate.sign || pass.agree !== candidate.agree || pass.role !== candidate.kind ||
          !passHolds(pass, [owner], this.now) || !acceptRelayPass(welcome.relayPass, owner, pass, this.now))
        throw new Error('The managing computer could not verify this device. Try a new invitation.')
      link.say({ t: 'room-say', room: current.room, data: adding.welcome(welcome) })
    } catch (error) {
      if (!stillAdding()) return
      current.stage = 'failed'
      current.message = (error as Error).message
      link.say({ t: 'room-close', room: current.room })
    }
    this.emit('changed')
  }

  // ---- The group ------------------------------------------------------------------------------------------------------

  /** Removes a device from the person's devices, at this computer. Other computers stop accepting it as they hear. */
  async remove(device: string): Promise<void> {
    if (this.options.kind !== 'computer' || this.standing !== 'member' || !this.book) throw new Error('Remove a device at a computer that is one of your devices.')
    if (device === this.identity!.device) throw new Error('This is the computer you are on.')
    if (!this.book.get(device)) throw new Error('That device is not one of yours.')
    if (!this.book.manages(this.identity!.device)) throw new Error('Remove devices on the computer that manages this group.')
    await this.link!.request({ t: 'forget', device })
    this.book.remove(this.identity!, device, this.now)
    this.remote.delete(device)
    this.receivedReports.delete(device)
    this.clearAwaitingTaskReport(device)
    this.clearTaskRecovery(device)
    this.taskRefreshes.delete(device)
    this.keys.delete(device)
    this.deviceSessions?.disconnect(device)
    await this.saveBook()
    await this.sendBookToAll()
    this.emit('changed')
  }

  async setActOnThis(on: boolean): Promise<void> {
    this.actOnThis = on
    this.tasksChanged()
    await this.options.store.write(FILES.settings, { actOnThis: on })
    this.emit('changed')
  }

  /** Something changed in this computer's tasks: shared with the person's other devices a moment later. */
  tasksChanged(): void {
    if (this.standing !== 'member' || !this.options.tasks) return
    clearTimeout(this.sharing)
    this.sharing = setTimeout(() => void this.shareTasks(), TASKS_WAIT_MS)
    this.sharing.unref?.()
  }

  private replyQueueAvailable(): boolean {
    return this.options.kind === 'phone' && !!this.options.cloudflareOnly && this.standing === 'member' &&
      !!this.options.account?.who()?.user && this.outbox.available
  }

  private sharedReplyTarget(device: string, task: string): boolean {
    const report = this.remote.get(device)
    return report?.phoneReports === true && report.canAct === true &&
      report.tasks.some(item => item.key === task && item.mine && item.canSend === true)
  }

  private queuedReplyReadiness(device: string, task: string): 'ready' | 'wait' | 'denied' {
    if (!this.replyQueueAvailable()) return 'wait'
    if (!this.book?.get(device) || this.book.wasRemoved(device)) return 'denied'
    const role = this.book.trusted(device, this.now)?.role
    if ((role !== 'computer' && role !== 'server') || this.link?.state !== 'member' || this.link.welcome?.connection !== 'on' ||
        !this.online.has(device) || this.deviceSessions?.updateRequired(device) || !this.receivedReports.has(device) || this.taskRecoveries.has(device)) return 'wait'
    return this.sharedReplyTarget(device, task) ? 'ready' : 'denied'
  }

  canQueueReply(device: string, task: string): boolean {
    const role = this.book?.trusted(device, this.now)?.role
    const connected = this.link?.state === 'member' && this.link.welcome?.connection === 'on'
    return this.replyQueueAvailable() && !this.admissionDenied && (connected || this.link?.state === 'connecting') &&
      (role === 'computer' || role === 'server') && !this.deviceSessions?.updateRequired(device) && this.sharedReplyTarget(device, task)
  }

  queueReply(device: string, message: Extract<RemoteAct, { what: 'send-message' }>): Promise<void> {
    if (!this.canQueueReply(device, message.task)) throw new Error('This device is not accepting replies for that session.')
    return this.outbox.add(device, message, message.createdAt)
  }

  async sendReply(device: string, message: Extract<RemoteAct, { what: 'send-message' }>): Promise<RemoteReplyResult> {
    if (this.outbox.list(device, message.task).some(reply => reply.state !== 'failed')) {
      await this.queueReply(device, message)
      return 'waiting'
    }
    const action = { ...message, createdAt: message.createdAt ?? this.now }
    try {
      const delivery = await this.act(device, action)
      if (delivery !== 'sent' && delivery !== 'queued') throw new RemoteReplyRefused('Check the conversation for your message.')
      return delivery
    } catch (error) {
      const unconfirmed = error instanceof RemoteActionUnconfirmed || (error instanceof CourierError && error.code === 'later')
      if (!unconfirmed || !this.canQueueReply(device, action.task)) throw error
      await this.queueReply(device, action)
      return 'waiting'
    }
  }

  queuedReplies() {
    return this.replyOutbox().queued
  }

  replyOutbox(): ReplyOutboxSnapshot {
    if (!this.replyQueueAvailable()) return { queued: [], confirmations: [] }
    const known = ({ device }: { device: string }) => this.book?.get(device) && !this.book.wasRemoved(device)
    return { queued: this.outbox.list().filter(known), confirmations: this.outbox.confirmations().filter(known) }
  }

  cancelQueuedReply(device: string, id: string): Promise<void> {
    return this.outbox.remove(device, id)
  }

  /** Sends an action to the device that owns the task and waits for its receipt. */
  async act(device: string, act: RemoteAct): Promise<PhoneDelivery | undefined> {
    return (await this.requestAct(device, act)).delivery
  }

  async readPicture(device: string, task: string, picture: string, signal?: AbortSignal): Promise<string | null> {
    if (!pictureId(picture)) return null
    const allowed = () => !this.stopped && !signal?.aborted && this.canReadPhoneReport(device, { kind: 'session', task, view: 'chat' })
    return readChatPicture(allowed, async (offset, largeChunks, current) => {
      if (!current()) return null
      const binary = this.deviceSessions !== undefined
      const reply = await this.requestAct(device, { what: 'attachment-picture', task, picture, offset,
        ...(binary ? { binary: true, ...(largeChunks ? { largeChunks: true } : {}) } : {}) })
      return reply.picture
    })
  }

  private async requestAct(device: string, act: RemoteAct | PictureRead): Promise<ActResult> {
    if (this.standing !== 'member') throw new Error('This device is not one of your devices.')
    const pass = this.book?.trusted(device, this.now)
    if (!pass) throw new Error('That device is not one of yours now.')
    if (!this.online.has(device)) throw new Error(`${pass.name} is offline. It can be answered once it is back.`)
    const n = randomBytes(12).toString('base64url')
    const answered = new Promise<ActResult>((resolve, reject) => {
      const timer = setTimeout(() => this.takeActionReply(n)?.reject(new CourierError('later', `${pass.name} didn’t answer in time.`)), 15_000)
      timer.unref?.()
      const receiptProbe = probeActionReceipt(act.what, () => {
        if (this.asked.has(n)) void this.send(device, { kind: 'act-receipt', n }).catch(() => undefined)
      })
      this.asked.set(n, { device, name: pass.name, resolve, reject, timer, receiptProbe })
    })
    // The host's receipt confirms the result even if the relay reply is late.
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

  // ---- The courier ------------------------------------------------------------------------------------------------------

  /** Reuse the same authenticated summary request used when an approved computer comes online. */
  async refreshSessionSummaries(scheduled = false): Promise<void> {
    if (this.options.kind !== 'phone' || this.standing !== 'member' ||
      this.link?.state !== 'member' || this.link.welcome?.connection !== 'on') return
    const now = this.now
    await Promise.all([...this.online].map(async device => {
      if (this.deviceSessions?.updateRequired(device)) return
      const peer = this.book?.trusted(device, now)
      if (device === this.identity?.device || !peer || peer.role === 'phone' || this.taskRecoveries.has(device) || this.awaitingTaskReports.has(device)) return
      const snapshot = this.remote.get(device)
      const receivedAt = this.receivedReports.get(device)
      if (scheduled && snapshot?.deltaBase && receivedAt !== undefined) {
        const age = now - receivedAt
        if (age >= 0 && age < RECENT_TASK_REPORT_MS) return
      }
      const base = snapshot?.deltaBase && receivedAt !== undefined ? snapshot.at : undefined
      const pending = this.taskRefreshes.get(device)
      if (pending && pending.base === base) return pending.sent
      const refresh = { base, sent: this.wantTasks(device, { base }).catch(() => undefined) }
      this.taskRefreshes.set(device, refresh)
      await refresh.sent
      if (this.taskRefreshes.get(device) === refresh) this.taskRefreshes.delete(device)
    }))
  }

  queuesPhoneReports(device: string): boolean {
    // Cursor support was introduced after desktop and server hosts gained a report queue.
    return this.receivedReports.has(device) && this.remote.get(device)?.phoneChatChanges === true
  }

  async readPhoneReport(device: string, input: PhoneQuery, recent?: PhoneSessionReport): Promise<PhoneReport> {
    const query: PhoneQuery = input.kind === 'session' && input.view === 'chat' ? { ...input, longReplies: true, pictures: true } : input
    if (!this.canReadPhoneReport(device, query)) throw new Error('That report is unavailable.')
    const previous = query.kind === 'session' && !query.older && recent?.task === query.task ? recent : undefined
    const canRefresh = query.kind === 'session' && query.view === 'chat' && !query.older && this.remote.get(device)?.phoneChatChanges
    const since = canRefresh ? recentChatCursor(previous) : undefined
    const queue = canRefresh && previous?.queue?.messages.length ? previous.queue : undefined
    const request: PhoneQuery = query.kind === 'session'
      ? { ...query, ...chatReadOptions(since), ...(queue ? { queueToken: phoneQueueToken(queue) } : {}) } : query
    const n = randomBytes(12).toString('base64url')
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => this.finishPhoneRead(n), 15_000)
      timer.unref?.()
      this.phoneReads.set(n, { device, query, since, recent: since ? previous : undefined, queue, resolve, reject, timer })
      void this.send(device, { kind: 'phone-read', n, at: this.now, query: request }).catch(() => this.finishPhoneRead(n))
    })
  }

  followChat(device: string, task: string, recent: PhoneSessionReport | undefined, update: (event: ChatFollowEvent) => void): (() => void) | undefined {
    const query = { kind: 'session', task, view: 'chat', longReplies: true } as const
    const token = randomBytes(12).toString('base64url')
    const allowed = () => !this.stopped && !!this.options.cloudflareOnly && this.remote.get(device)?.chatFollow === true && this.canReadPhoneReport(device, query)
    const decode = (value: unknown, since: ChatCursor | null) =>
      isPhoneReport(value, query, since) && value.kind === 'session' ? value : undefined
    if (this.chatFollower.open({ token, device, task, pictures: true, allowed, decode, update }, recent)) return () => this.chatFollower.close(token)
  }

  private canReadPhoneReport(device: string, query: PhoneQuery): boolean {
    const role = this.book?.trusted(device, this.now)?.role
    if (this.options.kind !== 'phone' || this.standing !== 'member' || this.link?.state !== 'member' ||
      this.link.welcome?.connection !== 'on' || (role !== 'computer' && role !== 'server') || !this.online.has(device) ||
      !this.receivedReports.has(device) || this.taskRecoveries.has(device)) return false
    const snapshot = this.remote.get(device)
    return !!snapshot?.phoneReports && (query.kind === 'usage' || snapshot.tasks.some(task =>
      task.key === query.task && (task.mine || task.canRead === true)))
  }

  private finishPhoneRead(n: string, report?: PhoneReport, expired = false): void {
    const read = this.phoneReads.get(n)
    if (!read) return
    this.phoneReads.delete(n)
    clearTimeout(read.timer)
    if (report) read.resolve(report)
    else read.reject(new Error(expired ? REQUEST_TIME_ERROR : 'That report is unavailable.'))
  }

  private cancelPhoneReads(): void {
    for (const n of this.phoneReads.keys()) this.finishPhoneRead(n)
  }

  private checkPhoneRequests(): void {
    this.chatFollower.check()
    for (const [n, read] of this.phoneReads) {
      if (!this.canReadPhoneReport(read.device, read.query)) this.finishPhoneRead(n)
    }
    if (this.stopped) return
    const connected = this.standing === 'member' && this.link?.state === 'member' && this.link.welcome?.connection === 'on'
    for (const [n, action] of this.asked) {
      const trusted = this.book?.trusted(action.device, this.now)
      if (connected && this.online.has(action.device) && trusted) {
        action.receiptProbe?.reconnect()
        continue
      }
      if (trusted && this.standing === 'member' && this.link?.state !== 'off' && this.link?.state !== 'refused' &&
          this.receiptResumePeers.has(action.device) && action.receiptProbe?.waitForReconnect()) continue
      this.takeActionReply(n)?.reject(new RemoteActionUnconfirmed(action.name))
    }
  }

  private clearTaskRecovery(device: string): void {
    clearTimeout(this.taskRecoveries.get(device)?.timer)
    this.taskRecoveries.delete(device)
  }

  private clearTaskSync(): void {
    this.taskRefreshes.clear()
    this.receivedReports.clear()
    for (const device of this.awaitingTaskReports.keys()) this.clearAwaitingTaskReport(device)
    for (const device of this.taskRecoveries.keys()) this.clearTaskRecovery(device)
  }

  private clearAwaitingTaskReport(device: string): void {
    clearTimeout(this.awaitingTaskReports.get(device)?.timer)
    this.awaitingTaskReports.delete(device)
  }

  private acceptTaskReport(report: DeviceTasks, replyReceipts?: ReplyReceiptMatch[]): void {
    const { device, at } = report
    this.clearTaskRecovery(device)
    this.clearAwaitingTaskReport(device)
    if (!this.receivedReports.has(device) || this.remote.get(device)?.at !== at) this.receivedReports.set(device, this.now)
    this.remote.set(device, report)
    this.taskReadiness?.taskReport()
    this.outbox.wake(device, replyReceipts)
    this.checkPhoneRequests()
    this.emit('changed')
  }

  private recoverTaskReport(device: string, at: number, firstReport = false): void {
    this.clearAwaitingTaskReport(device)
    const current = this.taskRecoveries.get(device)
    if (current) {
      current.at = Math.max(current.at, at)
      if (!firstReport) current.firstReport = undefined
      return
    }
    if (!this.online.has(device)) return
    const recovery: TaskRecovery = { at, ...(firstReport ? { firstReport: true } : {}) }
    this.taskRecoveries.set(device, recovery)
    this.checkPhoneRequests()
    this.emit('changed')
    let retryMs = TASK_REPORT_RETRY_MS
    const request = () => {
      if (this.taskRecoveries.get(device) !== recovery) return
      if (!this.online.has(device) || !this.book?.trusted(device, this.now)) { this.clearTaskRecovery(device); return }
      void this.wantTasks(device).catch(() => undefined).finally(() => {
        if (this.taskRecoveries.get(device) !== recovery) return
        recovery.timer = setTimeout(request, retryMs)
        recovery.timer.unref?.()
        retryMs = Math.min(retryMs * 2, TASK_REPORT_MAX_RETRY_MS)
      })
    }
    request()
  }

  private setPeerOnline(device: string, online: boolean): void {
    if (online) {
      this.online.add(device)
      if (this.book?.get(device)) void this.greet(device)
    } else {
      this.online.delete(device)
      this.deviceSessions?.disconnect(device)
      this.taskDelivery.suspend(device)
      if (!this.options.cloudflareOnly || this.options.kind !== 'phone') this.remote.delete(device)
      this.receivedReports.delete(device)
      this.clearAwaitingTaskReport(device)
      this.clearTaskRecovery(device)
      this.taskRefreshes.delete(device)
    }
  }

  private wire(link: CourierLink): void {
    link.on('state', state => {
      this.taskReadiness?.linkChanged(state)
      if (link.state !== 'member') {
        this.pairingApproval.cancel()
        this.outgoingInvite = undefined
        if (this.options.cloudflareOnly && this.adding && ['joining', 'confirm', 'adding'].includes(this.adding.stage)) {
          this.adding.stage = 'failed'
          this.adding.message = 'The connection was interrupted. Create a new invitation.'
        }
        this.online.clear()
        this.deviceSessions?.disconnect()
        this.taskDelivery.suspend()
        if (link.state !== 'connecting' || !this.options.cloudflareOnly || this.options.kind !== 'phone') this.remote.clear()
        this.clearTaskSync()
        this.checkPhoneRequests()
      }
      if (this.invitation?.joining && (link.state === 'connecting' || link.state === 'refused' || link.state === 'off')) {
        this.invitation = undefined
        this.problem = 'The invitation connection closed. Show a new QR code on your computer.'
      }
      this.emit('changed')
    })
    link.on('welcome', (welcome) => void this.welcomed(welcome.member, !!welcome.first, !!welcome.group, welcome.online, welcome.owner))
    link.on('refused', (refused) => {
      this.problem = refused.message
      this.emit('changed')
    })
    link.on('online', (device, online) => {
      this.setPeerOnline(device, online)
      this.checkPhoneRequests()
      this.emit('changed')
    })
    link.on('presence', devices => {
      const book = this.book
      if (!book || this.link !== link || this.standing !== 'member' || link.state !== 'member' || link.welcome?.connection !== 'on') return
      const connected = new Set(devices.filter(device => device.online).map(device => device.device))
      let changed = false
      // Keep presence hints that arrive ahead of the signed book.
      for (const device of new Set([...this.online, ...connected])) {
        if (device === this.identity?.device) continue
        const online = connected.has(device)
        if (this.online.has(device) === online) continue
        this.setPeerOnline(device, online)
        if (book.get(device)) changed = true
      }
      if (changed) {
        this.checkPhoneRequests()
        this.emit('changed')
      }
    })
    link.on('box', (box) => void this.received(box).catch(() => undefined))
    // Removed at a computer of the person's, or their devices started again from another computer.
    link.on('forgotten', () => { if (!this.options.cloudflareOnly) this.letGo() })
    link.on('room-peer', (room) => {
      if (this.code?.room === room) { this.code.joined = true; this.emit('changed') }
      const current = this.adding
      if (!this.outgoingInvite || this.outgoingInvite.joined || current?.room !== room || !current.adding) return
      this.outgoingInvite = { ...this.outgoingInvite, joined: true }
      link.say({ t: 'room-say', room, data: current.adding.open() })
      this.emit('changed')
    })
    link.on('room-say', (room, data) => this.roomSaid(room, data))
    link.on('room-closed', (room, reason) => {
      if (this.invitation?.room === room) {
        this.invitation = undefined
        this.problem = reason === 'expired' ? 'This invitation expired. Show a new QR code on your computer.' : 'The invitation closed. Show a new QR code on your computer.'
        this.emit('changed')
        return
      }
      if (this.code?.room === room) return this.codeEnded(reason === 'expired' ? undefined : 'That code was used or closed. Here is a new one.')
      if (this.adding?.room === room && this.adding.stage !== 'added' && this.adding.stage !== 'failed') {
        this.pairingApproval.cancel()
        this.outgoingInvite = undefined
        this.adding.stage = 'failed'
        this.adding.message = reason === 'expired' ? 'The code ran out of time. Show a new one on the other device.' : 'The other device closed its code.'
        this.emit('changed')
      }
    })
  }

  private async welcomed(member: boolean, first: boolean, group: boolean, online: string[], owner?: string): Promise<void> {
    const identity = this.identity!
    this.deviceSessions?.disconnect()
    this.clearTaskSync()
    this.taskDelivery.suspend()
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
      this.book = Book.start(identity, this.options.name().slice(0, 60) || 'Computer', undefined, this.now)
      this.standing = 'member'
      this.problem = undefined
      this.remote.clear()
      await this.saveBook()
    } else if (member && (this.code && !this.code.joining.finished || this.invitation?.joining && !this.invitation.joining.finished)) {
      // Added a moment ago: the welcome with the book is on its way through the room.
    } else if (member && !this.book?.get(identity.device)) {
      this.problem = 'This device lost its list. Remove it from the computer that manages your devices, then pair it again.'
    } else if (!member && this.standing === 'member' && !this.code) {
      // The courier no longer knows this device: it was removed while it was off, or the devices started again elsewhere.
      this.letGo()
    }
    if (this.link?.welcome?.connection !== 'on') this.remote.clear()
    this.checkPhoneRequests()
    if (member && this.standing === 'member') {
      for (const device of online) if (this.book?.trusted(device, this.now)) void this.greet(device)
      await this.renew()
      this.tasksChanged()
    }
    this.checkPhoneRequests()
    this.emit('changed')
  }

  private roomSaid(room: string, data: string, from = this.link): void {
    const invited = this.invitation?.room === room && (this.invitation.link ?? this.link) === from ? this.invitation.joining : undefined
    const joining = invited ?? (this.code?.room === room ? this.code.joining : undefined)
    if (joining) {
      const outcome = joining.receive(data)
      if (outcome.result) {
        void this.joined(room, outcome.result, outcome.say).catch(() => {
          if (!this.options.cloudflareOnly) this.letGo()
          this.problem = 'This phone could not complete pairing. Ask for a fresh invitation.'
          this.emit('changed')
        })
        return
      }
      if (outcome.say) from?.say({ t: 'room-say', room, data: outcome.say })
      if (outcome.failed) {
        from?.say({ t: 'room-close', room })
        if (invited) {
          this.stopInvitation()
          this.problem = 'Could not finish pairing. Show a new QR code on your computer.'
          this.emit('changed')
          return
        }
        return this.codeEnded(outcome.failed)
      }
      return
    }
    const current = this.adding
    if (current?.room !== room || !current.adding) return
    const outcome = current.adding.receive(data)
    if (outcome.say) this.link?.say({ t: 'room-say', room, data: outcome.say })
    if (outcome.failed) {
      this.outgoingInvite = undefined
      current.stage = 'failed'
      current.message = outcome.failed
      this.link?.say({ t: 'room-close', room })
    } else if (outcome.result === 'done') {
      this.outgoingInvite = undefined
      current.stage = 'added'
      this.link?.say({ t: 'room-close', room })
    } else if (outcome.result) {
      this.outgoingInvite = undefined
      current.candidate = outcome.result
      current.stage = 'confirm'
    }
    this.emit('changed')
  }

  /** This device was added: its book starts from the computer that added it. */
  private async joined(room: string, welcome: Welcome, confirmation?: string): Promise<void> {
    const book = Book.joined(this.identity!.device, welcome.adder, welcome.book, this.now)
    const attempt = this.invitation
    const pairing = attempt?.link
    const link = pairing ?? this.link
    const me = book?.trusted(this.identity!.device, this.now)
    const credential = pairing && me ? acceptRelayPass(welcome.relayPass, welcome.adder, me, this.now) : undefined
    this.codeWanted = false
    this.code = undefined
    this.invitation = undefined
    clearTimeout(attempt?.timer)
    if (!book || link?.welcome?.owner !== welcome.adder.device || (pairing &&
        (!credential || credential.account !== this.options.account?.who()?.user ||
          this.book?.allowsRecovery(welcome.book, welcome.adder, credential.account, new URL(relayHttp(this.options.courier)).origin, this.now) === false))) {
      link?.say({ t: 'room-close', room })
      pairing?.stop()
      this.problem = 'The computer’s answer didn’t hold. Show a new code and try again.'
      this.emit('changed')
      return
    }
    const version = this.bookVersion
    try { await this.saveBook(book, credential) } catch (error) { pairing?.stop(); throw error }
    if (this.bookVersion !== version) { pairing?.stop(); return }
    this.book = book
    this.relayPass = credential
    this.admissionDenied = false
    this.recoveryNotice = undefined
    this.standing = 'member'
    this.problem = undefined
    if (confirmation) link?.say({ t: 'room-say', room, data: confirmation })
    link?.say({ t: 'room-close', room })
    if (pairing) {
      pairing.stop()
      this.keys.clear()
      this.deviceSessions?.disconnect()
      this.link?.start()
    }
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

  private async send(device: string, note: Note, timeout?: number, replayTaskUpdate = false): Promise<void> {
    const book = this.book
    const identity = this.identity
    const link = this.link
    const welcome = link?.welcome
    const pass = book?.trusted(device, this.now)
    if (!pass || !identity || this.link?.state !== 'member' || this.link.welcome?.connection !== 'on') {
      throw new Error('Remote access to this device is unavailable.')
    }
    const keep = note.kind === 'book'
    const sessions = this.deviceSessions
    if (!keep && sessions && !sessions.channel(device)) {
      await sessions.wait(device)
      if (this.stopped || this.link !== link || this.link?.welcome !== welcome || this.book !== book ||
          !book?.trusted(device, this.now)) throw new CourierError('later', 'The secure device connection is reconnecting.')
    }
    const seal = (message: Note, previous?: Box): Box => {
      const channel = sessions?.channel(device)
      if (channel) return channel.seal(Buffer.from(JSON.stringify(message)))
      if (sessions && !keep) {
        if (sessions.updateRequired(device)) throw new Error(`Update Togle on ${pass.name} to reconnect.`)
        throw new CourierError('later', 'The secure device connection is reconnecting.')
      }
      return previous ?? lock(this.keyFor(pass), identity.device, device, message)
    }
    const transmit = async (box: Box) => {
      const link = this.link
      if (link?.state !== 'member' || link.welcome?.connection !== 'on') {
        throw new Error('Remote access to this device is unavailable.')
      }
      await link.request({ t: 'send', box, keep }, timeout)
    }
    if (replayTaskUpdate && this.options.cloudflareOnly && isTaskDeliveryNote(note)) {
      const canAct = this.actOnThis
      const allowed = () => this.book === book && this.identity === identity && !this.stopped && this.standing === 'member' &&
        this.actOnThis === canAct && this.online.has(device) && book?.trusted(device, this.now)?.role === pass.role
      return this.taskDelivery.send(device, (delivery, previous) => seal(delivery ? { ...note, delivery } : note, previous), transmit, allowed)
    }
    return transmit(seal(note))
  }

  private bookNote(pass: Pass): Extract<Note, { kind: 'book' }> {
    return {
      kind: 'book', book: this.book!.for(pass), ...(this.options.kind === 'phone' ? TASK_SYNC_FEATURES : {}),
      ...(this.deviceSessions ? { noise: 1 } : {}),
      ...(this.options.cloudflareOnly ? { ...TASK_DELIVERY_FEATURES, actionReceiptResume: true } : {}),
    }
  }

  private wantTasks(device: string, request: Pick<TaskListRequest, 'greeting' | 'base' | 'resume'> = {}): Promise<void> {
    const phone = this.options.kind === 'phone'
    const checks = phone && this.options.cloudflareOnly && !this.receivedReports.has(device) ? this.outbox.receiptChecks(device) : []
    return this.send(device, { kind: 'want', at: this.now, ...(phone ? TASK_SYNC_FEATURES : {}), ...request,
      ...(checks.length ? { replyChecks: checks } : {}) },
      this.options.cloudflareOnly ? TASK_REPORT_WAIT_MS : undefined)
  }

  /** A device came online (or this one did): it gets this device's book, its tasks when it may see them, and a wish for its own. */
  private async greet(device: string): Promise<void> {
    const pass = this.book?.trusted(device, this.now)
    if (!pass) return
    try {
      this.deviceSessions?.greet(device)
      const book = this.send(device, this.bookNote(pass))
      if (this.deviceSessions?.updateRequired(device)) { await book; return }
      if (this.options.cloudflareOnly && this.options.kind === 'phone') {
        if (pass.role === 'phone' || this.awaitingTaskReports.has(device) || this.taskRecoveries.has(device)) {
          await book
          return
        }
        const cached = this.remote.get(device)
        let resume: TaskResumeRequest | undefined
        const send = () => this.wantTasks(device, { greeting: true, ...(resume ? { resume } : {}) })
        if (!this.receivedReports.has(device)) {
          if (cached?.deltaBase) {
            const { deltaBase: _deltaBase, ...snapshot } = cached
            resume = taskResumeRequest(snapshot)
          }
          this.awaitingTaskReports.set(device, waitForTaskReport(() => this.recoverTaskReport(device, 0, !resume), resume, send))
        }
        await Promise.allSettled([book, send()])
        return
      }
      await book
      if (pass.role !== 'server' && this.options.tasks) await this.sendTasks(pass)
      await this.wantTasks(device)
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

  private async sendTasks(pass: Pass, updated?: TaskView[]): Promise<void> {
    const phone = pass.role === 'phone'
    const list = phone && !this.pilotChoicesOn() ? [] : updated ?? await this.localTasks()
    const choices = this.pilotChoicesOn()
    const tasks = phone ? sharePhoneTasks(choices ? list : []) : shareTasks(list, this.now, choices)
    const report = { tasks, ...(phone ? {} : { canAct: this.actOnThis }) }
    const snapshot = JSON.stringify(report)
    if (updated && this.shared.get(pass.device) === snapshot) return
    await this.send(pass.device, { kind: 'tasks', ...report, at: this.now }, this.options.cloudflareOnly ? TASK_REPORT_WAIT_MS : undefined, !!updated)
    this.shared.set(pass.device, snapshot)
  }

  private pilotChoicesOn(): boolean {
    return this.options.kind === 'computer' && this.options.phonePilot === true && this.actOnThis
      && path.isAbsolute(this.options.pilotFolder ?? '')
  }

  private async localTasks(): Promise<TaskView[]> {
    const tasks = await this.options.tasks!.list()
    const folder = this.options.pilotFolder
    if (!this.options.phonePilot || folder === undefined) return tasks
    if (!path.isAbsolute(folder)) return []
    const workspace = path.resolve(folder)
    return tasks.filter(task => path.isAbsolute(task.folder) && path.resolve(task.folder) === workspace)
  }

  private async shareTasks(): Promise<void> {
    if (this.standing !== 'member' || !this.options.tasks) return
    const list = await this.localTasks()
    for (const device of this.online) {
      const pass = this.book?.trusted(device, this.now)
      // A server only runs agents: it doesn't see the person's other devices.
      if (pass && pass.role !== 'server') await this.sendTasks(pass, list).catch(() => undefined)
    }
  }

  private async renew(): Promise<void> {
    if (this.standing !== 'member' || !this.book || !this.identity || this.options.kind !== 'computer') return
    const renewed = this.book.renew(this.identity, this.now)
    if (!renewed.length) return
    await this.saveBook()
    await this.sendBookToAll()
    this.emit('changed')
  }

  private receiveTaskReport(pass: Pass, note: TaskDeliveryNote): void {
    switch (note.kind) {
      case 'tasks': {
        if (pass.role === 'phone' || !Array.isArray(note.tasks) || !Number.isFinite(note.at) || note.at < 0) return
        const previous = this.receivedReports.has(pass.device) ? this.remote.get(pass.device) : undefined
        const recovery = this.taskRecoveries.get(pass.device)
        if (note.at < Math.max(previous?.at ?? 0, recovery?.at ?? 0)) return
        const snapshot = readTaskSnapshot(note.tasks)
        // Older hosts can supply the first list even if it cannot serve as a base for changes.
        if (recovery && !recovery.firstReport && (!snapshot.deltaBase || !taskReportTime(note.at))) return
        this.acceptTaskReport({
          device: pass.device, name: pass.name, role: pass.role, online: true, at: note.at, tasks: snapshot.tasks,
          ...(snapshot.deltaBase && taskReportTime(note.at) ? { deltaBase: true } : {}),
          ...(typeof note.canAct === 'boolean' ? { canAct: note.canAct } : {}),
          ...(note.phoneReports === true ? { phoneReports: true } : {}),
          ...(note.phoneReports === true && typeof note.agentUsage === 'boolean' ? { agentUsage: note.agentUsage } : {}),
          ...(note.phoneReports === true && isPhoneAccessLevel(note.phoneAccessViaManager)
            ? { phoneAccessViaManager: note.phoneAccessViaManager } : {}),
          ...(note.phoneReports === true && note.phoneChatChanges === true ? { phoneChatChanges: true } : {}),
          ...(note.phoneReports === true && note.chatFollow === true ? { chatFollow: true } : {}),
        }, note.replyReceipts)
        return
      }
      case 'task-changes': {
        if (this.options.kind !== 'phone' || pass.role === 'phone' || !taskReportTime(note.at) ||
          !taskReportTime(note.base) || note.at <= note.base) return
        const resumed = note.resume !== undefined
        if (resumed && (!this.online.has(pass.device) ||
            !matchesTaskResume(note.resume, this.awaitingTaskReports.get(pass.device)?.resume, note.base))) return
        const previous = resumed || this.receivedReports.has(pass.device) ? this.remote.get(pass.device) : undefined
        if (previous && note.at <= previous.at) return
        if (!validTaskChanges(note)) return this.recoverTaskReport(pass.device, previous?.at ?? 0)
        if (!previous?.deltaBase || previous.at !== note.base || this.taskRecoveries.has(pass.device))
          return this.recoverTaskReport(pass.device, note.at)
        const merged = applyTaskChanges(previous.tasks, note)
        const snapshot = merged && readTaskSnapshot(merged)
        if (!snapshot?.deltaBase) return this.recoverTaskReport(pass.device, previous.at)
        this.acceptTaskReport({ ...previous, ...snapshot, name: pass.name, role: pass.role, online: true, at: note.at }, note.replyReceipts)
        return
      }
      case 'tasks-current': {
        if (this.options.kind !== 'phone' || pass.role === 'phone' || !this.online.has(pass.device) ||
            !taskReportTime(note.at)) return
        const pending = this.awaitingTaskReports.get(pass.device)?.resume
        const cached = this.remote.get(pass.device)
        if (cached && note.at > cached.at && matchesTaskResume(note.resume, pending, cached.at))
          this.acceptTaskReport({ ...cached, name: pass.name, role: pass.role, online: true, at: note.at }, note.replyReceipts)
        return
      }
    }
  }

  private async received(box: Box): Promise<void> {
    if (!this.identity || box.to !== this.identity.device || this.standing !== 'member') return
    const link = this.link
    const welcome = link?.welcome
    const book = this.book
    if (!book || link?.state !== 'member' || welcome?.connection !== 'on') return
    const trusted = book.trusted(box.from, this.now)
    const pass = trusted ?? book.ownerPass(box.from)
    if (!pass) return
    let note: Note
    let protectedBySession = false
    try {
      const plain = trusted && this.deviceSessions?.open(box)
      protectedBySession = !!plain
      note = plain ? readDeviceNote<Note>(plain) : unlock<Note>(this.keyFor(pass), box)
    } catch { return }
    if (!note || typeof note !== 'object' || (!trusted && note.kind !== 'book')) return
    if (isSessionNote(note)) {
      if (trusted && this.deviceSessions) await this.deviceSessions.receive(pass.device, note, protectedBySession)
      return
    }
    if (this.deviceSessions && !protectedBySession && note.kind !== 'book') return
    if (note.kind === 'task-delivery-ack') {
      if (this.options.cloudflareOnly) this.taskDelivery.confirm(pass.device, note.delivery)
      return
    }
    if (isTaskDeliveryNote(note)) {
      if (!this.options.cloudflareOnly || note.delivery === undefined) return this.receiveTaskReport(pass, note)
      const receipt = this.taskDelivery.receive(pass.device, note.delivery)
      if (!receipt) return
      if (receipt.first) this.receiveTaskReport(pass, note)
      const report = this.remote.get(pass.device)
      const current = this.receivedReports.has(pass.device) && report?.deltaBase && report.at === note.at
      void this.send(pass.device, { kind: 'task-delivery-ack', delivery: receipt.delivery, ...(current ? { appliedAt: note.at } : {}) })
        .catch(() => undefined)
      return
    }
    switch (note.kind) {
      case 'pair-decision':
        if (this.options.cloudflareOnly && book.manages(pass.device)) this.pairingApproval.receive(note)
        return
      case 'book': {
        const newlyTrusted: string[] = []
        const changed = book.merge(note.book, this.now, newlyTrusted)
        if (book.wasRemoved(this.identity.device)) return this.letGo()
        if (this.options.cloudflareOnly && note.actionReceiptResume === true && book.trusted(pass.device, this.now)) this.receiptResumePeers.add(pass.device)
        else this.receiptResumePeers.delete(pass.device)
        if (changed) this.taskDelivery.forgetRemoved(device => book.wasRemoved(device))
        if (book.trusted(pass.device, this.now)) this.deviceSessions?.observeBook(pass.device, note.noise === 1)
        if (this.options.cloudflareOnly && !this.deviceSessions && this.online.has(pass.device) && book.trusted(pass.device, this.now))
          this.taskDelivery.advertise(pass.device, note.taskDelivery === 2)
        if (changed) for (const device of this.remote.keys()) {
          if (!book.wasRemoved(device)) continue
          this.remote.delete(device)
          this.deviceSessions?.disconnect(device)
          this.receivedReports.delete(device)
          this.clearAwaitingTaskReport(device)
        }
        if (changed) for (const device of new Set([...this.outbox.list(), ...this.outbox.confirmations()].map(reply => reply.device))) {
          if (book.wasRemoved(device)) void this.outbox.discard(device).catch(() => undefined)
        }
        const me = book.trusted(this.identity.device, this.now)
        const incoming = this.options.cloudflareOnly && me && book.manages(pass.device) ? acceptRelayPass(note.relayPass, pass, me, this.now) : undefined
        const credential = incoming?.account === this.options.account?.who()?.user ? incoming : undefined
        if (!changed && !credential) return
        const onlineAdditions = newlyTrusted.filter(device => device !== this.identity?.device && this.online.has(device))
        this.checkPhoneRequests()
        await this.saveBook(undefined, credential ?? this.relayPass)
        if (credential) this.relayPass = credential
        if (this.book === book && this.link === link && link.state === 'member' && link.welcome === welcome) {
          for (const device of onlineAdditions) {
            if (this.online.has(device) && !this.receivedReports.has(device)) void this.greet(device)
          }
        }
        this.emit('changed')
        return
      }
      case 'want':
        if (pass.role !== 'server' && this.options.tasks) await this.sendTasks(pass).catch(() => undefined)
        return
      case 'act':
        await this.actOn(pass, note)
        return
      case 'act-receipt':
        if (pass.role !== 'server' && this.actOnThis && this.link?.welcome?.connection === 'on' && this.online.has(pass.device) &&
            this.actionReceipts.has(pass.device, note.n, this.now)) {
          await this.send(pass.device, { kind: 'acted', n: note.n, ok: true, at: this.now }).catch(() => undefined)
        }
        return
      case 'acted': {
        const waiter = this.asked.get(note.n)
        if (!waiter || waiter.device !== pass.device) return
        this.takeActionReply(note.n)
        if (note.ok) waiter.resolve({ delivery: note.delivery, picture: note.picture })
        else waiter.reject(new RemoteReplyRefused(note.message ?? 'It wasn’t done.'))
        return
      }
      case 'chat-update':
      case 'chat-ended':
        this.chatFollower.receive(pass.device, note)
        return
      case 'phone-report': {
        const read = this.phoneReads.get(note.n)
        if (!read || read.device !== pass.device) return
        const allowed = this.canReadPhoneReport(pass.device, read.query)
        const report = allowed ? decodePhoneReport(note.report, read.query, read.since, read.queue) : undefined
        if (!report)
          return this.finishPhoneRead(note.n, undefined, allowed && note.error === 'request-time')
        if (report.kind !== 'session') return this.finishPhoneRead(note.n, report)
        try {
          const current = fillRecentReport(report, read.recent)
          const cached = read.recent
          if (cached && shouldKeepCachedChatRows(current, cached)) {
            return this.finishPhoneRead(note.n, { ...current, activity: cached.activity, history: cached.history })
          }
          this.finishPhoneRead(note.n, current)
        } catch { this.finishPhoneRead(note.n) }
        return
      }
    }
  }

  /** This host checks the sending device's role and the current request before acting. */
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

  private async canDispatch(pass: Pass, note: Extract<Note, { kind: 'act' }>): Promise<boolean> {
    const at = note.at
    const link = this.link
    if (!this.actOnThis || link?.state !== 'member') return false
    if (!await this.rememberAction(pass.device + ':' + note.n, at + ACT_FRESH_MS)) return false
    const listed = await link.request({ t: 'devices' }).catch(() => undefined)
    if (!requestIsFresh(at, this.now, ACT_FRESH_MS)) throw new Error(REQUEST_TIME_ERROR)
    return this.actOnThis && this.standing === 'member' && link.state === 'member' && link.welcome?.connection === 'on'
      && this.online.has(pass.device) && this.book?.trusted(pass.device, this.now)?.role === pass.role
      && !!listed?.devices?.some(device => device.device === pass.device && device.kind === pass.role && device.online)
  }

  private async actOn(pass: Pass, note: Extract<Note, { kind: 'act' }>): Promise<void> {
    const act = note.act
    const answer = (ok: boolean, message?: string): Promise<void> => {
      if (ok && canRecoverActionReceipt(act.what)) this.actionReceipts.remember(pass.device, note.n, note.at + ACT_FRESH_MS)
      return this.send(pass.device, { kind: 'acted', n: note.n, ok, ...(message ? { message } : {}), at: this.now }).catch(() => undefined)
    }
    if (typeof note.n !== 'string' || !note.n.length || note.n.length > 40 || !Number.isFinite(note.at)) return
    if (pass.role === 'server') return answer(false, 'A server only runs agents. It can’t act on your other devices.')
    if (!requestIsFresh(note.at, this.now, ACT_FRESH_MS)) {
      if (this.seen.has(`${pass.device}:${note.n}`)) return
      return answer(false, REQUEST_TIME_ERROR)
    }
    if (pass.role === 'phone' && act?.what !== 'reply-choice') return answer(false, 'A phone can only select an answer to a Codex question.')
    if (!this.actOnThis) return answer(false, `${this.book?.get(this.identity!.device)?.name ?? 'That computer'} doesn’t take answers from other devices right now.`)
    if (act?.what === 'reply-choice' && !this.pilotChoicesOn()) return answer(false, 'This computer is not accepting remote answers to Codex questions.')
    const tasks = this.options.tasks
    if (!tasks || !act || typeof act.task !== 'string') return answer(false, 'That task is not here.')
    try {
      const task = (await this.localTasks()).find((item) => item.key === act.task)
      if (!await this.canDispatch(pass, note)) return answer(false, 'Remote access to this task is unavailable.')
      let what: string
      if (act.what === 'reply-choice') {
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
      else if (act.what === 'refuse') {
        const request = task.pending.find((item) => item.id === act.request)
        if (!request || request.kind === 'question') return answer(false, 'That request was answered already.')
        tasks.answer(task.key, request.id, 'refuse')
        what = `Refused ${request.command ?? 'a change'} in ${task.title}`
      } else if (act.what === 'stop') {
        await tasks.stop(task.key)
        what = `Stopped ${task.title}`
      } else if (act.what === 'end-commands') {
        await tasks.endCommands(task.key)
        what = `Ended the commands of ${task.title}`
      } else return answer(false, 'From another device, a task can be refused or stopped.')
      const record: ActedHere = { at: this.now, device: pass.device, name: pass.name, what }
      this.acted = [record, ...this.acted].slice(0, 50)
      await this.options.store.write(FILES.acted, this.acted).catch(() => undefined)
      this.emit('acted', record)
      this.tasksChanged()
      this.emit('changed')
      await answer(true)
    } catch (error) {
      await answer(false, (error as Error).message)
    }
  }

  // ---- Keeping --------------------------------------------------------------------------------------------------------------

  /** This device is no longer one of the person's devices: what it knew of them goes. Its own keys stay. */
  private letGo(): void {
    if (this.standing !== 'removed') this.removedDevice = this.identity?.device
    this.actionReceipts.clear()
    this.receiptResumePeers.clear()
    this.bookVersion++
    this.standing = 'removed'
    this.book = undefined
    this.recoveryNotice = undefined
    this.stopInvitation()
    this.relayPass = undefined
    this.code = undefined
    this.codeWanted = false
    this.remote.clear()
    this.taskDelivery.clear()
    this.clearTaskSync()
    this.shared.clear()
    this.online.clear()
    this.keys.clear()
    this.deviceSessions?.disconnect()
    if (this.outbox.list().length || this.outbox.confirmations().length) void this.outbox.discard().catch(() => undefined)
    this.checkPhoneRequests()
    this.problem = undefined
    void this.saveBook().catch(() => undefined)
    this.emit('changed')
  }

  private async saveBook(joining?: Book, credential: unknown = this.relayPass): Promise<void> {
    const book = joining ?? this.book
    const value = { standing: joining ? 'member' : this.standing, ...(book ? { book: book.data() } : {}),
      ...(!joining && this.standing === 'removed' && this.removedDevice ? { removedDevice: this.removedDevice } : {}),
      ...(credential ? { relayPass: credential } : {}) }
    const saved = this.savingBook.then(() => this.options.store.write(FILES.book, value))
    this.savingBook = saved.catch(() => undefined)
    await saved
  }

  private async until(check: () => boolean, ms: number): Promise<void> {
    const began = Date.now()
    while (!check()) {
      if (Date.now() - began > ms) throw new CourierError('later', 'The device connection timed out. Try again.')
      await new Promise((resolve) => setTimeout(resolve, 50))
    }
  }
}
