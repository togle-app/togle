import { KNOWN_AGENTS } from '@shared/runner'
import type { AgentProfile } from '@shared/agent-account'
import { profileCommand as scopedCommand } from '@shared/profile-command'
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

export function profileCommand(profile: AgentProfile, command: string, windows = process.platform === 'win32') {
  return scopedCommand(profile, command, windows)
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
    runner: id,
    get name() { return profile.name ? KNOWN_AGENTS[agent] + ' · ' + profile.name : backend.name },
    get profile() { return profile.name || undefined },
    profileCommand: profile.name ? line => profileCommand(profile, line) : undefined,
    screens: backend.screens,
    get shellContext() { return { ...backend.shellContext, env: profileEnv(profile) } },
    detect: () => run(() => backend.detect()),
    resetProgram: backend.resetProgram && (() => run(() => backend.resetProgram!())),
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
    handoffOffer: backend.handoffOffer && ((info, chat, login) =>
      run(() => backend.handoffOffer!({ ...info, runner: agent }, chat, login))),
    takeOverSession: backend.takeOverSession && ((info, token, allowed, chat, login) =>
      run(async () => task(await backend.takeOverSession!({ ...info, runner: agent }, token, allowed, chat, login)))),
    limits: backend.limits && (() => run(() => backend.limits!())),
    usage: backend.usage && (key => run(() => backend.usage!(key))),
    account: backend.account && (folder => run(() => backend.account!(folder))),
    codexAccountLabel: backend.codexAccountLabel && (expected => run(() => backend.codexAccountLabel!(expected))),
    codexLogin: backend.codexLogin && ((signal, method) => run(() => backend.codexLogin!(signal, method))),
    claudeLogin: backend.claudeLogin && (signal => run(() => backend.claudeLogin!(signal))),
    history: backend.history && ((key, all, before) => run(() => backend.history!(key, all, before))),
    step: backend.step && ((key, more) => run(() => backend.step!(key, more))),
    modelOf: backend.modelOf && (key => run(() => backend.modelOf!(key))),
    picture: backend.picture && ((key, picture) => run(() => backend.picture!(key, picture))),
    close: () => run(() => backend.close())
  }
}
