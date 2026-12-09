// Reach in the app: where it keeps its keys and book (encrypted by the system's keystore), what the window may ask of it,
// and when it is enabled. Installed beta builds use the account-restricted hosted relay.
import { app, BrowserWindow, clipboard, dialog, safeStorage, systemPreferences } from 'electron'
import os from 'node:os'
import { realpath } from 'node:fs/promises'
import type { ReachState, RemoteAct } from '@shared/reach'
import type { RemoteGroupChange } from '@shared/reach'
import { terminalRequest } from '@shared/remote-terminal'
import { attachmentId, type FileInput } from '@shared/remote-attachments'
import type { ConversationTiming, SessionReadResult } from '@shared/reach-timing'
import { readSecret, writeSecret } from '../storage'
import { DEVICE_ACCESS_FILES, Reach, type ReachStore, type ReachTasks } from './reach'
import type { StudioAccount } from './studio-account'
import { betaBuild } from '../release-channel'
import { cloudflareRelayUrl, hostedCloudflareRelay } from './cloudflare'
import { logReachTiming } from './timing'
import { OUTBOX_FILE } from '@shared/reply-outbox'
import { DEVICE_SESSION_PEERS_FILE } from '@shared/device-sessions'
import { START_RECEIPTS_FILE } from './start-receipts'

