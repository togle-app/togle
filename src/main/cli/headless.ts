import { spawn } from 'node:child_process'
import { constants, lstat, open, mkdir } from 'node:fs/promises'
import path from 'node:path'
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

type HostStatus = {
  online: boolean
  standing: 'alone' | 'member' | 'removed'
  link: string
  name: string
  folder?: string
  canAct: boolean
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
  say(`Device connection: ${host.online ? 'connected' : host.standing === 'member' ? host.link : 'waiting to pair'}`)
  if (host.folder) say(`Shared folder: ${host.folder}`)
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

async function setup() {
  const host = await runningHost()
  if (host.standing === 'member') return status(host)

  const { code, expiresAt } = await request<{ code: string; expiresAt: number }>('host-pair', {}, 30_000)
  say('Open this link on your managing computer to sign in and connect this host:')
  say('https://togle.app/connect/#' + encodeURIComponent(code))
  say('If needed, use this pairing code in Togle Beta: ' + code)
  if (!process.stdin.isTTY || !process.stdout.isTTY) return

  say('Waiting for approval. Ctrl+C closes this screen and leaves Togle running.')
  while (Date.now() < expiresAt) {
    await wait(1_500)
    const current = await request<HostStatus>('host-status')
    if (current.online) {
      say(`Connected. ${current.name} is ready to share its agent sessions.`)
      return
    }
  }
  say('The pairing code expired. Run togle-beta to get a new link.')
  process.exitCode = 1
}

async function main([command, ...args]: string[]) {
  if (!command) return setup()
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
    const { code } = await request<{ code: string }>('host-pair', {}, 30_000)
    say(`Pairing code: ${code}`)
    say('On your managing computer, open Togle → Settings → Devices → Add a device → Enter a code.')
    return
  }
  if (command === 'share' && args.length === 1) {
    return status(await request<HostStatus>('host-share', { folder: args[0] === '--off' ? null : path.resolve(args[0]) }))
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
  say(`togle-beta                        Open Togle and connect this computer
togle-beta start                  Start Togle in the background
togle-beta status                 Check if Togle is running and paired
togle-beta shutdown               Shut down the background host
togle-beta pair                   Get a code for your managing computer
togle-beta share <folder|--off>   Set the folder available to paired devices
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
