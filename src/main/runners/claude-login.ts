import { spawn } from 'node:child_process'
import { homedir } from 'node:os'
import { setupTimeout, validClaudeCode } from '@shared/agent-setup'

export interface ClaudeChallenge {
  authUrl: string
  completed: Promise<boolean>
  submit(code: string): void
}

/** Claude Code can print a short link or a PKCE authorization request. Both
 * peers validate it. Never open a general terminal link as a sign-in action. */
export function claudeAuthorization(value: unknown): value is string {
  if (typeof value !== 'string' || value.length > 4096 ||
      !/^https:\/\/claude\.ai\/oauth\/authorize\?[A-Za-z0-9%_&=.+~-]+$/.test(value)) return false
  const { search, searchParams: query } = new URL(value)
  if (/^\?[A-Za-z0-9]-[A-Za-z0-9_-]{43}$/.test(search)) return true
  const fields = ['code', 'client_id', 'response_type', 'redirect_uri', 'scope', 'code_challenge', 'code_challenge_method', 'state', 'login_hint']
  for (const [name, item] of query) {
    if (!fields.includes(name) || query.getAll(name).length !== 1 || /[\x00-\x1f\x7f]/.test(item)) return false
  }
  return query.get('client_id') === '9d1c250a-e61b-44d9-88ed-5944d1962f5e' &&
    query.get('response_type') === 'code' && query.get('code_challenge_method') === 'S256' &&
    /^[A-Za-z0-9_-]{43}$/.test(query.get('code_challenge') ?? '') &&
    /^[A-Za-z0-9_-]{16,128}$/.test(query.get('state') ?? '') &&
    /^(?:https:\/\/(?:console\.anthropic\.com|platform\.claude\.com)\/oauth\/code\/callback|http:\/\/(?:localhost|127\.0\.0\.1):\d{4,5}\/callback)$/.test(query.get('redirect_uri') ?? '')
}

/** Run the installed provider's own login in the selected profile. The one
 * allowed input goes to a dedicated child, never a task terminal or shell. */
export function claudeLogin(command: string[], env: NodeJS.ProcessEnv, signal: AbortSignal): Promise<ClaudeChallenge> {
  const unavailable = 'Claude Code could not start sign-in.'
  if (!command.length || signal.aborted) return Promise.reject(new Error(unavailable))
  return new Promise((resolve, reject) => {
    const child = spawn(command[0], [...command.slice(1), 'auth', 'login'], {
      windowsHide: true, cwd: homedir(), env: { ...env, BROWSER: '/bin/false' }, stdio: ['pipe', 'pipe', 'pipe']
    })
    let pending = true
    let opened = false
    let submitted = false
    let settle!: (ok: boolean) => void
    const completed = new Promise<boolean>(done => { settle = done })
    const finish = (ok: boolean) => {
      if (!pending) return
      pending = false
      clearTimeout(timer)
      signal.removeEventListener('abort', stop)
      if (!opened) reject(new Error(unavailable))
      settle(ok && opened && !signal.aborted)
    }
    const stop = () => {
      if (!pending) return
      child.stdin.destroy()
      child.kill()
      finish(false)
    }
    const timer = setTimeout(stop, 20_000)
    timer.unref()
    child.once('error', () => finish(false))
    child.once('close', code => finish(code === 0))
    child.stdin.on('error', stop)
    signal.addEventListener('abort', stop, { once: true })
    for (const stream of [child.stdout, child.stderr]) {
      let buffer = ''
      stream.setEncoding('utf8')
      stream.on('error', stop)
      stream.on('data', (part: string) => {
        if (opened || !pending) return
        buffer += part
        if (buffer.length > 16_384) return stop()
        const url = buffer.match(/https:\/\/[^\s\x1b]+(?=[\s\x1b])/i)?.[0]
        if (!url) return
        if (!claudeAuthorization(url)) return stop()
        opened = true
        buffer = ''
        clearTimeout(timer)
        const deadline = setTimeout(stop, setupTimeout)
        deadline.unref()
        void completed.then(() => clearTimeout(deadline))
        resolve({
          authUrl: url, completed,
          submit(code) {
            if (!pending || submitted || signal.aborted || !validClaudeCode(code)) throw new Error('Check the code from Claude.')
            submitted = true
            child.stdin.write(code + '\n')
          }
        })
      })
    }
  })
}
