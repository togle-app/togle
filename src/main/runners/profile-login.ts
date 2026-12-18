import { spawn } from 'node:child_process'
import { tmpdir } from 'node:os'
import { isProfile, type AgentProfile } from '@shared/agent-account'
import { findClaude } from './claude'
import { findCodex } from './codex'
import { profileEnv } from './profiled'

/** The provider owns the whole interactive flow. Togle neither reads login
 * output nor accepts a program, command argument or URL from the renderer. */
export async function loginToProfile(profile: AgentProfile, complete: () => void): Promise<void> {
  const claude = profile.agent === 'claude'
  const file = await (claude ? findClaude() : findCodex())
  if (!file) throw new Error('Install the agent on this computer first.')
  const child = spawn(file, claude ? ['auth', 'login'] : ['login'], {
    cwd: tmpdir(), env: isProfile(profile.id) ? profileEnv(profile) : process.env, windowsHide: true, stdio: 'ignore', timeout: 180_000
  })
  await new Promise<void>((resolve, reject) => {
    child.once('error', () => reject(new Error('Could not open sign-in. Try again from the agent.')))
    child.once('close', complete)
    child.once('spawn', resolve)
  })
}
