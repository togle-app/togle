// How Togle hears Claude Code ask for permission. Claude Code can post each request to a web address on this computer
// before it shows its own prompt ("hooks", documented by Anthropic), and acts on the answer: allow, deny, or nothing,
// which leaves the decision to its own prompt. Togle listens on a port only this computer can reach. Each task gets its own
// address with a secret in it, so a request is known to come from the Claude Code session Togle started.
//
// A request waits here for the person for as long as Claude Code waits for the hook (an hour here). With a persistent
// address, the callback retries while Togle restarts. When the hook cannot get a decision, Claude Code's own prompt decides.
//
// A task that runs in the background goes on when Togle quits, and what Claude Code was given at its start stays what it
// has (checked with 2.1.323): a running session keeps the address it began with, and one that is stopped and opened again
// reads its settings file once more, from the same path. So with a folder to keep things in, the port and the secret stay
// the same from one run of Togle to the next, and each task's settings file stays until the task is removed. Only the
// permission hook is given: Claude Code prints nothing when that address is dead (it asks on its own screen), while a
// hook for the end of a turn would print "Stop hook error" under every turn while Togle is closed.
//
// The same file says where the task changes files: in the folder it was started in. Left alone, Claude Code keeps a session
// that runs in the background out of that folder: it refuses each change there until the session has moved into a copy of
// the project (a git worktree under `.claude/worktrees`, on a branch of its own). A conversation taken over from a terminal
// would stop writing where it wrote a moment before, and a new task's work would end up where the person does not look.
// `worktree.bgIsolation: "none"` turns that off for the session (checked with 2.1.332, for a conversation that goes on in
// the background and for a new task: with the line the file is written in the folder, without it the change is refused).
// Like the address, it is read when the session starts: a running session does not pick it up, and one that is stopped and
// opened again does. A session that has already moved into a copy stays in that copy.
import { randomBytes } from 'node:crypto'
import { existsSync, promises as fs } from 'node:fs'
import { createServer, type IncomingMessage, type Server, type ServerResponse } from 'node:http'
import os from 'node:os'
import path from 'node:path'
import { list, rec } from './jsonrpc'

/** What Togle answers a permission request with. `null`: no decision, and Claude Code's own prompt decides. */
export type HookVerdict = { behavior: 'allow'; updatedInput?: Record<string, unknown>; updatedPermissions?: Record<string, unknown>[] } | { behavior: 'deny'; message: string } | null

/** A task that hears its own requests. */
export interface HookTarget {
  /** One permission request. `undefined` asks the client to retry. `gone` is aborted when it stops waiting. */
  permission(event: Record<string, unknown>, gone: AbortSignal): Promise<HookVerdict | undefined>
}

const WAIT_SECONDS = 3_600
const MAX_BODY = 4 * 1024 * 1024
const RETRY_HEADER = 'x-togle-hook-retry'
/** What asks about every use with `asks`: whatever the person's own allow rules say (an ask rule wins over an allow rule). */
const ASKING = ['Bash', 'PowerShell', 'Edit', 'Write', 'MultiEdit', 'NotebookEdit']
/** The task changes files in the folder it was started in: Claude Code does not move it into a copy of the project (see the top). */
const SAME_FOLDER = { bgIsolation: 'none' }

function permissionHook(url: string, persistent: boolean) {
  const command = process.platform === 'win32' ? path.join(process.env.SystemRoot || 'C:\\Windows', 'System32', 'curl.exe') : '/usr/bin/curl'
  if (!persistent || !existsSync(command)) return { type: 'http', url, timeout: WAIT_SECONDS }
  // curl buffers --data-binary @- before posting. A refused connection or an empty 503 can replay the same request.
  return { type: 'command', command, timeout: WAIT_SECONDS, args: [
    '--disable', '--silent', '--fail', '--noproxy', '*', '--retry', '45', '--retry-delay', '1', '--retry-connrefused',
    '--connect-timeout', '1', '--header', `${RETRY_HEADER}: 1`, '--header', 'Content-Type: application/json',
    '--data-binary', '@-', '--url', url
  ] }
}

interface Address {
  port: number
  secret: string
}

async function readAddress(file: string): Promise<Address | null> {
  try {
    const saved = rec(JSON.parse(await fs.readFile(file, 'utf8')) as unknown)
    const { port, secret } = saved
    return typeof port === 'number' && Number.isInteger(port) && port > 0 && port < 65536 && typeof secret === 'string' && /^[0-9a-f]{32}$/.test(secret) ? { port, secret } : null
  } catch {
    return null
  }
}

