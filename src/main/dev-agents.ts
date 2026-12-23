import { lstatSync, mkdirSync, readFileSync, unlinkSync, writeFileSync } from 'node:fs'
import path from 'node:path'

// This opt-in belongs to one machine, outside both the checkout and the
// synced build. A new Dev install must not publish a user's existing chats.
const choice = (data: string) => path.join(data, 'agent-homes')

export function terminalAgentsSelected(data: string): boolean {
  const file = choice(data)
  const info = lstatSync(file, { throwIfNoEntry: false })
  return !!info?.isFile() && info.size === 8 && readFileSync(file, 'utf8') === 'terminal'
}

export function selectTerminalAgents(data: string, useTerminal: boolean): void {
  if (useTerminal === terminalAgentsSelected(data)) return
  if (useTerminal) writeFileSync(choice(data), 'terminal', { flag: 'wx', mode: 0o600 })
  else unlinkSync(choice(data))
}

/** Apply once before constructing any agent, so an active task can never
 * switch homes. Preserve CLI overrides (including Claude's unset default)
 * when using the terminal. No sign-in or transcript is copied. */
export function configureDevAgents(data: string, defaults: string, env: NodeJS.ProcessEnv = process.env): boolean {
  if (terminalAgentsSelected(data)) return true
  for (const [name, provider] of [['CODEX_HOME', 'codex'], ['CLAUDE_CONFIG_DIR', 'claude'], ['HERMES_HOME', 'hermes']]) {
    const home = path.join(defaults, provider)
    mkdirSync(home, { recursive: true, mode: 0o700 })
    env[name] = home
  }
  for (const key of ['OPENAI_API_KEY', 'CODEX_API_KEY', 'ANTHROPIC_API_KEY', 'ANTHROPIC_AUTH_TOKEN', 'CLAUDE_CODE_OAUTH_TOKEN']) {
    delete env[key]
  }
  return false
}
