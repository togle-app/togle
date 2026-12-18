// Reach in the app: where it keeps its keys and book (encrypted by the system's keystore), what the window may ask of it,
// and when it is enabled. Installed beta builds use the account-restricted hosted relay.
import { app, BrowserWindow, clipboard, dialog, safeStorage, systemPreferences } from 'electron'
import os from 'node:os'
import { setupRequest } from '@shared/agent-setup'
import { codexLoginRequest } from '@shared/codex-login'
import { realpath } from 'node:fs/promises'
import { desktopHandoff, type ReachState, type RemoteAct, type RemoteGroupChange } from '@shared/reach'
import { paneId, terminalRequest } from '@shared/remote-terminal'
import { attachmentId, type FileInput } from '@shared/remote-attachments'
import type { ConversationTiming, SessionReadResult } from '@shared/reach-timing'
import { readSecret, writeSecret } from '../storage'
import { DEVICE_ACCESS_FILES, Reach, type ReachStore, type ReachTasks } from './reach'
import type { StudioAccount } from './studio-account'
import { betaBuild, devBuild, customRelay } from '../release-channel'
import { hostedCloudflareRelay } from './cloudflare'
import { logReachTiming } from './timing'
import { OUTBOX_FILE } from '@shared/reply-outbox'
import { canReviewApproval } from '@shared/remote-approval'
import { DEVICE_SESSION_PEERS_FILE } from '@shared/device-sessions'
import { START_RECEIPTS_FILE } from './start-receipts'

export function reachConfig(): { courier: string } | undefined {
  if (devBuild || (app.isPackaged && customRelay)) return customRelay ? { courier: customRelay } : undefined
  if (app.isPackaged) return betaBuild ? { courier: hostedCloudflareRelay } : undefined
  try {
    const url = new URL(process.env.TOGLE_COURIER ?? '')
    const loopback = ['localhost', '127.0.0.1', '[::1]'].includes(url.hostname)
    const allowed = loopback ? ['ws:', 'wss:'].includes(url.protocol) : url.protocol === 'wss:' && url.hostname.endsWith('.togle.app')
    if (allowed && url.pathname === '/v1' && !url.username && !url.password && !url.search && !url.hash) return { courier: url.href }
  } catch { /* no valid development endpoint configured */ }
  return undefined
}

/** A real keystore: not Linux's basic_text fallback, whose key is the same on every computer. */
const keystore = (): boolean => safeStorage.isEncryptionAvailable() && (process.platform !== 'linux' || safeStorage.getSelectedStorageBackend?.() !== 'basic_text')

const store: ReachStore = {
  read: async <T>(name: string) => (keystore() ? await readSecret<T>(`${name}.bin`,
    Object.values(DEVICE_ACCESS_FILES).includes(name) || name === 'reach-phone-receipts' ||
    name === OUTBOX_FILE || name === START_RECEIPTS_FILE || name === DEVICE_SESSION_PEERS_FILE) : null),
  write: async (name, value) => {
    if (!keystore()) throw new Error('This computer has no keystore to keep Reach’s keys in, so Reach is off here.')
    await writeSecret(`${name}.bin`, value)
  }
}

const OFF: ReachState = { available: false, link: 'off', standing: 'alone', devices: [], actOnThis: true, acted: [] }

export interface ReachDeps {
  openAgentBrowser(url: string): Promise<void>
  handle(channel: string, listener: (...args: unknown[]) => unknown): void
  send(channel: string, payload: unknown): void
  tasks: ReachTasks
  /** Another device acted on this computer: shown where the person sees it. */
  acted?(what: string, by: string): void
}

const text = (value: unknown, what: string, max = 200): string => {
  if (typeof value !== 'string' || !value.trim() || value.length > max) throw new Error(`${what} is missing.`)
  return value
}

