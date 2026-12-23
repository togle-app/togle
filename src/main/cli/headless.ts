import { spawn } from 'node:child_process'
import { constants, lstat, open, mkdir, stat } from 'node:fs/promises'
import { homedir } from 'node:os'
import path from 'node:path'
import { createInterface } from 'node:readline'
import { setTimeout as wait } from 'node:timers/promises'
import { fileURLToPath } from 'node:url'
import { version } from '../../../package.json'
import type { ReachState } from '@shared/reach'
import type { HostUpdateStatus } from '@shared/updates'
import { askChannel, ChannelUnavailable } from '../channel/client'
import { channelAddress, defaultDataFolder, readSecret } from '../channel/paths'
import { runCli } from './togle'
import { checkHostIsolation } from '../headless/isolation'
import { commandName, devBuild, productName } from '../release-channel'
import { selectTerminalAgents } from '../dev-agents'
import type { AccountConfig } from '../account-config'
import { StudioAccount } from '../reach/studio-account'

declare const __TOGLE_ACCOUNT_CONFIG__: AccountConfig | undefined

const data = path.resolve((!devBuild && process.env.TOGLE_DATA) || path.join(defaultDataFolder(), 'host'))
const environment = { ...process.env, TOGLE_DATA: data }
const say = (line: string) => { process.stdout.write(line + '\n') }
const desktopName = (name: string) => name.replace(/[\x00-\x1F\x7F]/g, '').trim() || 'your managing desktop'
const here = path.dirname(fileURLToPath(import.meta.url))

type Pairing = { code: string; expiresAt: number }

type HostStatus = {
  online: boolean
  standing: 'alone' | 'member' | 'removed'
  connection?: 'on' | 'off' | 'needs-pro'
  name: string
  version?: string
  devRevision?: string
  terminalAgents?: boolean
  folder?: string
  shareSubfolders?: boolean
  shareTerminalSessions?: boolean
  shareTerminalHistory?: boolean
  terminalSetup?: { device: string; name: string; allowed: boolean }
  canAct: boolean
  setupAvailable?: true
  needsInvitation?: boolean
  waitingForRecovery?: boolean
  joiningInvitation?: boolean
  updateRequired?: string[]
  problem?: string
}

async function request<T>(kind: string, body: object = {}, timeoutMs = 5_000): Promise<T> {
  let secret: Buffer
  try {
    secret = await readSecret(data)
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code === 'ENOENT') throw new ChannelUnavailable('Togle has not started.')
    throw error
  }
  const answer = await askChannel({ address: channelAddress(data), secret, kind, body: JSON.stringify(body), timeoutMs })
  if (!answer.ok) throw new Error(answer.result)
  return JSON.parse(answer.result) as T
}

function status(host: HostStatus) {
  say(`${productName} is running on ${host.name}.`)
  if (host.version && !host.devRevision) say(`Host version: ${host.version}`)
  if (host.devRevision) say(`Dev build: ${host.devRevision}`)
  if (host.terminalAgents !== undefined) say(host.terminalAgents ? 'Agents: terminal sessions and sign-ins' : 'Agents: separate Dev sessions and sign-ins')
  let connection = 'waiting to pair'
  if (host.online) connection = 'connected'
  else if (host.standing === 'member') {
    connection = host.connection === 'off' ? 'paused' : host.connection === 'needs-pro' ? 'waiting for Pro access' : 'reconnecting'
  }
  say(`Device connection: ${connection}`)
  if (host.folder) say(`Shared folder: ${host.folder}`)
  if (host.folder && host.shareSubfolders !== undefined) say(`Share subfolders: ${host.shareSubfolders ? 'on' : 'off'}`)
  if (host.folder) say(`Remote control: ${host.canAct ? 'on' : 'off'}`)
  if (host.folder && host.canAct && host.terminalSetup)
    say(`Remote Terminal for ${desktopName(host.terminalSetup.name)}: ${host.terminalSetup.allowed ? 'on' : 'off'}`)
  if (host.shareTerminalSessions) say(host.shareTerminalHistory
    ? 'Terminal sessions: shared with read-only conversations' : 'Terminal sessions: shared as read-only summaries')
  for (const device of host.updateRequired ?? []) say(`Update Togle on ${desktopName(device)} to reconnect.`)
  if (host.problem) say(host.problem)
}

const changing = (error: unknown) =>
  error instanceof Error && error.message === 'Togle is starting or stopping. Try again in a moment.'
