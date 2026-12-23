// The Linux service for Togle's terminal install. It runs without Electron or a display.
import fs from 'node:fs/promises'
import os from 'node:os'
import path from 'node:path'
import { version } from '../../../package.json'
import { channelAddress, defaultDataFolder, loadSecret } from '../channel/paths'
import { MAX_LINE } from '../channel/protocol'
import { listTasks, startTask } from '../channel/register'
import { ChannelServer } from '../channel/server'
import { betaBuild, devBuild, customRelay } from '../release-channel'
import { configureDevAgents } from '../dev-agents'
import { hostedCloudflareRelay } from '../reach/cloudflare'
import { Reach } from '../reach/reach'
import { ClaudeBackend } from '../runners/claude'
import { CodexBackend } from '../runners/codex'
import { RunnerProfiles, type ProfileData } from '../runners/profiles'
import { profileEnv, profiled } from '../runners/profiled'
import { useAgentPrograms } from '../runners/agent-programs'
import type { AgentProfile } from '@shared/agent-account'
import { agentSetup, installedAgents } from '../runners/agent-setup'
import { daemonPid } from '../runners/codex-daemon'
import { HermesBackend } from '../runners/hermes'
import { RunnerHub } from '../runners/hub'
import { widenSearchPath } from '../runners/search-path'
import { hostStorage, hostTaskGroups, hostTaskRecords } from './storage'
import { checkHostIsolation, isolatedAgents } from './isolation'
import { HostUpdates, launchHostInstaller, managedHost } from './updates'
import { logReachTiming } from '../reach/timing'

declare const __TOGLE_HEADLESS_DEV__: boolean
const localTest = typeof __TOGLE_HEADLESS_DEV__ !== 'undefined' && __TOGLE_HEADLESS_DEV__

function relay(): string {
  if (!localTest) {
    if (betaBuild) return hostedCloudflareRelay
    if (!customRelay) throw new Error('Configure the host relay before building.')
    return customRelay
  }
  const override = process.env.TOGLE_HEADLESS_RELAY
  if (!override) throw new Error('Set the loopback relay for this local test build.')
  const url = new URL(override)
  if (url.protocol !== 'ws:' || url.hostname !== '127.0.0.1' || url.pathname !== '/v1' ||
    url.username || url.password || url.search || url.hash) {
    throw new Error('The test relay must be a loopback WebSocket ending in /v1.')
  }
  return url.href
}

function request(body: string): Record<string, unknown> {
  const value: unknown = JSON.parse(body)
  if (!value || typeof value !== 'object' || Array.isArray(value)) throw new Error('Invalid Togle command.')
  return value as Record<string, unknown>
}

function word(value: unknown, label: string, max = 512): string {
  if (typeof value !== 'string' || !value.trim() || value.length > max || value.includes('\u0000')) {
    throw new Error(`Name ${label}.`)
  }
  return value
}

async function folderAt(value: unknown): Promise<string> {
  const folder = word(value, 'the folder', 4096)
  if (!path.isAbsolute(folder)) throw new Error('Name the folder in full.')
  const real = await fs.realpath(folder).catch(() => null)
  if (!real || !(await fs.stat(real).catch(() => null))?.isDirectory()) throw new Error('That folder is not there.')
  return real
}

let terminalAgents = false
function statusOf(host: Reach) {
  const state = host.state()
  return {
    name: state.me?.name ?? os.hostname(),
    version,
    ...(devBuild && { devRevision: process.env.TOGLE_DEV_REVISION, terminalAgents }),
    standing: state.standing,
    link: state.link,
    online: state.link === 'member' && state.connection === 'on',
    connection: state.connection,
    folder: state.sharedFolder,
    shareSubfolders: state.shareSubfolders === true,
    shareTerminalSessions: state.shareTerminalSessions,
    shareTerminalHistory: state.shareTerminalHistory === true,
    terminalSetup: host.terminalSetup(),
    canAct: state.actOnThis,
    setupAvailable: true,
    cloudflareOnly: true, // Togle commands from before the old relay was retired choose their pairing flow by this.
    needsInvitation: state.needsInvitation,
    waitingForRecovery: state.waitingForRecovery,
    joiningInvitation: state.joiningInvitation,
    updateRequired: state.devices.filter(device => device.updateRequired).map(device => device.name),
    ...(state.problem ? { problem: state.problem } : {})
  }
}

