import { createHash } from 'node:crypto'
import type { AgentLogin } from '@shared/agent-account'

const text = (v: unknown) => typeof v === 'string' && v.trim() && v.length <= 360 ? v.trim() : ''
const record = (v: unknown): Record<string, unknown> => v && typeof v === 'object' ? v as Record<string, unknown> : {}

/** Deliberately read an allowlist from the public status response. Never
 * inspect login files, keychain values, API keys or access tokens. */
export function accountOf(agent: 'claude' | 'codex', value: unknown): AgentLogin {
  const row = record(value)
  if (agent === 'claude' && row.loggedIn === false || agent === 'codex' && value === null)
    return { state: 'signed-out' }
  if (agent === 'claude' ? row.loggedIn !== true || row.authMethod !== 'claude.ai' : row.type !== 'chatgpt')
    return { state: 'unknown' }
  const org = text(row.workspaceId) || text(row.orgId) || text(row.organizationId) || text(record(row.organization).id)
  const account = text(row.accountId) || text(row.accountUuid) || text(row.chatgptAccountId)
  const user = text(row.userId) || text(row.userUuid) || text(record(row.user).id)
  const email = text(row.email).toLowerCase()
  // An email may be shared by several workspaces. It can detect a change,
  // but cannot establish a shared allowance on its own.
  const verified = !!(account && (user || org) || user && org)
  if (!email && !account && !user) return { state: 'unknown' }
  const id = verified ? [agent, account, user, org] :
    [agent, account, user, org, email, text(row.planType), text(row.subscriptionType)]
  const tag = createHash('sha256').update(JSON.stringify(['togle.signin.v1', ...id])).digest('hex').slice(0, 32)
  return { state: verified ? 'verified' : 'observed', tag }
}