const logPath = path.join(data, 'host.log')

async function checkIncomingHost(host: HostStatus): Promise<HostStatus> {
  // Older installers ask the incoming CLI for status before handing off the running host.
  if (host.version !== version) await checkHostIsolation()
  return host
}

async function launch() {
  await checkHostIsolation()
  process.umask(0o077)
  await mkdir(data, { mode: 0o700, recursive: true })
  const profile = await lstat(data)
  if (!profile.isDirectory() || profile.uid !== process.getuid?.() || (profile.mode & 0o077)) {
    throw new Error('The Togle host needs a private data folder owned by this user.')
  }
  const log = await open(logPath, constants.O_WRONLY | constants.O_APPEND | constants.O_CREAT | constants.O_NOFOLLOW | constants.O_NONBLOCK, 0o600)
  try {
    const file = await log.stat()
    if (!file.isFile() || file.uid !== process.getuid?.() || (file.mode & 0o077)) {
      throw new Error('The Togle host log must be a private file owned by this user.')
    }
    const child = spawn(process.execPath, [path.join(here, 'host.mjs')], {
      cwd: data, env: environment, detached: true, stdio: ['ignore', log.fd, log.fd],
    })
    await new Promise<void>((resolve, reject) => {
      child.once('error', reject)
      child.once('spawn', resolve)
    })
    child.unref()
  } finally {
    await log.close()
  }
}

async function runningHost(): Promise<HostStatus> {
  try {
    return await request<HostStatus>('host-status', {}, 1_500)
  } catch (error) {
    if (error instanceof ChannelUnavailable) await launch()
    else if (!changing(error)) throw error
  }
  for (let attempt = 0; attempt < 30; attempt++) {
    try {
      return await request<HostStatus>('host-status', {}, 600)
    } catch (error) {
      if (!(error instanceof ChannelUnavailable) && !changing(error)) throw error
      await wait(150)
    }
  }
  throw new Error(`Togle did not start. See ${logPath}.`)
}

function resumeSetup(): void {
  say(`Run ${commandName} setup in your terminal to finish setup.`)
}

async function joinHost(): Promise<HostStatus | undefined> {
  if (!process.stdin.isTTY || !process.stdout.isTTY) { resumeSetup(); return }
  const config = typeof __TOGLE_ACCOUNT_CONFIG__ === 'undefined' ? undefined : __TOGLE_ACCOUNT_CONFIG__
  if (!config) throw new Error(`Account sign-in is unavailable in this build. Install the latest ${productName} host.`)
  // A server needs this sign-in while pairing. After approval it connects with its own device key.
  const account = new StudioAccount({ ...config, store: { read: async () => null, write: async () => undefined } })
  const prompt = createInterface({ input: process.stdin, output: process.stdout, historySize: 0 })
  prompt.on('SIGINT', () => prompt.close())
  const lines = prompt[Symbol.asyncIterator]()
  const ask = async (label: string): Promise<string | undefined> => {
    process.stdout.write(label)
    const next = await lines.next()
    return next.done ? undefined : next.value.trim()
  }
  let pairing: { invitation: string; user: string; access: string }
  try {
    say(`Sign in with the same ${productName} account as the device that will invite this server.`)
    const mailbox = devBuild && config.url === 'http://127.0.0.1:55431'
    const email = await ask(mailbox ? 'Test email used in Togle Dev: ' : 'Togle account email: ')
    if (!email) return
    await account.sendCode(email)
    if (mailbox) say('Open http://127.0.0.1:55434 on your development computer to get the code.')
    const code = await ask(mailbox ? 'Code from the Dev mailbox: ' : 'Code from your email: ')
    if (!code) return
    await account.verify(email, code)
    say('On a paired device, open Settings → Devices and show an invitation.')
    const invitation = await ask('Paste invitation: ')
    if (!invitation) return
    const access = await account.token()
    const user = account.who()?.user
    if (!access || !user) throw new Error('Sign in again to pair this server.')
    pairing = { invitation, user, access }
  } finally { prompt.close() }
  const waiting = new AbortController()
  const interrupt = () => waiting.abort()
  process.once('SIGINT', interrupt)
  try {
    let current = await request<HostStatus>('host-join-invitation', pairing, 40_000)
    say('Approve this server on the managing computer. Ctrl+C cancels pairing.')
    const until = Date.now() + 10 * 60_000
    while (!current.online && Date.now() < until && !waiting.signal.aborted) {
      if (!current.joiningInvitation && (current.standing !== 'member' || current.needsInvitation)) {
        throw new Error(current.problem ?? 'Pairing ended. Ask the managing computer for a new invitation.')
      }
      await wait(1_000, undefined, { signal: waiting.signal })
      current = await request<HostStatus>('host-status')
    }
    if (current.online) return current
    throw new Error('The device connection timed out.')
  } catch (error) {
    await request('host-cancel-invitation').catch(() => undefined)
    if (!waiting.signal.aborted) throw error
  } finally {
    process.off('SIGINT', interrupt)
  }
}

