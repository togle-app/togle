import { profileAgent, type ProfileAgent } from './agent-account'

/** The device chooses the binary. A peer can only approve the exact offer it received. */
export interface AgentUpgrade {
  agent: ProfileAgent
  kind: 'restart' | 'install'
  from: string
  to: string
  /** Copy the verified CLI into the provider-managed daemon and pin it. */
  pin?: true
}

const release = /^(?:0|[1-9]\d{0,6})(?:\.(?:0|[1-9]\d{0,6})){2}$/

/** Do not replace a custom build, preview, or an unrecognized CLI. */
export function cliVersion(text?: string): string | undefined {
  const v = /^(?:codex-cli\s+|codex\s+)?(\d+\.\d+\.\d+)(?:\s+\(Claude Code\))?$/i.exec(text?.trim() ?? '')?.[1]
  return v && release.test(v) ? v : undefined
}

export function newerVersion(next?: string, before?: string) {
  if (!next || !before || !release.test(next) || !release.test(before)) return false
  const a = next.split('.').map(Number)
  const b = before.split('.').map(Number)
  const difference = a.findIndex((n,i) => n !== b[i])
  return difference !== -1 && a[difference] > b[difference]
}

export function agentUpgrade(agent: ProfileAgent, installed?: string, running?: string, pinned?: string, managed?: string): AgentUpgrade | undefined {
  const cli = cliVersion(installed)
  if (!cli) return
  if (running && !cliVersion(running)) return
  if (managed && !cliVersion(managed)) return
  const restart = agent === 'codex' && !!running && newerVersion(cli,running)
  const to = restart ? cli : pinned
  if (!to || (!restart && (!newerVersion(to,cli) || running && !newerVersion(to,running)))) return
  // A newer or custom daemon package stays with its owner.
  if (managed && newerVersion(managed,to)) return
  const pin = agent === 'codex' && running && managed && newerVersion(to,managed)
  return { agent, kind: restart ? 'restart' : 'install', from: running ?? cli, to, ...(pin ? { pin:true } : {}) }
}

export function validUpgrade(plan: unknown): plan is AgentUpgrade {
  if (!plan || typeof plan !== 'object') return false
  const p = plan as AgentUpgrade
  return Object.keys(p).every(k => ['agent','kind','from','to','pin'].includes(k)) &&
    (p.pin === undefined || p.agent === 'codex' && p.pin === true) && (p.agent === 'codex' || p.agent === 'claude') &&
    (p.kind === 'install' || (p.kind === 'restart' && p.agent === 'codex')) &&
    typeof p.from === 'string' && typeof p.to === 'string' && newerVersion(p.to,p.from)
}

export function sameUpgrade(a?: AgentUpgrade, b?: AgentUpgrade) {
  return !!a && !!b && a.agent===b.agent && a.kind===b.kind && a.from===b.from && a.to===b.to && a.pin===b.pin
}

export const agentTitle = (agent: ProfileAgent) => agent === 'codex' ? 'Codex' : 'Claude Code'
export const upgradeAction = (item: AgentUpgrade) => (item.kind === 'restart' && !item.pin ? 'Restart ' : 'Update ') + agentTitle(item.agent)
export const upgradeBusy = 'Finish active turns, close project shells and switch remote terminals to Chat. Then try again.'
export const upgradeChanged = 'This agent changed. Check its version again.'
export const upgradeFailed = 'The update didn’t finish. Check the device’s connection and disk space, then try again.'

export function upgradeMessage(error: unknown) {
  const message = error instanceof Error ? error.message : ''
  return [upgradeBusy, upgradeChanged].includes(message) ? message : upgradeFailed
}

/** Older servers clip JSON in the task list. Recognize a provider version
 * error from the intact prefix and show only a bounded model identifier. */
export function upgradeProblem(runner: string, line?: string) {
  const agent = profileAgent(runner)
  if (!line || agent !== 'codex' && agent !== 'claude') return
  const text = line.slice(0,4096)
  if (agent === 'codex') {
    if (!/\b(?:requires? a newer version of codex|codex (?:needs an update|is out of date|version is too old)|(?:please )?(?:update|upgrade) codex (?:to |before ))/i.test(text)) return
    const model = /['"]([a-z0-9][\w.-]{0,63})['"] model requires? a newer version of codex/i.exec(text)?.[1] ??
      /\bCodex needs an update to use ([a-z0-9][\w.-]{0,63})\./i.exec(text)?.[1]
    return model ? 'Codex needs an update to use ' + model + '.' : 'Codex needs an update.'
  }
  if (/\b(?:claude code (?:needs an update|is (?:out of date|outdated|too old)|version is too old)|(?:this|your) version of claude code (?:is (?:too old|out of date|no longer supported)|has expired)|please (?:update|upgrade) claude code\b)/i.test(text))
    return 'Claude Code needs an update.'
}