export function reachConfig(): { courier: string; hostedBeta?: boolean } | undefined {
  if (app.isPackaged) return betaBuild ? { courier: hostedCloudflareRelay, hostedBeta: true } : undefined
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
  return { what: 'send-message', task, id: given.id, createdAt: given.createdAt, text: given.text, ...(given.quote ? { quote: given.quote } : {}) }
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
    cloudflareOnly: config.hostedBeta === true,
    timing: logReachTiming,
    cloudflareRelay: config.hostedBeta ? undefined : cloudflareRelayUrl(process.env.TOGLE_CLOUDFLARE_RELAY ?? ''),
    hostedBeta: config.hostedBeta,
    approveDeviceChange,
    phonePilot: config.hostedBeta || process.env.TOGLE_PHONE_PILOT === '1',
    phoneActivity: config.hostedBeta || process.env.TOGLE_PHONE_PILOT_ACTIVITY === '1',
    accountUsage: !config.hostedBeta && process.env.TOGLE_PILOT_ACCOUNT_USAGE === '1',
    desktopActivity: config.hostedBeta || process.env.TOGLE_DESKTOP_PILOT_ACTIVITY === '1',
    phoneMessages: config.hostedBeta || process.env.TOGLE_PHONE_PILOT_MESSAGES === '1',
    pilotFolder: config.hostedBeta ? undefined : process.env.TOGLE_PHONE_PILOT_FOLDER,
    store,
    kind: 'computer',
    attachmentFolder: app.getPath('userData'),
    // Two Togles tried on one computer would share its name: a development run can give each its own.
    name: () => (!config.hostedBeta && process.env.TOGLE_DEVICE_NAME) || os.hostname(),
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
  handle('reach:host-phone-access', (host, phone, allow) => {
    if (typeof allow !== 'boolean') throw new Error('Choose whether this phone can reply and control tasks.')
    return reach.setHostPhoneAccess(text(host, 'The host', 40), text(phone, 'The phone', 40), allow)
  })
  handle('reach:remote-tasks', () => reach.remoteTasks())
  handle('reach:device-notifications', async (device, on) => {
    if (typeof on !== 'boolean') throw new Error('Choose whether to show notifications for this device.')
    await reach.setDeviceNotifications(text(device, 'The device', 22), on)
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
  handle('reach:show-code', async () => { await reach.showCode(); return reach.state() })
  handle('reach:join-invitation', async (code) => { await reach.joinInvitation(text(code, 'The invitation', 1200)); return reach.state() })
  handle('reach:cancel-code', () => { reach.cancelCode(); return reach.state() })
  handle('reach:add', async (code) => { await reach.addByCode(text(code, 'The code', 20)); return reach.state() })
  handle('reach:confirm-add', async (device, allowControl, shareAccess) => {
    if (allowControl !== undefined && typeof allowControl !== 'boolean') throw new Error('Choose whether to allow remote control.')
    if (shareAccess !== undefined && typeof shareAccess !== 'boolean') throw new Error('Choose whether to share this device’s access.')
    await reach.confirmAdd(text(device, 'The device', 40), allowControl === true, shareAccess === true)
    return reach.state()
  })
  handle('reach:cancel-add', () => { reach.cancelAdd(); return reach.state() })
  handle('reach:remove', async (device) => { await reach.remove(text(device, 'The device', 40)); return reach.state() })
  handle('reach:act-on-this', async (on) => { await reach.setActOnThis(on === true); return reach.state() })
  handle('reach:chat-access', async (device, allow) => {
    if (typeof allow !== 'boolean') throw new Error('Choose whether to allow Chat replies.')
    await reach.setChatAccess(text(device, 'The device', 40), allow)
    return reach.state()
  })
  handle('reach:control-access', async (device, allow) => {
    if (typeof allow !== 'boolean') throw new Error('Choose whether to allow remote control.')
    await reach.setControlAccess(text(device, 'The device', 40), allow)
    return reach.state()
  })
  handle('reach:usage-access', async (device, allow) => {
    if (typeof allow !== 'boolean') throw new Error('Choose whether to share agent usage.')
    await reach.setUsageAccess(text(device, 'The phone', 40), allow)
    return reach.state()
  })
  handle('reach:terminal-access', async (device, allow) => {
    const target = text(device, 'The desktop', 40)
    const peer = reach.state().devices.find(item => item.device === target && !item.me && item.role === 'computer')
    if (!peer || typeof allow !== 'boolean') throw new Error('Choose a paired desktop.')
    if (allow) {
      const options = {
        type: 'warning' as const, title: 'Allow remote Terminal?', message: `Allow remote Terminal from ${peer.name}?`,
        detail: 'This desktop can type into shared agent terminals, run commands and answer approval prompts as your user on this computer.',
        buttons: ['Cancel', 'Allow Terminal'], defaultId: 0, cancelId: 0, noLink: true
      }
      const parent = BrowserWindow.getFocusedWindow()
      const answer = parent ? await dialog.showMessageBox(parent, options) : await dialog.showMessageBox(options)
      if (answer.response !== 1) return reach.state()
    }
    await reach.setTerminalAccess(target, allow)
    return reach.state()
  })
  handle('reach:terminal', (device, request) => {
    if (!terminalRequest(request)) throw new Error('Invalid terminal request.')
    return reach.remoteTerminal(text(device, 'The host', 40), request)
  })
  handle('reach:share-folder', async (choose, currentFolder) => {
    if (!config.hostedBeta) throw new Error('Choose a shared folder in Togle Beta.')
    if (choose === false) await reach.setSharedFolder(null)
    else if (choose === 'current') {
      if (typeof currentFolder !== 'string') throw new Error('Choose a shared folder first.')
      await reach.shareRecentSessions(currentFolder, true)
    }
    else {
      const { sharedFolder, shareSubfolders, shareTerminalHistory } = reach.state()
      const options = {
        title: 'Choose a project folder to share', buttonLabel: 'Share sessions',
        ...(sharedFolder ? { defaultPath: sharedFolder } : {}),
        properties: ['openDirectory'] as ['openDirectory']
      }
      const parent = BrowserWindow.getFocusedWindow()
      const selected = await (parent ? dialog.showOpenDialog(parent, options) : dialog.showOpenDialog(options))
      if (!selected.canceled && selected.filePaths[0]) {
        const folder = await realpath(selected.filePaths[0])
        if (sharedFolder) await reach.setSharedFolder(folder, { includeSubfolders: shareSubfolders, includeTerminalHistory: shareTerminalHistory })
        else await reach.shareRecentSessions(folder)
      }
    }
    return reach.state()
  })
  handle('reach:share-subfolders', async on => {
    const folder = reach.state().sharedFolder
    if (typeof on !== 'boolean' || !folder) throw new Error('Choose a shared folder first.')
    await reach.setSharedFolder(folder, { includeSubfolders: on })
    return reach.state()
  })
  handle('reach:share-terminal-history', async on => {
    const { sharedFolder, shareSubfolders } = reach.state()
    if (typeof on !== 'boolean' || !sharedFolder) throw new Error('Choose a shared folder first.')
    await reach.setSharedFolder(sharedFolder, { includeSubfolders: shareSubfolders, includeTerminalHistory: on })
    return reach.state()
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
      const offer = session?.handoff ?? (session?.takeOverToken ? { kind: 'terminal', token: session.takeOverToken } : undefined)
      if (!reach.state().canManageDevices || host?.role !== 'server' || !host.online || host.canAct !== true ||
        !session || session.mine || !/^[A-Za-z0-9_-]{43}$/.test(token) || offer?.token !== token)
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
    if (what === 'allow-once') {
      const task = text(given.task, 'The task')
      const request = text(given.request, 'The permission request')
      const token = text(given.token, 'The approval', 43)
      const host = reach.remoteTasks().find(item => item.device === target)
      if (!host?.online || host.canAct !== true || !/^[A-Za-z0-9_-]{43}$/.test(token) ||
        !host.tasks.some(item => item.key === task && item.mine && item.pending.some(offer => offer.id === request && offer.approval === token)))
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