function remoteMessage(value: unknown, withFiles = false): Extract<RemoteAct, { what: 'send-message' }> {
  const given = value as Partial<Extract<RemoteAct, { what: 'send-message' }>> | undefined
  if (given?.what !== 'send-message' || !attachmentId(given.id) || typeof given.createdAt !== 'number' || !Number.isSafeInteger(given.createdAt))
    throw new Error('This message could not be identified. Compose it again.')
  const task = text(given.task, 'The task')
  if (typeof given.text !== 'string' || given.text.length > 4_000 || (!withFiles && !given.text.trim()) ||
      (given.quote !== undefined && (typeof given.quote !== 'string' || given.quote.length > 500))) throw new Error('Enter a message of up to 4,000 characters.')
  if (given.ifLogin !== undefined && (typeof given.ifLogin !== 'string' || !/^[a-f0-9]{32}$/.test(given.ifLogin)))
    throw new Error('Check the sign-in on this agent.')
  return { what: 'send-message', task, id: given.id, createdAt: given.createdAt, text: given.text,
    ...(given.quote ? { quote: given.quote } : {}), ...(given.ifLogin ? { ifLogin: given.ifLogin } : {}) }
}

const DEVICE_CHANGE = {
  enable: { title: 'Enable remote access?', detail: 'This computer will manage a private group. You can add devices to it in Togle.', action: 'Enable' },
  recover: { title: 'Recover remote access?', detail: 'Your old device group will disconnect. Pair the devices you still use after recovery.', action: 'Recover' },
  save: { title: 'Copy recovery key?', detail: 'Paste this key into your password manager. Anyone who has the key and access to your Togle account can replace this group.', action: 'Copy key' }
} as const

async function approveDeviceChange(operation: keyof typeof DEVICE_CHANGE): Promise<void> {
  const { title, detail, action } = DEVICE_CHANGE[operation]
  if (!keystore()) throw new Error('Set up your system key store to use remote access.')
  if (process.platform === 'darwin' && systemPreferences.canPromptTouchID()) {
    await systemPreferences.promptTouchID(title).catch(() => { throw new Error('Device confirmation was cancelled.') })
    return
  }
  // The beta uses a local consent dialog on platforms without Touch ID.
  const options = { type: 'question' as const, title, message: title, detail, buttons: ['Cancel', action], defaultId: 0, cancelId: 0 }
  const parent = BrowserWindow.getFocusedWindow()
  const result = parent ? await dialog.showMessageBox(parent, options) : await dialog.showMessageBox(options)
  if (result.response !== 1) throw new Error('Device confirmation was cancelled.')
}

