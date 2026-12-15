import { KNOWN_AGENTS } from '@shared/runner'
import type { AgentProfile } from '@shared/agent-account'
import { claudeProfile } from './claude-transcripts'
import type { Backend, TaskHandle } from './types'
import type { TerminalChunk } from './terminal'

export function profileEnv(profile: AgentProfile): NodeJS.ProcessEnv {
  // An agent launched for a profile should use the credentials it manages
  // in that profile, without an ambient API billing override.
  const env = { ...process.env }
  for (const key of Object.keys(env)) {
    if (/^(OPENAI_|ANTHROPIC_|CODEX_|CLAUDE_CODE_(?:OAUTH|USE_|AUTH)|CLAUDE_CONFIG_DIR)/i.test(key)) delete env[key]
  }
  env[profile.agent === 'claude' ? 'CLAUDE_CONFIG_DIR' : 'CODEX_HOME'] = profile.directory
  return env
}

export const profileOutput = (id: string, send: (chunk: TerminalChunk) => void) =>
  (chunk: TerminalChunk) => send({ ...chunk, key: id + chunk.key.slice(chunk.key.indexOf(':')) })

/** Hand back an interactive session with the same native account, without
 * changing the person's subsequent commands in this terminal. */
export function profileCommand(profile: AgentProfile, command: string, windows = process.platform === 'win32') {
  const key = profile.agent === 'claude' ? 'CLAUDE_CONFIG_DIR' : 'CODEX_HOME'
  const overrides = profile.agent === 'claude' ?
    ['ANTHROPIC_API_KEY', 'ANTHROPIC_AUTH_TOKEN', 'ANTHROPIC_BASE_URL', 'CLAUDE_CODE_OAUTH_TOKEN',
      'CLAUDE_CODE_USE_BEDROCK', 'CLAUDE_CODE_USE_VERTEX', 'CLAUDE_CODE_USE_FOUNDRY'] :
    ['OPENAI_API_KEY', 'OPENAI_BASE_URL', 'CODEX_API_KEY']
  if (windows) {
    const directory = profile.directory.replaceAll("'", "''")
    // Use a scoped script block so the caller's environment is restored
    // even when the interactive program exits with an error. Never embed
    // values from Togle's environment in the clipboard.
    const names = overrides.map(name => "'Env:" + name + "'").join(',')
    return `& { $previous = $env:${key}; $saved = Get-Item -LiteralPath ${names} -ErrorAction SilentlyContinue; ` +
      `try { foreach ($item in $saved) { Set-Item -LiteralPath ('Env:' + $item.Name) -Value $null }; ` +
      `$env:${key} = '${directory}'; ${command} } finally { $env:${key} = $previous; ` +
      `foreach ($item in $saved) { Set-Item -LiteralPath ('Env:' + $item.Name) -Value $item.Value } } }`
  }
  const directory = profile.directory.replaceAll("'", "'\"'\"'")
  return `env ${overrides.map(name => '-u ' + name).join(' ')} ${key}='${directory}' ${command}`
}

/** The native program always sees its original thread ID. Hub keys, terminal
 * output, history and restores all use the stable profile namespace. */
export function profiled(backend: Backend, profile: AgentProfile): Backend {
  const { id, agent, directory } = profile
  if (backend.runner !== agent) throw new Error('Choose a matching agent profile.')
  const run = <T>(read: () => T): T => agent === 'claude' ? claudeProfile.run(directory, read) : read()
  const bound = new WeakMap<TaskHandle, TaskHandle>()
  function task(handle: TaskHandle): TaskHandle {
    const seen = bound.get(handle)
    if (seen) return seen
    // Handles are live objects with getters. A spread would freeze state,
    // including pending questions and whether the current turn has ended.
    const result = new Proxy(handle, {
      get(target, property) {
        if (property === 'runner') return id
        const value = Reflect.get(target, property, target)
        return typeof value === 'function' ? (...args: unknown[]) => run(() => value.apply(target, args)) : value
      }
    })
    bound.set(handle, result)
    return result
  }
  return {
    runner: id, name: profile.name ? KNOWN_AGENTS[agent] + ' · ' + profile.name : backend.name,
    profile: profile.name || undefined,
    profileCommand: profile.name ? line => profileCommand(profile, line) : undefined,
    screens: backend.screens,
    detect: () => run(() => backend.detect()),
    list: () => run(async () => (await backend.list()).map(row => ({ ...row, runner: id }))),
    start: options => run(async () => {
      const review = options.review
      return task(await backend.start(!review ? options : { ...options, review: {
        opened: handle => review.opened(task(handle)),
        output: review.output && profileOutput(id, review.output)
      } }))
    }),
    resume: (key, options) => run(async () => task(await backend.resume(key, options))),
    restore: backend.restore && (adopt => run(() => backend.restore!(handle => adopt(task(handle))))),
    reviewFolder: backend.reviewFolder && ((folder, output, check) =>
      run(async () => task(await backend.reviewFolder!(folder, output && profileOutput(id, output), check)))),
    screenProblem: backend.screenProblem && (key => run(() => backend.screenProblem!(key))),
    handoffOffer: backend.handoffOffer && ((info, chat) =>
      run(() => backend.handoffOffer!({ ...info, runner: agent }, chat))),
    takeOverSession: backend.takeOverSession && ((info, token, allowed, chat) =>
      run(async () => task(await backend.takeOverSession!({ ...info, runner: agent }, token, allowed, chat)))),
    limits: backend.limits && (() => run(() => backend.limits!())),
    usage: backend.usage && (key => run(() => backend.usage!(key))),
    account: backend.account && (folder => run(() => backend.account!(folder))),
    history: backend.history && ((key, all, before) => run(() => backend.history!(key, all, before))),
    step: backend.step && ((key, more) => run(() => backend.step!(key, more))),
    modelOf: backend.modelOf && (key => run(() => backend.modelOf!(key))),
    picture: backend.picture && ((key, picture) => run(() => backend.picture!(key, picture))),
    close: () => run(() => backend.close())
  }
}