async function setup(reconfigure = false): Promise<void> {
  const interactive = !!process.stdin.isTTY && !!process.stdout.isTTY
  const initial = await runningHost()
  if (initial.waitingForRecovery) return status(initial)
  if (!reconfigure && initial.standing === 'member' && !initial.needsInvitation && initial.folder) return status(initial)
  if (!initial.setupAvailable) {
    say(`The previous Togle service is still running. When its tasks are idle, run ${commandName} shutdown, then ${commandName} setup.`)
    return
  }
  if (!interactive) {
    status(initial)
    return resumeSetup()
  }
  const host = initial.standing === 'member' && !initial.needsInvitation ? initial
    : await joinHost()
  if (!host) return

  say(host.online ? `Connected to your Togle devices as ${host.name}.` : `This server is paired as ${host.name}.`)
  say('Choose a project folder. Paired devices can see Togle sessions and read-only summaries of existing terminal sessions in that folder.')
  const cwd = process.cwd()
  const suggested = host.folder ?? (cwd === homedir() || cwd === path.parse(cwd).root ? undefined : cwd)
  const prompt = createInterface({ input: process.stdin, output: process.stdout, historySize: 0 })
  prompt.on('SIGINT', () => prompt.close())
  const lines = prompt[Symbol.asyncIterator]()
  async function ask(label: string): Promise<string | undefined> {
    process.stdout.write(label)
    const next = await lines.next()
    return next.done ? undefined : next.value.trim()
  }
  async function askYesNo(label: string, defaultOn: boolean): Promise<boolean | undefined> {
    for (;;) {
      const answer = await ask(`${label} ${defaultOn ? '[Y/n]' : '[y/N]'}: `)
      if (answer === undefined) return undefined
      if (answer === '') return defaultOn
      const choice = answer.toLowerCase()
      if (/^(yes|no|y|n)$/.test(choice)) return choice.startsWith('y')
      say('Enter yes or no.')
    }
  }
  try {
    let folder: string
    for (;;) {
      const answer = await ask(suggested ? `Project folder [${suggested}]: ` : 'Project folder: ')
      if (answer === undefined) return resumeSetup()
      const selected = answer || suggested
      const expanded = selected === '~' ? homedir() : selected?.startsWith('~/') ? path.join(homedir(), selected.slice(2)) : selected
      if (expanded) {
        folder = path.resolve(expanded)
        if ((await stat(folder).catch(() => undefined))?.isDirectory()) break
      }
      say('Enter an existing project folder.')
    }

    let includeSubfolders = false
    if (host.shareSubfolders !== undefined) {
      const include = await askYesNo('Include sessions in subfolders?', host.shareSubfolders)
      if (include === undefined) return resumeSetup()
      includeSubfolders = include
    }
    let includeTerminalHistory = false
    if (host.shareTerminalHistory !== undefined) {
      const include = await askYesNo('Share recent conversations from terminal sessions?', host.shareTerminalHistory)
      if (include === undefined) return resumeSetup()
      includeTerminalHistory = include
    }
    say('Remote control lets approved devices act on shared sessions managed by Togle.')
    if (host.terminalSetup) say(`With remote control and Chat replies, ${desktopName(host.terminalSetup.name)} can manage phone access in Togle.`)
    const actions = await askYesNo('Enable remote control?', host.canAct)
    if (actions === undefined) return resumeSetup()
    let terminalAccess: { device: string; on: boolean } | undefined
    if (actions && host.terminalSetup) {
      say('Remote Terminal lets this desktop start tasks in the shared project. It can type in shared agent terminals, including commands and approval prompts, and approve supported requests in Chat.')
      const sameScope = folder === host.folder && (!includeSubfolders || host.shareSubfolders === true)
      const allow = await askYesNo(`Allow remote Terminal from ${desktopName(host.terminalSetup.name)}?`, sameScope && host.terminalSetup.allowed)
      if (allow === undefined) return resumeSetup()
      terminalAccess = { device: host.terminalSetup.device, on: allow }
    }
    const configured = await request<HostStatus>('host-setup', { folder, actions, includeSubfolders, includeTerminalHistory, terminalAccess })
    say('Setup complete. Open Agents in Togle to see this server.')
    return status(configured)
  } finally {
    prompt.close()
  }
}