export class HookServer {
  private server: Server | null = null
  private starting: Promise<number> | null = null
  private secret = randomBytes(16).toString('hex')
  private readonly targets = new Map<string, HookTarget>()
  private readonly waiting = new Set<{ res: ServerResponse; gone: AbortController; retry: boolean }>()
  private folder: string | null = null
  private taken = false

  /**
   * `keep` is a folder of Togle's own where the address and the settings files stay between runs (see the top). Without
   * one, the address is new each time and the settings files are temporary, removed when the server closes.
   */
  constructor(private readonly keep?: string) {}

  /** Whether the port the last run used was taken by something else, so a task still running from before cannot be heard. */
  get portMoved(): boolean {
    return this.taken
  }

  /** Whether this job's approval requests can currently reach this Togle process. */
  hears(key: string): boolean {
    return this.server?.listening === true && this.targets.has(key)
  }

  /** Reuse a verified previous profile's listener and settings without writing to that profile. */
  async reconnect(key: string, target: HookTarget): Promise<boolean> {
    if (!this.keep || !/^[0-9a-f]{16}$/.test(key)) return false
    const saved = await readAddress(path.join(this.keep, 'address.json'))
    if (!saved) return false
    try {
      const settings = rec(JSON.parse(await fs.readFile(path.join(this.keep, 'hooks', `${key}.json`), 'utf8')) as unknown)
      const groups = list(rec(settings.hooks).PermissionRequest)
      const hooks = list(rec(groups[0]).hooks)
      if (groups.length !== 1 || hooks.length !== 1) return false
      const hook = rec(hooks[0])
      const url = `http://127.0.0.1:${saved.port}/hook/${saved.secret}/${key}/permission`
      const expected = permissionHook(url, true)
      const matches = hook.type === 'http' ? hook.url === url : hook.type === 'command' &&
        expected.type === 'command' && hook.command === expected.command && JSON.stringify(hook.args) === JSON.stringify(expected.args)
      if (!matches || await this.listen(saved) !== saved.port || this.secret !== saved.secret || this.targets.has(key)) return false
      this.targets.set(key, target)
      return true
    } catch {
      // An app that still owns this address keeps its own approvals.
      return false
    }
  }

  /**
   * The settings file Claude Code is started with (`--settings`) so it asks this task's address about permission, and
   * changes files in the task's own folder. With `key`, a task Togle knew before: the same address, and its settings file
   * written again. With `asks`, every command, edit and write asks, so the task stops at each one and Togle can show it.
   * Use `createOnly` when recovering a missing settings file.
   */
  async attach(target: HookTarget, asks: boolean, key?: string, options: { createOnly?: boolean } = {}): Promise<{ key: string; settings: string }> {
    const port = await this.listen()
    const id = key ?? randomBytes(8).toString('hex')
    if (!/^[0-9a-f]{16}$/.test(id)) throw new Error('That is not a task key.')
    const settings = path.join(await this.where(), `${id}.json`)
    const at = `http://127.0.0.1:${port}/hook/${this.secret}/${id}/permission`
    const content = {
      hooks: { PermissionRequest: [{ hooks: [permissionHook(at, !!this.keep)] }] },
      worktree: SAME_FOLDER,
      showTurnDuration: false,
      spinnerTipsEnabled: false,
      ...(asks ? { permissions: { ask: ASKING } } : {})
    }
    await fs.writeFile(settings, JSON.stringify(content), { mode: 0o600, flag: options.createOnly ? 'wx' : 'w' })
    this.targets.set(id, target)
    return { key: id, settings }
  }

  /** A callback owned by a live terminal. No persistent settings or recovery file. */
  async transient(target: HookTarget) {
    const port = await this.listen()
    const key = randomBytes(16).toString('hex')
    this.targets.set(key, target)
    return { url: `http://127.0.0.1:${port}/hook/${this.secret}/${key}/permission`, detach: () => this.detach(key) }
  }

  /** The task that hears what this key's address is asked, from now on: what is asked meanwhile goes to the one before. */
  retarget(key: string, target: HookTarget): void {
    if (this.targets.has(key)) this.targets.set(key, target)
  }

  /** The task is not heard any more. Its settings file stays when the session may still be opened again. */
  detach(key: string): void {
    this.targets.delete(key)
  }

