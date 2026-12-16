import { execFile } from 'node:child_process'
import { tmpdir } from 'node:os'
import { promisify } from 'node:util'
import type { AgentProfile } from '@shared/agent-account'
import type { TeamRole } from '@shared/geni-team'
import { connectorArgs } from '@shared/team-connector'
import { findClaude } from './claude'
import { findCodex } from './codex'
import { profileEnv } from './profiled'

export function missingConnector(error: unknown, name: string): boolean {
  const failure = error as { code?: number; stderr?: string; stdout?: string } | undefined
  if (!failure || failure.code !== 1) return false
  return [failure.stderr, failure.stdout].some(output => typeof output === 'string' &&
    (output.trim() === "Error: No MCP server named '" + name + "' found." ||
      output.trim() === 'No MCP server named "' + name + '". Run `claude mcp add` to add one.'))
}

export async function connectTeamService(profile: AgentProfile, role: TeamRole, check: () => void): Promise<void> {
  const { name, url, get, add } = connectorArgs(profile, role)
  const file = await (profile.agent === 'claude' ? findClaude() : findCodex())
  if (!file) throw new Error('Install the selected CLI and try again.')
  const options = { cwd: tmpdir(), env: profileEnv(profile), windowsHide: true, maxBuffer: 128 * 1024 }
  const run = promisify(execFile)
  const registered = async () => {
    check()
    const result = await run(file, get, { ...options, timeout: 15000 }).catch(error => {
      if (missingConnector(error, name)) return null
      throw new Error('Could not check the profile’s MCP settings. Check the CLI and try again.')
    })
    if (!result) return false
    let matches = false
    try {
      matches = profile.agent === 'codex' ? JSON.parse(result.stdout).transport?.url === url :
        result.stdout.split(/\r?\n/).some(line => line.trim().replace(/^URL:\s*/i, '') === url)
    } catch { /* Never forward CLI diagnostics or authentication headers. */ }
    if (!matches) throw new Error(name + ' is already in use. Review it in this profile or use its existing connection.')
    return true
  }
  if (await registered()) return
  check()
  // Codex can open OAuth as part of adding a server. A timeout does not
  // establish failure or permission. Only claim registration after a fresh read.
  await run(file, add, { ...options, timeout: 120000 }).catch(() => undefined)
  if (!await registered()) throw new Error('Could not confirm the connector. Finish setup in the CLI, then choose the existing connection.')
}
