import { spawn } from 'node:child_process'
import { constants, lstat, open, mkdir, stat } from 'node:fs/promises'
import { homedir } from 'node:os'
import path from 'node:path'
import { createInterface } from 'node:readline'
import { setTimeout as wait } from 'node:timers/promises'
import { fileURLToPath } from 'node:url'
import { version } from '../../../package.json'
import { askChannel, ChannelUnavailable } from '../channel/client'
import { channelAddress, defaultDataFolder, readSecret } from '../channel/paths'
import { runCli } from './togle'

const data = path.resolve(process.env.TOGLE_DATA || path.join(defaultDataFolder(), 'host'))
const environment = { ...process.env, TOGLE_DATA: data }
const say = (line: string) => { process.stdout.write(line + '\n') }
const here = path.dirname(fileURLToPath(import.meta.url))

type Pairing = { code: string; expiresAt: number }

type HostStatus = {
  online: boolean
  standing: 'alone' | 'member' | 'removed'
  connection?: 'on' | 'off' | 'needs-pro'
  name: string
  folder?: string
  shareTerminalSessions?: boolean
  canAct: boolean
  pairing?: Pairing
  setupAvailable?: true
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
  say(`Togle is running on ${host.name}.`)
  let connection = 'waiting to pair'
  if (host.online) connection = 'connected'
  else if (host.standing === 'member') {
    connection = host.connection === 'off' ? 'paused' : host.connection === 'needs-pro' ? 'waiting for Pro access' : 'reconnecting'
  }
  say(`Device connection: ${connection}`)
  if (host.folder) say(`Shared folder: ${host.folder}`)
  if (host.folder) say(`Remote control: ${host.canAct ? 'on' : 'off'}`)
  if (host.shareTerminalSessions) say('Terminal sessions: shared as read-only summaries')
  if (host.problem) say(host.problem)
}

const changing = (error: unknown) =>
  error instanceof Error && error.message === 'Togle is starting or stopping. Try again in a moment.'
const logPath = path.join(data, 'host.log')

async function launch() {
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
  say('Run togle-beta setup in your terminal to finish setup.')
}

function showPairing(code: string): void {
  say('1. Open this link on your managing computer and sign in to your Togle account if prompted.')
  say('https://togle.app/connect/#' + encodeURIComponent(code))
  say('2. Approve this server in Togle Beta. Then return to this terminal.')
  say('If needed, use this pairing code in Togle Beta: ' + code)
}

async function connectHost(): Promise<HostStatus | undefined> {
  let pairing = await request<Pairing>('host-pair', {}, 30_000)
  showPairing(pairing.code)

  const interrupted = new AbortController()
  const interrupt = () => interrupted.abort()
  process.once('SIGINT', interrupt)
  try {
    say('Waiting for approval. Ctrl+C cancels the invitation and leaves Togle running.')
    while (Date.now() < pairing.expiresAt && !interrupted.signal.aborted) {
      await wait(1_500, undefined, { signal: interrupted.signal })
      const current = await request<HostStatus>('host-status')
      if (interrupted.signal.aborted) break
      if (current.online) return current
      if (current.pairing && current.pairing.code !== pairing.code) {
        pairing = current.pairing
        say('The pairing link changed. Use this link to continue setup.')
        showPairing(pairing.code)
      }
    }
  } catch (error) {
    if (!interrupted.signal.aborted) throw error
  } finally {
    process.off('SIGINT', interrupt)
  }
  if (interrupted.signal.aborted) {
    await request('host-cancel-pair', { code: pairing.code }).catch(() => undefined)
    return
  }
  say('The pairing code expired.')
  resumeSetup()
  process.exitCode = 1
}

async function setup(reconfigure = false): Promise<void> {
  const interactive = !!process.stdin.isTTY && !!process.stdout.isTTY
  const initial = await runningHost()
  if (!reconfigure && initial.standing === 'member' && initial.folder) return status(initial)
  if (!initial.setupAvailable) {
    say('The previous Togle service is still running. When its tasks are idle, run togle-beta shutdown, then togle-beta setup.')
    return
  }
  if (!interactive) {
    status(initial)
    return resumeSetup()
  }
  const host = initial.standing === 'member' ? initial : await connectHost()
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

    say('Remote control lets paired devices message and stop sessions managed by Togle. Command approvals stay on this server.')
    const defaultOn = !host.folder || host.canAct
    for (;;) {
      const answer = await ask(`Enable remote control? ${defaultOn ? '[Y/n]' : '[y/N]'}: `)
      if (answer === undefined) return resumeSetup()
      const choice = answer.toLowerCase()
      if (choice === '' || /^(yes|no|y|n)$/.test(choice)) {
        const actions = choice === '' ? defaultOn : choice.startsWith('y')
        const configured = await request<HostStatus>('host-setup', { folder, actions })
        say('Setup complete. Open Agents in Togle to see this server.')
        return status(configured)
      }
      say('Enter yes or no.')
    }
  } finally {
    prompt.close()
  }
}

async function main([command, ...args]: string[]) {
  if (!command) return setup()
  if (command === 'setup' && !args.length) return setup(true)
  if (command === '--version' && !args.length) return say(version)
  if (command === 'start' && !args.length) return status(await runningHost())
  if (command === 'status' && !args.length) return status(await request<HostStatus>('host-status'))
  if (command === 'shutdown' && !args.length) {
    await request('host-shutdown')
    say('Togle is shutting down.')
    return
  }
  if (command === 'pair' && !args.length) {
    const current = await request<HostStatus>('host-status')
    if (current.standing === 'member') return status(current)
    const { code } = await request<Pairing>('host-pair', {}, 30_000)
    say(`Pairing code: ${code}`)
    say('On your managing computer, open Togle → Settings → Devices → Add a device → Enter a code.')
    return
  }
  if (command === 'share' && args.length === 1) {
    return status(await request<HostStatus>('host-share', { folder: args[0] === '--off' ? null : path.resolve(args[0]) }))
  }
  if (command === 'share' && args.length === 2 && args[0] === '--include-terminal' && args[1] !== '--off') {
    return status(await request<HostStatus>('host-share', { folder: path.resolve(args[1]), includeTerminal: true }))
  }
  if (command === 'actions' && args.length === 1 && (args[0] === 'on' || args[0] === 'off')) {
    const on = args[0] === 'on'
    await request('host-actions', { on })
    say(on ? 'Paired devices can send messages and stop shared tasks.' : 'Shared tasks are read-only from other devices.')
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
  say(`togle-beta                        Open Togle and finish initial setup
togle-beta setup                  Set up or change this server
togle-beta start                  Start Togle in the background
togle-beta status                 Check if Togle is running and paired
togle-beta shutdown               Shut down the background host
togle-beta pair                   Get a code for your managing computer
togle-beta share <folder|--off>   Set the folder available to paired devices
togle-beta share --include-terminal <folder>
                                   Also show sessions opened directly in that folder
togle-beta actions on|off         Allow or pause remote actions
togle-beta run codex <prompt>     Start an agent in the current folder
togle-beta tasks                  List tasks and their IDs
togle-beta show <task>            Read the task and its pending requests
togle-beta answer <task> <request> allow-once|refuse
togle-beta reply <task> <request> <answer>
togle-beta stop <task>             Stop the current turn`)
}

void main(process.argv.slice(2)).catch(error => {
  process.exitCode = 1
  process.stderr.write((error instanceof ChannelUnavailable ? 'Togle is not running. Run togle-beta start.' : (error as Error).message) + '\n')
})