  /** The task is gone for good: its settings file goes too. */
  async forget(key: string): Promise<void> {
    this.targets.delete(key)
    if (this.folder || this.keep) await fs.rm(path.join(await this.where(), `${key}.json`), { force: true }).catch(() => undefined)
  }

  async close(): Promise<void> {
    // A terminal can be closed before its loopback listener finishes binding.
    if (!this.server && this.starting) await this.starting.catch(() => undefined)
    const server = this.server
    this.server = null
    this.starting = null
    // Existing HTTP hooks fall back to Terminal. New hooks wait for the listener to return.
    for (const request of [...this.waiting]) {
      request.gone.abort()
      if (!request.res.writableEnded) {
        if (request.retry) request.res.statusCode = 503
        request.res.end()
      }
    }
    this.waiting.clear()
    this.targets.clear()
    if (server) await new Promise<void>((resolve) => { server.close(() => resolve()); server.closeAllConnections() })
    if (!this.keep && this.folder) await fs.rm(this.folder, { recursive: true, force: true }).catch(() => undefined)
    if (!this.keep) this.folder = null
  }

  private async where(): Promise<string> {
    if (!this.folder) {
      this.folder = this.keep ? path.join(this.keep, 'hooks') : await fs.mkdtemp(path.join(os.tmpdir(), 'togle-hooks-'))
      await fs.mkdir(this.folder, { recursive: true })
    }
    return this.folder
  }

  private listen(previous?: Address): Promise<number> {
    this.starting ??= (async (): Promise<number> => {
      const file = this.keep ? path.join(this.keep, 'address.json') : null
      const saved = previous ?? (file ? await readAddress(file) : null)
      if (saved) this.secret = saved.secret
      const tries = previous ? [previous.port] : saved ? [saved.port, 0] : [0]
      let last: Error | undefined
      for (const wanted of tries) {
        try {
          const port = await this.bind(wanted)
          if (saved && wanted === 0) this.taken = true
          if (file && !previous) {
            await fs.mkdir(path.dirname(file), { recursive: true })
            await fs.writeFile(file, JSON.stringify({ port, secret: this.secret }), { mode: 0o600 })
          }
          return port
        } catch (error) {
          last = error as Error
        }
      }
      throw last ?? new Error('Togle could not listen for Claude Code.')
    })()
    // A failed start can be tried again.
    this.starting.catch(() => { this.starting = null })
    return this.starting
  }

  private bind(port: number): Promise<number> {
    return new Promise<number>((resolve, reject) => {
      const server = createServer((req, res) => void this.handle(req, res))
      server.once('error', reject)
      server.listen(port, '127.0.0.1', () => {
        server.off('error', reject)
        server.on('error', () => undefined)
        this.server = server
        resolve((server.address() as { port: number }).port)
      })
    })
  }

  private async handle(req: IncomingMessage, res: ServerResponse): Promise<void> {
    const parts = (req.url ?? '').split('/').filter(Boolean)
    // /hook/<secret>/<task>/permission
    if (req.method !== 'POST' || parts.length !== 4 || parts[0] !== 'hook' || parts[1] !== this.secret || parts[3] !== 'permission') {
      res.statusCode = 404
      res.end()
      return
    }
    const retry = req.headers[RETRY_HEADER] === '1'
    const target = this.targets.get(parts[2])
    if (!target) {
      res.statusCode = retry ? 503 : 404
      res.end()
      return
    }
    const chunks: Buffer[] = []
    let size = 0
    for await (const chunk of req as AsyncIterable<Buffer>) {
      size += chunk.length
      if (size > MAX_BODY) {
        res.statusCode = 413
        res.end()
        return
      }
      chunks.push(chunk)
    }
    let event: Record<string, unknown>
    try {
      event = rec(JSON.parse(Buffer.concat(chunks).toString('utf8')))
    } catch {
      res.statusCode = 400
      res.end()
      return
    }
    const gone = new AbortController()
    const open = { res, gone, retry }
    this.waiting.add(open)
    res.on('close', () => {
      this.waiting.delete(open)
      if (!res.writableEnded) gone.abort()
    })
    let verdict: HookVerdict | undefined = null
    try {
      verdict = await target.permission(event, gone.signal)
    } catch {
      verdict = null
    }
    this.waiting.delete(open)
    if (gone.signal.aborted || res.writableEnded) return
    if (verdict === undefined && retry) res.statusCode = 503
    res.setHeader('content-type', 'application/json')
    res.end(verdict ? JSON.stringify({ hookSpecificOutput: { hookEventName: 'PermissionRequest', decision: verdict } }) : '')
  }
}
