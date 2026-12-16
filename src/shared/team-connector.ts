import { isProfile, profileAgent, type AgentProfile } from './agent-account'
import { type TeamRole, isTeamRole } from './geni-team'
import { profileCommand } from './profile-command'

// A desktop click can register one of these services. Never accept an executable,
// command, endpoint, header or OAuth secret from chat, a phone or the renderer.
const servers: Record<TeamRole, string> = {
  email: 'https://gmailmcp.googleapis.com/mcp/v1',
  jira: 'https://mcp.atlassian.com/v2/mcp',
  slack: 'https://mcp.slack.com/mcp',
  github: 'https://api.githubcopilot.com/mcp/'
}

export function connectorArgs(profile: AgentProfile, role: TeamRole) {
  if (!isTeamRole(role) || !isProfile(profile.id) || profileAgent(profile.id) !== profile.agent)
    throw new Error('Select an isolated CLI profile.')
  const name = 'togle-' + role
  const url = servers[role]
  const claude = profile.agent === 'claude'
  return { name, url, get: ['mcp', 'get', name, ...(claude ? [] : ['--json'])],
    add: claude ? ['mcp', 'add', '--scope', 'user', '--transport', 'http', name, url] :
      ['mcp', 'add', name, '--url', url] }
}

/** Offer this fallback only on the host. The command and service are fixed,
 * and the path is quoted by the same helper used to resume the CLI. */
export function teamCommand(profile: AgentProfile, role: TeamRole, register: boolean, windows: boolean) {
  const { name, add } = connectorArgs(profile, role)
  const command = register ? [profile.agent, ...add].join(' ') :
    profile.agent === 'codex' ? 'codex mcp login ' + name : 'claude'
  return profileCommand(profile, command, windows)
}