function pendingStop(signal: AbortSignal): Promise<void> {
  if (signal.aborted) return Promise.resolve()
  return new Promise(resolve => signal.addEventListener('abort', () => resolve(), { once: true }))
}

async function serve(shutdown: AbortController): Promise<void> {
  const { signal } = shutdown
  if (process.platform !== 'linux') throw new Error('This Togle service runs on Linux.')
  process.umask(0o077)
  const dataFolder = (!devBuild && process.env.TOGLE_DATA) || path.join(defaultDataFolder(), 'host')
  if (!path.isAbsolute(dataFolder)) throw new Error('Togle needs an absolute path for its data folder.')
  const courier = relay()
  const storage = await hostStorage(dataFolder)
  if (devBuild) terminalAgents = configureDevAgents(dataFolder, path.join(defaultDataFolder(), 'defaults'))
  const { wrapCommand, ownsProcess, claudeJobs } = await isolatedAgents(dataFolder, import.meta.dirname, undefined, terminalAgents)
  await checkHostIsolation(wrapCommand)
  if (signal.aborted) return
  const stopped = pendingStop(signal)
  let hub: RunnerHub | undefined
  let reach: Reach | undefined
  let ready = false
  let restoring = true
  let workInFlight = 0
  let refreshSharedTasks: ReturnType<typeof setInterval> | undefined
  const running = () => {
    if (!ready || !hub || !reach || signal.aborted) throw new Error('Togle is starting or stopping. Try again in a moment.')
    return { hub, reach }
  }
  async function work<T>(perform: () => Promise<T>): Promise<T> {
    running()
    workInFlight++
    try { return await perform() }
    finally { workInFlight-- }
  }
  const bundle = import.meta.dirname
  const canInstall = !devBuild && !localTest && await managedHost(bundle)
  const idle = () => ready && !restoring && !signal.aborted && workInFlight === 0 && hub?.idleForRestart() === true
  const updates = new HostUpdates(version, canInstall ? launchHostInstaller(bundle, dataFolder) : undefined,
    idle,
    () => reach?.publishHostUpdates())
  let checkUpdates: ReturnType<typeof setInterval> | undefined
  let firstUpdateCheck: ReturnType<typeof setTimeout> | undefined

  let settings = Promise.resolve()
  function changeSetting(change: () => Promise<void>) {
    const changed = work(() => settings.then(change))
    settings = changed.catch(() => undefined)
    return changed
  }

  const channel = new ChannelServer({
    secret: await loadSecret(dataFolder),
    address: channelAddress(dataFolder),
    handlers: {
      run: body => work(async () => {
        const given = request(body)
        const folder = await folderAt(given.folder)
        return startTask(running().hub, JSON.stringify({ ...given, folder }))
      }),
      tasks: async () => listTasks(running().hub),
      box: async () => {
        throw new Error('Include the task as text after the agent name when running Togle from a terminal.')
      },
      'host-status': async () => statusOf(running().reach),
      'host-updates': async body => {
        running()
        const { mode } = request(body)
        if (mode !== 'check' && mode !== 'now' && mode !== 'when-idle') throw new Error('Choose how to update Togle.')
        const state = await updates.check()
        if (mode === 'check') return state
        if (!state.available) throw new Error('No signed update is available for this host.')
        updates.request(state.available, mode, () => !signal.aborted)
        return updates.status()
      },
      ...(devBuild && {
        'host-dev-handoff': async (_body, call) => {
          // Reserve the idle host in the same turn as the check. Do not interrupt pairing either.
          const state = reach?.state()
          if (!idle() || state?.joiningInvitation || (state?.adding && !['added', 'failed'].includes(state.adding.stage))) return { busy: true }
          ready = false
          call.signal.addEventListener('abort', () => shutdown.abort(), { once: true })
          return { busy: false }
        }
      }),
      'host-update-handoff': async (body, call) => {
        running()
        const { ticket, version: requested } = request(body)
        const result = updates.handoff(ticket, requested)
        if (result === 'busy') return { busy: true }
        // Reserve the idle host before acknowledging the installer, so pending remote requests cannot start new work.
        ready = false
        call.signal.addEventListener('abort', () => shutdown.abort(), { once: true })
        return { busy: false }
      },
      'host-join-invitation': async body => {
        const host = running().reach
        const { invitation, user, access } = request(body)
        if (typeof user !== 'string' || !/^[A-Za-z0-9_-]{1,64}$/.test(user) ||
            typeof access !== 'string' || !/^[A-Za-z0-9_.-]{20,4096}$/.test(access)) {
          throw new Error('Sign in with the same Togle account before pairing this server.')
        }
        await host.joinInvitation(word(invitation, 'the invitation', 1200), { who: () => ({ user }), token: async () => access })
        return statusOf(host)
      },
      'host-cancel-invitation': async () => { running().reach.cancelInvitation(); return {} },
      'host-add-device': async () => {
        const host = running().reach
        await host.openInvite()
        const invite = host.state().invite
        if (!invite) throw new Error('The invitation closed. Try again.')
        return invite
      },
      'host-add-device-status': async () => running().reach.state().adding ?? {},
      'host-approve-device': async body => {
        const { device } = request(body)
        const host = running().reach
        await host.confirmAdd(word(device, 'the device', 22))
        return host.state().adding ?? {}
      },
      'host-cancel-add-device': async () => { running().reach.cancelAdd(); return {} },
      'host-share': async (body) => {
        const given = request(body)
        if (given.includeTerminal !== undefined && typeof given.includeTerminal !== 'boolean') throw new Error('Choose whether to share terminal sessions.')
        if (given.includeTerminalHistory !== undefined && typeof given.includeTerminalHistory !== 'boolean') throw new Error('Choose whether to share terminal conversation history.')
        if (given.includeTerminalHistory === true && given.includeTerminal !== true) throw new Error('Include terminal sessions to share their conversation history.')
        if (given.includeSubfolders !== undefined && typeof given.includeSubfolders !== 'boolean') throw new Error('Choose whether to share subfolders.')
        await changeSetting(async () => {
          const folder = given.folder === null ? null : await folderAt(given.folder)
          await running().reach.setSharedFolder(folder, {
            includeSubfolders: given.includeSubfolders === true,
            includeTerminal: given.includeTerminal === true,
            includeTerminalHistory: given.includeTerminalHistory === true
          })
        })
        return statusOf(running().reach)
      },
      'host-chat-access': async (body) => {
        const { on, device } = request(body)
        if (on !== undefined) {
          if (typeof on !== 'boolean' || typeof device !== 'string') throw new Error('Choose a paired desktop or phone.')
          await changeSetting(() => running().reach.setChatAccess(device, on))
        }
        return running().reach.state().devices.flatMap(peer => peer.chatReplies === undefined ? [] : [{
          id: peer.device, name: peer.name, allowed: peer.chatReplies
        }])
      },
      'host-control-access': async (body) => {
        const { on, device } = request(body)
        if (on !== undefined) {
          if (typeof on !== 'boolean' || typeof device !== 'string') throw new Error('Choose a paired desktop or phone.')
          await changeSetting(() => running().reach.setControlAccess(device, on))
        }
        return running().reach.state().devices.flatMap(peer => peer.remoteControl === undefined ? [] : [{
          id: peer.device, name: peer.name, allowed: peer.remoteControl
        }])
      },
      'host-usage-access': async (body) => {
        const { on, device } = request(body)
        if (on !== undefined) {
          if (typeof on !== 'boolean' || typeof device !== 'string') throw new Error('Choose a paired phone.')
          await changeSetting(() => running().reach.setUsageAccess(device, on))
        }
        return running().reach.state().devices.flatMap(peer => peer.agentUsage === undefined ? [] : [{
          id: peer.device, name: peer.name, allowed: peer.agentUsage
        }])
      },
      'host-terminal-access': async (body) => {
        const { on, device } = request(body)
        if (on !== undefined) {
          if (typeof on !== 'boolean' || (device !== undefined && typeof device !== 'string')) throw new Error('Choose a paired desktop.')
          await changeSetting(() => running().reach.setTerminalAccess(device, on))
        }
        const state = running().reach.state()
        return state.devices.filter(peer => peer.role === 'computer').map(peer => ({
          id: peer.device, name: peer.name, allowed: state.terminalPeers?.includes(peer.device) === true
        }))
      },
      'host-setup': async (body) => {
        const { folder, actions, includeSubfolders, includeTerminalHistory, terminalAccess } = request(body)
        if (typeof actions !== 'boolean') throw new Error('Choose whether to allow remote control.')
        if (includeSubfolders !== undefined && typeof includeSubfolders !== 'boolean') throw new Error('Choose whether to share subfolders.')
        if (includeTerminalHistory !== undefined && typeof includeTerminalHistory !== 'boolean') throw new Error('Choose whether to share terminal conversation history.')
        let managingTerminal: { device: string; on: boolean } | undefined
        if (terminalAccess !== undefined) {
          const access = terminalAccess as { device?: unknown; on?: unknown } | null
          if (!actions || typeof access?.device !== 'string' || typeof access.on !== 'boolean')
            throw new Error('Choose whether to allow remote Terminal for the managing desktop.')
          managingTerminal = { device: access.device, on: access.on }
        }
        await changeSetting(async () => {
          const project = await folderAt(folder)
          const host = running().reach
          if (host.state().standing !== 'member') throw new Error('Approve this server on your managing computer first.')
          await host.setSharedFolder(project, {
            includeSubfolders: includeSubfolders === true,
            includeTerminal: true,
            includeTerminalHistory: includeTerminalHistory === true,
            actOnThis: actions,
            managingControl: managingTerminal?.device,
            managingTerminal
          })
        })
        return statusOf(running().reach)
      },
      'host-actions': async (body) => {
        const { on } = request(body)
        if (on !== true && on !== false) throw new Error('Turn remote actions on or off.')
        await changeSetting(async () => {
          const host = running().reach
          if (on && !host.state().sharedFolder) throw new Error('Choose a folder to share first.')
          await host.setActOnThis(on)
        })
        return statusOf(running().reach)
      },
      'host-detail': async (body) => {
        const task = word(request(body).task, 'the task')
        const detail = await running().hub.detail(task)
        const log = detail.log.slice(-40).map(entry => ({
          id: entry.id, kind: entry.kind, at: entry.at, text: entry.text.slice(0, 4000), delivery: entry.delivery
        }))
        const result = { task: detail.task, log }
        // Channel replies encode the JSON twice. Keep the complete live request or refuse this read.
        if (Buffer.byteLength(JSON.stringify(JSON.stringify(result))) >= MAX_LINE - 512) {
          throw new Error('That task is too large to show in the terminal.')
        }
        return result
      },
      'host-answer': body => work(async () => {
        const given = request(body)
        const task = word(given.task, 'the task')
        const id = word(given.request, 'the request')
        const { decision } = given
        if (decision !== 'allow-once' && decision !== 'refuse') throw new Error('Allow once or refuse.')
        const local = running().hub
        const { task: live } = await local.detail(task)
        if (!live.mine || !live.pending.some(item => item.id === id && item.kind !== 'question')) {
          throw new Error('That request is no longer waiting for permission.')
        }
        local.answer(task, id, decision)
        return {}
      }),
      'host-reply': body => work(async () => {
        const given = request(body)
        const task = word(given.task, 'the task')
        const id = word(given.request, 'the question')
        const answer = word(given.text, 'your answer', 4000)
        const local = running().hub
        const { task: live } = await local.detail(task)
        if (!live.mine || !live.pending.some(item => item.id === id && item.kind === 'question')) {
          throw new Error('That question is no longer waiting.')
        }
        local.reply(task, id, answer)
        return {}
      }),
      'host-stop': body => work(async () => {
        await running().hub.stop(word(request(body).task, 'the task'))
        return {}
      }),
      'host-shutdown': async (_body, call) => {
        running()
        // The local channel closes this call after returning the signed acknowledgment.
        call.signal.addEventListener('abort', () => shutdown.abort(), { once: true })
        return {}
      }
    }
  })
  // An existing desktop or service owns its socket. Do not initialize our device identity before claiming the socket.
  await channel.listen()
  let taskRecords: Awaited<ReturnType<typeof hostTaskRecords>> | undefined
  try {
    if (signal.aborted) return
    taskRecords = await hostTaskRecords(storage)
    const groups = await hostTaskGroups(storage)
    const keep = path.join(dataFolder, 'agents')
    const defaults = terminalAgents ? path.join(keep, 'terminal-agents') : keep
    const told = () => undefined
    const programs = useAgentPrograms(keep)
    const profileRoot = await fs.realpath(dataFolder)
    const profiles = new RunnerProfiles(profileRoot, await storage.read<ProfileData>('agent-profiles'),
      value => storage.write('agent-profiles', value))
    const profileBackend = async (profile: AgentProfile) => {
      const isolation = await isolatedAgents(profileRoot, bundle, profile)
      await checkHostIsolation(isolation.wrapCommand)
      const options = { ...isolation, env: profileEnv(profile), told, keep: path.join(keep, 'profiles', profile.id, 'state') }
      return profiled(profile.agent === 'codex' ? new CodexBackend({ ...options, version,
        accountChanged: () => { void hub?.readAccount(profile.id, true).catch(() => undefined) },
        serverPid: () => daemonPid(isolation.ownsProcess) }) : new ClaudeBackend({ ...options, jobsFolder: isolation.claudeJobs }), profile)
    }
    const savedBackends = await Promise.allSettled(profiles.list.map(profileBackend))
    if (savedBackends.some(item => item.status === 'rejected')) {
      console.error('Togle could not open an isolated agent profile. Check its configuration folder and permissions.')
    }
    const hostHub = hub = new RunnerHub({
      requireShellIsolation: true,
      defaultName: runner => profiles.defaultName(runner),
      ...taskRecords,
      backends: [
        new CodexBackend({ version, told, pilotInputTool: true, keep: path.join(defaults, 'codex'), wrapCommand,
          accountChanged: () => { void hub?.readAccount('codex', true).catch(() => undefined) },
          serverPid: () => daemonPid(ownsProcess) }),
        new ClaudeBackend({ told, keep: path.join(defaults, 'claude'), wrapCommand, ownsProcess, jobsFolder: claudeJobs }),
        new HermesBackend({ told, keep: path.join(defaults, 'hermes'), wrapCommand }),
        ...savedBackends.flatMap(item => item.status === 'fulfilled' ? [item.value] : [])
      ],
      changed: () => reach?.tasksChanged(),
      limitsChanged: () => undefined,
      widenPath: () => widenSearchPath(wrapCommand)
    })
    profiles.register(async (profile, add, allowed) => {
      if (!add) return hostHub.removeBackend(profile.id)
      const backend = await profileBackend(profile)
      if (!allowed() || signal.aborted) throw new Error('Access changed.')
      hostHub.addBackend(backend, true)
    }, id => hostHub.canRemoveProfile(id))
    const host: Reach = reach = new Reach({
      courier,
      timing: logReachTiming,
      name: () => devBuild ? `${os.hostname().slice(0, 54)} · Dev` : os.hostname().slice(0, 60),
      store: storage,
      kind: 'server',
      attachmentFolder: dataFolder,
      hostUpdates: updates,
      tasks: {
        groups,
        status: () => installedAgents(hostHub),
        agentSetup: agentSetup(hostHub, programs, profiles, work),
        codexBrowserLogin: true,
        codexLogin: (runner, signal, method) => work(() => hostHub.codexLogin(runner, signal, method)),
        checkSessionAccount: (key, expected) => hostHub.checkSessionAccount(key, expected),
        start: (request, checkAccess) => work(() => hostHub.start(request, checkAccess)),
        reviewFolder: (folder, checkAccess, runner) => work(() => hostHub.reviewRemoteClaudeFolder(folder, checkAccess, runner)),
        list: async view => {
          const folder = host.state().sharedFolder
          return folder && await fs.realpath(folder).catch(() => null) === folder ? hostHub.list(view) : []
        },
        answer: (key, id, decision) => running().hub.answer(key, id, decision),
        decideApproval: (key, id, decision, matches) => running().hub.decideApproval(key, id, decision, matches),
        workIdentity: key => running().hub.workIdentity(key),
        setYolo: (key, enabled, version, allowed, lease) => running().hub.setYolo(key, enabled, version, allowed, lease),
        terminal: (key, folder, size, pane, allowed) => work(() => hostHub.acquireRemoteTerminal(key, folder, size, pane, allowed)),
        changePane: (key, folder, allowed, close) => work(() => hostHub.changeTerminalPane(key, folder, allowed, close)),
        watchTerminal: (key, folder, size, pane, input) => work(() => hostHub.watchTerminal(key, folder, size, pane, input)),
        replyChoice: (key, id, choice) => running().hub.replyChoice(key, id, choice),
        stop: key => work(() => hostHub.stop(key)),
        endCommands: key => work(() => hostHub.endCommands(key)),
        phoneMessage: (key, words, quote, expected) => work(() => hostHub.sendFromPhone(key, words, quote, expected)),
        phoneQueue: (key, revision, action, index) => work(() => hostHub.changePhoneQueue(key, revision, action, index)),
        terminalHandoff: {
          offer: (task, chatOnly) => hostHub.handoffOffer(task, chatOnly),
          takeOver: (task, token, allowed, chatOnly) => work(() => hostHub.takeOverFromDevice(task, token, allowed, chatOnly))
        },
        phone: {
          detail: key => hostHub.detail(key, 'report'),
          history: (key, all, sessionId, before) => hostHub.history(key, all, sessionId, before),
          picture: (key, id) => hostHub.picture(key, id),
          model: (key, sessionId) => hostHub.model(key, sessionId),
          usage: (runner, session, view) => hostHub.usage(runner, session, view),
          limits: runner => hostHub.limits(runner),
          limitsAt: runner => hostHub.limitsAt(runner),
          queue: key => hostHub.phoneQueue(key)
        }
      }
    })
    host.on('changed', () => host.publishHostUpdates())
    await host.start()
    if (signal.aborted) return
    ready = true
    void hostHub.restore().finally(() => { restoring = false })
    firstUpdateCheck = setTimeout(() => void updates.check(), 30_000)
    firstUpdateCheck.unref()
    checkUpdates = setInterval(() => void updates.check(), 6 * 3600_000)
    checkUpdates.unref()
    refreshSharedTasks = setInterval(() => {
      const { shareSubfolders, shareTerminalSessions, terminalPeers } = host.state()
      // A user can complete device login in Codex's own terminal. Reuse the
      // cached account probe until a previously signed-out profile changes.
      if (terminalPeers?.length && hostHub.currentLogin('codex')?.state === 'signed-out')
        void hostHub.readAccount('codex').catch(() => undefined)
      if (shareSubfolders || shareTerminalSessions) host.tasksChanged()
    }, 10_000)
    refreshSharedTasks.unref()
    await stopped
  } finally {
    ready = false
    clearTimeout(firstUpdateCheck)
    clearInterval(checkUpdates)
    clearInterval(refreshSharedTasks)
    updates.close()
    reach?.cancelInvitation()
    reach?.stop()
    await channel.close()
    await settings
    await hub?.dispose()
    await taskRecords?.flush()
  }
}

const shutdown = new AbortController()
process.once('SIGINT', () => shutdown.abort())
process.once('SIGTERM', () => shutdown.abort())
void serve(shutdown).catch(error => {
  console.error(`Togle: ${(error as Error).message}`)
  process.exitCode = 1
})