export function registerReach(deps: ReachDeps, account?: StudioAccount): Reach | undefined {
  const config = reachConfig()
  const { handle } = deps
  if (!config) {
    handle('reach:state', () => OFF)
    handle('reach:remote-tasks', () => [])
    return undefined
  }
  const reach = new Reach({
    courier: config.courier,
    openAgentBrowser: deps.openAgentBrowser,
    timing: logReachTiming,
    approveDeviceChange,
    store,
    kind: 'computer',
    attachmentFolder: app.getPath('userData'),
    // Two Togles tried on one computer would share its name: a development run can give each its own.
    name: () => (!app.isPackaged && process.env.TOGLE_DEVICE_NAME) || os.hostname(),
    account,
    tasks: deps.tasks
  })
  reach.on('changed', () => deps.send('reach:changed', null))
  reach.on('terminalOutput', (device, frame) => deps.send('reach:terminal-output', { device, frame }))
  reach.on('chatUpdate', (token, event) => deps.send('reach:chat-update', { token, event }))
  reach.on('acted', (record) => deps.acted?.(record.what, record.name))
  void account?.load().then(() => reach.start()).catch((error: Error) => console.warn('[reach]', error.message))
  if (!account) void reach.start().catch((error: Error) => console.warn('[reach]', error.message))

  handle('reach:state', () => reach.state())
  handle('reach:host-update', (device, version, mode) => {
    if (mode !== 'now' && mode !== 'when-idle') throw new Error('Choose how to update the host.')
    return reach.updateHost(text(device, 'The device', 40), text(version, 'The version', 80), mode)
  })
  handle('reach:remote-tasks', () => reach.remoteTasks())
  handle('reach:more-sessions', device => reach.loadMoreSessions(text(device, 'The device', 22)))
  handle('reach:device-notifications', async (device, on) => {
    if (typeof on !== 'boolean') throw new Error('Choose whether to show notifications for this device.')
    await reach.setDeviceNotifications(text(device, 'The device', 22), on)
  })
  handle('reach:agent-setup', (device, request) => {
    if (!setupRequest(request)) throw new Error('Invalid agent setup request.')
    return reach.remoteAgentSetup(text(device, 'The host', 22), request)
  })
  handle('reach:codex-login', (device, request) => {
    if (!codexLoginRequest(request)) throw new Error('Invalid sign-in request.')
    return reach.remoteCodexLogin(text(device, 'The host', 22), request)
  })
  handle('reach:change-group', (device, change) => reach.changeRemoteGroups(text(device, 'The host', 22), change as RemoteGroupChange))
  handle('reach:session', async (device, task, older, since): Promise<SessionReadResult> => {
    let receivedAt: number | undefined
    const report = await reach.readSession(text(device, 'The device', 40), text(task, 'The task'), older,
      logReachTiming && older === undefined ? at => { receivedAt = at } : undefined, since)
    return { report, ...(receivedAt !== undefined ? { receivedAt } : {}) }
  })
  handle('reach:follow-chat', (token, device, task, recent) =>
    reach.followChat(text(token, 'The Chat view', 40), text(device, 'The device', 40), text(task, 'The task'), recent))
  handle('reach:unfollow-chat', token => reach.unfollowChat(text(token, 'The Chat view', 40)))
  handle('reach:conversation-timing', value => {
    if (!logReachTiming || !value || typeof value !== 'object') return
    const { receivedToRendererMs, rendererToCommitMs, commitToFrameMs } = value as ConversationTiming
    if (![receivedToRendererMs, rendererToCommitMs, commitToFrameMs].every(ms => Number.isFinite(ms) && ms >= 0 && ms <= 60_000)) return
    logReachTiming({ kind: 'conversation', receivedToRendererMs, rendererToCommitMs, commitToFrameMs })
  })
  handle('reach:picture', (device, task, picture) => reach.readPicture(text(device, 'The device', 22), text(task, 'The task'), text(picture, 'The picture', 43)))
  handle('reach:terminal-files', (device, task, files) => reach.terminalFiles(text(device, 'The device', 22), text(task, 'The task'), files as FileInput[]))
  handle('reach:send-files', (device, act, files) => reach.sendFiles(text(device, 'The device', 22), remoteMessage(act, true), files as FileInput[]))
  handle('reach:queue-reply', (device, act) => reach.queueReply(text(device, 'The device', 22), remoteMessage(act)))
  handle('reach:queued-replies', () => reach.replyOutbox())
  handle('reach:cancel-queued-reply', (device, id) => reach.cancelQueuedReply(text(device, 'The device', 22), text(id, 'The reply', 24)))
  handle('reach:agent-usage', device => reach.readAgentUsage(text(device, 'The device', 22)))
  handle('reach:send-code', async (email) => {
    if (!account) throw new Error('Togle account sign-in isn’t set up in this build.')
    await account.sendCode(text(email, 'The email address'))
  })
  handle('reach:sign-in', async (email, code) => {
    if (!account) throw new Error('Togle account sign-in isn’t set up in this build.')
    await account.verify(text(email, 'The email address'), text(code, 'The code', 20))
    deps.send('reach:changed', null)
    return reach.state()
  })
  handle('reach:connect', async () => { await reach.connectAccount(); return reach.state() })
  handle('reach:start-again', async (key) => { await reach.connectAccount(text(key, 'Your recovery key', 120)); return reach.state() })
  handle('reach:invite', async () => { await reach.openInvite(); return reach.state() })
  handle('reach:copy-recovery', async () => { clipboard.writeText(await reach.recoveryKeyForCopy()) })
  handle('reach:recovery-requests', () => reach.recoveryRequests())
  handle('reach:approve-recovery', devices => {
    if (!Array.isArray(devices)) throw new Error('Choose the devices to reconnect.')
    return reach.approveRecoveryDevices(devices.map(device => text(device, 'The device', 22)))
  })
  handle('reach:sign-out', async () => { await reach.signOut(); return reach.state() })
  handle('reach:join-invitation', async (code) => { await reach.joinInvitation(text(code, 'The invitation', 1200)); return reach.state() })
  handle('reach:cancel-invitation', () => { reach.cancelInvitation(); return reach.state() })
  handle('reach:confirm-add', async (device, shareAccess) => {
    if (shareAccess !== undefined && typeof shareAccess !== 'boolean') throw new Error('Choose whether to share this device’s access.')
    await reach.confirmAdd(text(device, 'The device', 40), shareAccess === true)
    return reach.state()
  })
  handle('reach:cancel-add', () => { reach.cancelAdd(); return reach.state() })
  handle('reach:remove', async (device) => { await reach.remove(text(device, 'The device', 40)); return reach.state() })
  handle('reach:control-access', async (device, allow) => {
    if (typeof allow !== 'boolean') throw new Error('Choose whether to allow remote control.')
    await reach.setDeviceControl(text(device, 'The device', 40), allow)
    return reach.state()
  })
  handle('reach:host-phone-access', async (host, phone, allow) => {
    const target = text(host, 'The host', 40)
    const device = text(phone, 'The phone', 40)
    const state = reach.state()
    if (typeof allow !== 'boolean' || !state.canManageDevices || state.link !== 'member' || state.connection !== 'on' ||
      !state.devices.some(peer => peer.device === target && !peer.me && peer.online && peer.phoneAccess?.some(item => item.device === device)))
      throw new Error('Phone access is unavailable on this host.')
    await reach.setHostPhoneAccess(target, device, allow)
    return reach.state()
  })
  handle('reach:phone-terminal', async (host, phone, allow) => {
    const state = reach.state()
    const target = state.devices.find(peer => peer.device === host && peer.role !== 'phone')
    const device = state.devices.find(peer => peer.device === phone && peer.role === 'phone')
    const grant = target?.phoneAccess?.find(entry => entry.device === device?.device)
    if (!target || !device || typeof allow !== 'boolean' || grant?.terminal === undefined ||
        (!target.me && (!state.canManageDevices || !target.online)) || state.link !== 'member' || state.connection !== 'on')
      throw new Error('Phone access is unavailable on this host.')
    let folder: string | undefined
    if (allow) {
      if (grant.access !== 'chat') throw new Error('Allow Chat for this phone first.')
      const parent = BrowserWindow.getFocusedWindow()
      const options = {
        type: 'warning' as const, title: 'Allow Terminal and YOLO?',
        message: `Let ${device.name} run commands on ${target.me ? 'this computer' : target.name}?`,
        detail: 'This phone can type in shared sessions, open and close project shells, and enable automatic approvals for a session. Commands run with your account’s permissions.',
        buttons: ['Cancel', 'Allow Terminal and YOLO'], defaultId: 0, cancelId: 0, noLink: true
      }
      const answer = await (parent ? dialog.showMessageBox(parent, options) : dialog.showMessageBox(options))
      if (answer.response !== 1) return reach.state()
      if (target.me && !state.sharedFolder) {
        const pick = { title: 'Choose a work folder for phone Terminal', buttonLabel: 'Use folder', properties: ['openDirectory'] as ['openDirectory'] }
        const selected = await (parent ? dialog.showOpenDialog(parent, pick) : dialog.showOpenDialog(pick))
        if (selected.canceled || !selected.filePaths[0]) return reach.state()
        folder = await realpath(selected.filePaths[0])
      }
    }
    await reach.setPhoneTerminal(target.device, device.device, allow, folder)
    return reach.state()
  })
  handle('reach:terminal-access', async (device, allow) => {
    const target = text(device, 'The desktop', 40)
    const peer = reach.state().devices.find(item => item.device === target && !item.me && item.role === 'computer')
    if (!peer || typeof allow !== 'boolean') throw new Error('Choose a paired desktop.')
    let workFolder: string | undefined
    if (allow) {
      const options = {
        type: 'warning' as const, title: 'Allow remote Terminal?', message: `Allow remote Terminal from ${peer.name}?`,
        detail: 'This desktop can type into shared agent terminals, run commands and answer approval prompts as your user on this computer.',
        buttons: ['Cancel', 'Allow Terminal'], defaultId: 0, cancelId: 0, noLink: true
      }
      const parent = BrowserWindow.getFocusedWindow()
      const answer = parent ? await dialog.showMessageBox(parent, options) : await dialog.showMessageBox(options)
      if (answer.response !== 1) return reach.state()
      if (!reach.state().sharedFolder) {
        const pick = { title: 'Choose a work folder for remote Terminal', buttonLabel: 'Use folder', properties: ['openDirectory'] as ['openDirectory'] }
        const selected = await (parent ? dialog.showOpenDialog(parent, pick) : dialog.showOpenDialog(pick))
        if (selected.canceled || !selected.filePaths[0]) return reach.state()
        workFolder = await realpath(selected.filePaths[0])
      }
    }
    await reach.setTerminalAccess(target, allow, workFolder)
    return reach.state()
  })
  handle('reach:terminal', (device, request) => {
    if (!terminalRequest(request)) throw new Error('Invalid terminal request.')
    return reach.remoteTerminal(text(device, 'The host', 40), request)
  })
  handle('reach:act', async (device, act) => {
    const given = (act ?? {}) as Record<string, unknown>
    const what = given.what
    const target = text(device, 'The device', 40)
    if (what === 'take-over') {
      const task = text(given.task, 'The task')
      const token = text(given.token, 'The handoff', 43)
      const host = reach.remoteTasks().find(item => item.device === target)
      const session = host?.tasks.find(item => item.key === task)
      const offer = host && session && desktopHandoff(host, session)
      if (!reach.state().canManageDevices || !host?.online || !/^[A-Za-z0-9_-]{43}$/.test(token) ||
        offer?.token !== token || (offer.kind === 'saved' && given.interrupt !== undefined))
        throw new Error('This session changed. Check its status and try again.')
      if (offer.kind === 'saved') {
        await reach.act(target, { what, task, token })
        return
      }
      const options = {
        type: 'question' as const, title: 'Take control of this Claude session?', message: 'Take control of this Claude session?',
        detail: `Togle will ${offer.kind === 'background' ? 'restart this idle background session' : 'close the original Claude process'} on ${host.name} and resume the same conversation.`,
        buttons: ['Cancel', 'Take control'], defaultId: 0, cancelId: 0, noLink: true
      }
      const parent = BrowserWindow.getFocusedWindow()
      const result = parent ? await dialog.showMessageBox(parent, options) : await dialog.showMessageBox(options)
      if (result.response === 1) await reach.act(target, { what, task, token })
      return
    }
    if (what === 'send-message') return reach.sendReply(target, remoteMessage(given))
    if (what === 'allow-once' || what === 'refuse-approval') {
      const task = text(given.task, 'The task')
      const request = text(given.request, 'The permission request')
      const token = text(given.token, 'The approval', 43)
      const host = reach.remoteTasks().find(item => item.device === target)
      if (!host?.online || host.canAct !== true || !/^[A-Za-z0-9_-]{43}$/.test(token) ||
        !host.tasks.some(item => item.key === task && item.mine && item.state === 'waiting' &&
          item.pending.some(offer => offer.id === request && offer.approval === token && canReviewApproval(offer))))
        throw new Error('That permission request changed or was answered. Check the current request.')
      await reach.act(target, { what, task, request, token })
      return
    }
    if (what === 'reply-choice') {
      const choice = given.choice
      if (typeof choice !== 'number' || !Number.isSafeInteger(choice) || choice < 0) throw new Error('Select one of the answers shown.')
      await reach.act(target, {
        what, task: text(given.task, 'The task'), request: text(given.request, 'The question'), choice
      })
      return
    }
    if (what === 'change-pane') {
      const task = text(given.task, 'The task')
      const token = text(given.token, 'The pane list', 43)
      const host = reach.remoteTasks().find(item => item.device === target)
      const panes = host?.tasks.find(item => item.key === task && item.mine && item.remoteTerminal)?.panes
      const close = given.close
      if (!host?.online || !host.canAct || !panes || token !== panes.token || (close !== undefined &&
        (!paneId(close) || !panes.keys.includes(close)))) throw new Error('Check the open terminals and try again.')
      await reach.act(target, { what, task, token, ...(close !== undefined ? { close } : {}) })
      return
    }
    if (what === 'set-yolo') {
      const task = text(given.task, 'The task')
      const token = text(given.token, 'The YOLO setting', 43)
      const host = reach.remoteTasks().find(item => item.device === target)
      if (typeof given.enabled !== 'boolean' || !host?.online || host.canAct !== true || !/^[A-Za-z0-9_-]{43}$/.test(token) ||
        !host.tasks.some(item => item.key === task && item.mine && item.yolo?.token === token))
        throw new Error('The session’s YOLO setting changed or is unavailable. Check the session and try again.')
      await reach.act(target, { what, task, enabled: given.enabled, token })
      return
    }
    if (what !== 'refuse' && what !== 'stop' && what !== 'end-commands') throw new Error('That action is not available from another device.')
    const remote: RemoteAct = { what, task: text(given.task, 'The task'), ...(typeof given.request === 'string' ? { request: given.request } : {}) }
    await reach.act(target, remote)
  })
  return reach
}