async function addDevice(): Promise<void> {
  if (!process.stdin.isTTY || !process.stdout.isTTY) throw new Error(`Run ${commandName} add-device in a terminal to review the new device.`)
  const interrupted = new AbortController()
  let prompt: ReturnType<typeof createInterface> | undefined
  const interrupt = () => { interrupted.abort(); prompt?.close() }
  process.once('SIGINT', interrupt)
  let opened = false
  let added = false
  try {
    const invite = await request<Pairing>('host-add-device', {}, 30_000)
    opened = true
    say('Open Togle on the other device and paste this invitation.')
    say(invite.code)
    say('Waiting for the new device. Ctrl+C cancels the invitation.')
    while (Date.now() < invite.expiresAt && !interrupted.signal.aborted) {
      const pairing = await request<Partial<NonNullable<ReachState['adding']>>>('host-add-device-status')
      if (pairing.stage === 'failed') throw new Error(pairing.message ?? 'The invitation closed.')
      if (pairing.stage === 'added') { added = true; say('Device added.'); return }
      if (pairing.stage === 'confirm' && pairing.name && pairing.device) {
        prompt = createInterface({ input: process.stdin, output: process.stdout, historySize: 0 })
        prompt.once('SIGINT', interrupt)
        say('It will share this server’s access to your devices.')
        process.stdout.write(`Add ${desktopName(pairing.name)}? [y/N] `)
        const answer = await prompt[Symbol.asyncIterator]().next()
        prompt.close()
        prompt = undefined
        if (answer.done || interrupted.signal.aborted || !/^(yes|y)$/i.test(answer.value.trim())) return
        const approved = await request<Partial<NonNullable<ReachState['adding']>>>('host-approve-device', { device: pairing.device }, 30_000)
        if (approved.stage === 'failed') throw new Error(approved.message ?? 'The invitation closed.')
      }
      await wait(500, undefined, { signal: interrupted.signal })
    }
    if (!interrupted.signal.aborted) say(`The invitation expired. Run ${commandName} add-device to try again.`)
  } catch (error) {
    if (!interrupted.signal.aborted) throw error
  } finally {
    prompt?.close()
    process.off('SIGINT', interrupt)
    if (opened && !added) await request('host-cancel-add-device').catch(() => undefined)
  }
}

async function stopIdleDevHost(): Promise<boolean> {
  try {
    const result = await request<{ busy: boolean }>('host-dev-handoff')
    if (result.busy) return false
    for (let attempt = 0; attempt < 80; attempt++) {
      await wait(100)
      await request('host-status', {}, 500).catch(error => { if (!changing(error)) throw error })
    }
    throw new Error('The old Dev host did not stop in time.')
  } catch (error) {
    if (!(error instanceof ChannelUnavailable)) throw error
    return true
  }
}

