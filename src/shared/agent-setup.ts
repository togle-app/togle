import { validUpgrade, type AgentUpgrade } from './agent-upgrade'
import { isProfile, profileAgent, validProfileName, type AgentLogin, type ProfileAgent } from './agent-account'

export const setupProviders = ['claude', 'codex'] as const
export const setupAgent = (value: unknown): value is ProfileAgent => value === 'codex' || value === 'claude'
export const setupTimeout = 10 * 60_000

export type AgentSetupRequest = { token: string; id: string; runner: string } & (
  | { action: 'install' | 'add' | 'sign-in' | 'cancel' }
  | { action: 'upgrade'; plan: AgentUpgrade }
  | { action: 'submit'; code: string }
  | { action: 'rename'; name: string }
)
export interface SetupResult { id: string; runner: string; state: 'connected' | 'failed' | 'expired' }
export interface AgentSetupOffer {
  install: ProfileAgent[]
  profiles: ProfileAgent[]
  upgrades?: AgentUpgrade[]
  claude?: true
  hermes?: true
  rename?: true
  result?: SetupResult
}

const idPattern = /^[a-f0-9]{8}-(?:[a-f0-9]{4}-){3}[a-f0-9]{12}$/
const claudeRunner = (runner: unknown) => typeof runner === 'string' && profileAgent(runner) === 'claude'

/** Only a short, single-line authorization code can be submitted to the CLI. */
export const validClaudeCode = (code: unknown): code is string => typeof code === 'string' &&
  /^(?!sk-|eyJ)[A-Za-z0-9._~-]{6,512}(?:#[A-Za-z0-9._~-]{8,256})?$/.test(code)

export function setupRequest(value: unknown): value is AgentSetupRequest {
  if (!value || typeof value !== 'object') return false
  const v = value as Record<string, unknown>
  if (typeof v.id !== 'string' || !idPattern.test(v.id) || typeof v.token !== 'string' || !/^[A-Za-z0-9_-]{43}$/.test(v.token)) return false
  if (v.action === 'submit') return claudeRunner(v.runner) && validClaudeCode(v.code)
  if (v.code !== undefined) return false
  if (v.action === 'upgrade') return validUpgrade(v.plan) && v.runner === v.plan.agent
  if (v.action === 'rename') return typeof v.runner === 'string' && isProfile(v.runner) && validProfileName(v.name)
  return v.action === 'install' || v.action === 'add' ? setupAgent(v.runner)
    : (v.action === 'sign-in' || v.action === 'cancel') && claudeRunner(v.runner)
}

export function validSetupOffer(offer: AgentSetupOffer): boolean {
  if (!offer || typeof offer !== 'object' || (offer.claude !== undefined && offer.claude !== true) ||
      (offer.rename !== undefined && offer.rename !== true) || (offer.hermes !== undefined && offer.hermes !== true)) return false
  const providers = (list: unknown) => Array.isArray(list) && list.length <= setupProviders.length &&
    list.every(setupAgent) && new Set(list).size === list.length
  const updates = offer.upgrades
  if (updates !== undefined && (!Array.isArray(updates) || updates.length > setupProviders.length ||
    !updates.every(validUpgrade) || !providers(updates.map(row => row.agent)))) return false
  const result = offer.result
  return providers(offer.install) && providers(offer.profiles) && !offer.install.some(agent => offer.profiles.includes(agent) || updates?.some(u => u.agent === agent)) &&
    (result === undefined || !!(offer.claude && result && typeof result.id === 'string' && idPattern.test(result.id) &&
      claudeRunner(result.runner) && ['connected', 'failed', 'expired'].includes(result.state)))
}

export function validSetupSelection(request: AgentSetupRequest, runner?: string): runner is string {
  return typeof runner === 'string' && (request.action === 'install' || request.action === 'upgrade' ? runner === request.runner :
    request.action === 'add' && isProfile(runner) && profileAgent(runner) === request.runner)
}

/** Unverified API configurations can still work. Never silently move a
 * selected task to a different profile as account checks come in. */
export function readyFirst<T extends { login?: AgentLogin }>(agents: readonly T[]): T[] {
  const rank = (agent: T) => agent.login?.tag ? 0 : 1
  return [...agents].sort((a, b) => rank(a) - rank(b))
}
