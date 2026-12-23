/** Only non-secret, provider-published identifiers are eligible for comparison.
 * The raw identifier and any email stay on the computer running the agent. */
export type AgentLogin =
  | { state: 'verified' | 'observed'; tag: string }
  | { state: 'unknown' | 'signed-out'; tag?: never }

export function isAgentLogin(value: unknown): value is AgentLogin {
  if (!value || typeof value !== 'object') return false
  const { state, tag } = value as AgentLogin
  return state === 'verified' || state === 'observed'
    ? typeof tag === 'string' && /^[a-f0-9]{32}$/.test(tag)
    : (state === 'unknown' || state === 'signed-out') && tag === undefined
}

/** A local profile owns a runner ID. Its account may change over time. */
export type ProfileAgent = 'claude' | 'codex'
export interface AgentProfile {
  id: string
  agent: ProfileAgent
  name: string
  directory: string
}
export function profileAgent(runner: string): string {
  return /^(claude|codex)-p-[a-f0-9]{20}$/.test(runner) ? runner.split('-')[0] : runner
}
export const isProfile = (runner: string): boolean => profileAgent(runner) !== runner
export const validProfileName = (name: unknown): name is string => typeof name === 'string' && !!name.trim() &&
  name.length <= 50 && !/[\x00-\x1f\x7f\u2028-\u202e\u2066-\u2069]/.test(name)

/** A display label for the new configuration, never a provider identity. */
export function nextAccountName(profiles: readonly AgentProfile[], agent: ProfileAgent, defaultName?: string) {
  const names = new Set(profiles.filter(row => row.agent === agent).map(row => row.name.toLowerCase()))
  if (defaultName) names.add(defaultName.toLowerCase())
  let n = 2
  while (names.has('account ' + n)) n++
  return 'Account ' + n
}

/** Local and paired views receive the same display name. Keep separators
 * inside the user-chosen label, and never use the label for routing. */
export const accountLabel = (name: string): string | undefined =>
  /^(?:Claude Code|Codex) · (.+)$/u.exec(name)?.[1]

export const loginLabel = (login?: Pick<AgentLogin, 'state'>) => {
  if (login?.state === 'verified') return 'Verified sign-in'
  if (login?.state === 'observed') return 'Sign-in detected'
  if (login?.state === 'signed-out') return 'Signed out'
  return 'Account unknown'
}
export const changedLogin = 'The agent’s account changed. Check its sign-in and review the task again.'
export const unknownLogin = 'Togle can’t verify this agent’s current sign-in. Choose another profile or start the task manually.'