async function main([command, ...args]: string[]) {
  if (!command) return setup()
  if (command === 'setup' && !args.length) return setup(true)
  if (command === '--version' && !args.length) return say(devBuild ? `${version.split('-')[0]}-dev.${process.env.TOGLE_DEV_REVISION}` : version)
  if (command === 'check-isolation' && !args.length) return checkHostIsolation()
  if (command === 'start' && !args.length) return status(await checkIncomingHost(await runningHost()))
  if (command === 'status' && !args.length) return status(await checkIncomingHost(await request<HostStatus>('host-status')))
  if (command === 'dev-handoff' && devBuild && !args.length) {
    // Only a Dev host knows this request. A busy host stays up with all of its sessions intact.
    if (!await stopIdleDevHost()) process.exitCode = 75
    return
  }
  if (command === 'agent-homes' && devBuild && args.length === 1 && ['terminal', 'isolated'].includes(args[0])) {
    const terminal = args[0] === 'terminal'
    const current = await runningHost()
    if (current.terminalAgents === terminal) return status(current)
    if (!await stopIdleDevHost()) throw new Error('The Dev host is busy. Try again when its tasks are idle.')
    selectTerminalAgents(data, terminal)
    const next = await runningHost()
    if (next.terminalAgents !== terminal) throw new Error('Check the running Dev build and try again.')
    return status(next)
  }
  if (command === 'update' && devBuild) return say('In your checkout, run npm run dev:vps -- <ssh-alias> to update this Dev host.')
  if (command === 'update' && (!args.length || (args.length === 1 && ['--check', '--when-idle'].includes(args[0])))) {
    const mode = args[0] === '--check' ? 'check' : args[0] === '--when-idle' ? 'when-idle' : 'now'
    const update = await request<HostUpdateStatus>('host-updates', { mode }, 60_000)
    if (mode === 'check') {
      say(`Host version: ${update.current}`)
      say(update.available ? `Update available: ${update.available}` : update.phase === 'failed'
        ? 'Could not check for a signed update.' : update.canUpdate ? 'No newer signed host build is available.' : `Use the ${productName} installer to update this host.`)
    } else say(mode === 'when-idle' ? `Togle ${update.available} will install when the host is idle.` : `Installing Togle ${update.available}.`)
    return
  }
  if (command === 'update-handoff' && args.length === 2) {
    const handoff = await request<{ busy: boolean }>('host-update-handoff', { version: args[0], ticket: args[1] })
    if (handoff.busy) process.exitCode = 75
    return
  }
  if (command === 'shutdown' && !args.length) {
    await request('host-shutdown')
    say(`${productName} is shutting down.`)
    return
  }
  if (command === 'pair' && !args.length) {
    const current = await request<HostStatus>('host-status')
    if (current.standing === 'member' && !current.needsInvitation) return status(current)
    const paired = await joinHost()
    if (paired) status(paired)
    return
  }
  if (command === 'add-device' && !args.length) return addDevice()
  if (command === 'share' && args.length) {
    if (args.length === 1 && args[0] === '--off') return status(await request<HostStatus>('host-share', { folder: null }))
    const flags = new Set(args.slice(0, -1))
    const folder = args.at(-1)!
    if (folder.startsWith('--') || [...flags].some(flag => !['--include-terminal', '--include-terminal-history', '--include-subfolders'].includes(flag))) {
      throw new Error(`Use ${commandName} share [--include-terminal|--include-terminal-history] [--include-subfolders] <folder> or ${commandName} share --off.`)
    }
    const includeSubfolders = flags.has('--include-subfolders')
    const includeTerminalHistory = flags.has('--include-terminal-history')
    if (includeSubfolders || includeTerminalHistory) {
      const current = await request<HostStatus>('host-status')
      if ((includeSubfolders && current.shareSubfolders === undefined) || (includeTerminalHistory && current.shareTerminalHistory === undefined)) {
        throw new Error('Update the running Togle service to use these sharing options.')
      }
    }
    return status(await request<HostStatus>('host-share', {
      folder: path.resolve(folder), includeSubfolders, includeTerminalHistory,
      includeTerminal: includeTerminalHistory || flags.has('--include-terminal')
    }))
  }
  if (command === 'actions' && args.length === 1 && (args[0] === 'on' || args[0] === 'off')) {
    const on = args[0] === 'on'
    await request('host-actions', { on })
    say(on ? `Remote control is on. Run ${commandName} control-access to see each device’s access.` : 'Shared tasks are read-only from other devices.')
    return
  }
  if (['chat-access', 'control-access', 'usage-access'].includes(command) && (args.length === 0 || (args.length === 2 && ['allow', 'revoke'].includes(args[0])))) {
    const peers = await request<Array<{ id: string; name: string; allowed: boolean }>>(`host-${command}`,
      args.length ? { on: args[0] === 'allow', device: args[1] } : {})
    for (const peer of peers) say(`${peer.allowed ? 'Allowed' : 'Off'} · ${desktopName(peer.name)} · ${peer.id}`)
    if (!peers.length) say(command === 'usage-access' ? 'Pair a phone to share agent usage.' : 'Pair a desktop or phone to manage its access.')
    return
  }
  if (command === 'terminal-access' && (args.length === 0 || (args.length <= 2 && ['allow', 'revoke'].includes(args[0])))) {
    const peers = await request<Array<{ id: string; name: string; allowed: boolean }>>('host-terminal-access',
      args.length ? { on: args[0] === 'allow', device: args[1] } : {})
    for (const peer of peers) say(`${peer.allowed ? 'Allowed' : 'Off'} · ${desktopName(peer.name)} · ${peer.id}`)
    if (!peers.length) say('Pair a desktop to grant remote terminal access.')
    if (!args.length && peers.length) say(`Remote Terminal gives a desktop keyboard access to shared agent terminals, including command approvals. Run ${commandName} terminal-access allow [device ID] to grant it.`)
    return
  }
  if (command === 'tasks' && !args.length) {
    const tasks = await request<Array<{ key: string; title: string; state: string }>>('tasks')
    for (const task of tasks) say(`${task.key}\t${task.state}\t${task.title}`)
    if (!tasks.length) say('No tasks.')
    return
  }
  if (command === 'show' && args.length === 1) {
    return say(JSON.stringify(await request('host-detail', { task: args[0] }), null, 2))
  }
  if (command === 'stop' && args.length === 1) {
    await request('host-stop', { task: args[0] }, 30_000)
    return
  }
  if (command === 'answer' && args.length === 3 && (args[2] === 'allow-once' || args[2] === 'refuse')) {
    await request('host-answer', { task: args[0], request: args[1], decision: args[2] })
    return
  }
  if (command === 'reply' && args.length >= 3) {
    await request('host-reply', { task: args[0], request: args[1], text: args.slice(2).join(' ') })
    return
  }
  if (command === 'run') {
    process.exitCode = await runCli([command, ...args], {
      cwd: process.cwd(),
      env: environment,
      stdin: async () => {
        if (process.stdin.isTTY) return null
        const chunks: Buffer[] = []
        let length = 0
        for await (const chunk of process.stdin) {
          const dataChunk = Buffer.from(chunk)
          length += dataChunk.length
          if (length > 128_000) throw new Error('Enter a prompt of up to 128 KB.')
          chunks.push(dataChunk)
        }
        return Buffer.concat(chunks).toString('utf8')
      },
      out: (text) => { process.stdout.write(text) },
      err: (text) => { process.stderr.write(text) },
    })
    return
  }
  if (command && !['help', '--help', '-h'].includes(command)) {
    process.exitCode = 2
    process.stderr.write('Check the command and its arguments.\n')
  }
  say(`${commandName}                        Open Togle and finish initial setup
${commandName} setup                  Set up or change this server
${commandName} start                  Start Togle in the background
${commandName} status                 Check if Togle is running and paired
${devBuild ? `npm run dev:vps -- <ssh-alias>    Sync this host from your checkout
${commandName} agent-homes terminal|isolated
                                   Use the terminal’s live sign-ins and sessions or separate Dev profiles. Shared folders still apply.` : `${commandName} update [--check|--when-idle]\n                                   Check or install a signed host update`}
${commandName} shutdown               Shut down the background host
${commandName} pair                   Pair with your managing computer
${commandName} add-device             Invite a device and share this host’s access
${commandName} share <folder|--off>   Set the folder available to paired devices
${commandName} share [--include-terminal|--include-terminal-history] [--include-subfolders] <folder>
                                   Include terminal summaries or conversations and choose whether to include subfolders
${commandName} actions on|off         Allow or pause remote actions
${commandName} control-access         List which devices have remote control
${commandName} control-access allow|revoke <device ID>
                                   Set remote control or view-only access for a paired device
${commandName} chat-access            List which devices can send Chat replies when remote control is on
${commandName} chat-access allow|revoke <device ID>
                                   Change Chat replies for a paired desktop or phone
${commandName} usage-access [allow|revoke <device ID>]
                                   Manage agent usage and account limits shown on paired phones
${commandName} terminal-access [allow|revoke] [device ID]
                                   Manage full terminal access. Omit the ID to choose the managing desktop.
${commandName} run codex <prompt>     Start an agent in the current folder
${commandName} tasks                  List tasks and their IDs
${commandName} show <task>            Read the task and its pending requests
${commandName} answer <task> <request> allow-once|refuse
${commandName} reply <task> <request> <answer>
${commandName} stop <task>             Stop the current turn`)
}

void main(process.argv.slice(2)).catch(error => {
  process.exitCode = 1
  process.stderr.write((error instanceof ChannelUnavailable ? `Togle is not running. Run ${commandName} start.` : (error as Error).message) + '\n')
})
