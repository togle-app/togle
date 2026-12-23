import { spawn } from 'node:child_process'
import { tmpdir } from 'node:os'
import { isProfile, type AgentProfile } from '@shared/agent-account'
import { CODEX_LOGIN_MS } from '@shared/codex-login'
import { findClaude } from './claude'
import type { RunnerHub } from './hub'
import { profileEnv } from './profiled'

/** The provider owns the callback and credential storage. Only the validated
 * URL from the selected Codex server ever reaches the system browser. */
export async function loginToProfile(hub: RunnerHub, profile: AgentProfile, complete: (ok: boolean) => void,
  open: (url: string) => Promise<void>, cancel?: AbortSignal): Promise<void> {
  if (profile.agent === 'codex') {
    // A standalone "codex login" can finish without the running app-server
    // seeing the change. Use the same server and profile that accept turns.
    const controller = new AbortController()
    const signal = AbortSignal.any([controller.signal, AbortSignal.timeout(CODEX_LOGIN_MS), ...(cancel ? [cancel] : [])])
    try {
      const login = await hub.codexLogin(profile.id, signal, 'browser')
      if (!('authUrl' in login) || signal.aborted) throw new Error()
      await open(login.authUrl)
      void login.completed.then(complete, () => complete(false))
    } catch {
      controller.abort()
      // Shell errors can include the authorization URL.
      throw new Error('Could not open Codex sign-in. Check the account and try again.')
    }
    return
  }
  const file = await findClaude()
  if (!file) throw new Error('Install the agent on this computer first.')
  const child = spawn(file, ['auth', 'login'], {
    cwd: tmpdir(), env: isProfile(profile.id) ? profileEnv(profile) : process.env, windowsHide: true, stdio: 'ignore', timeout: 180_000
  })
  await new Promise<void>((resolve, reject) => {
    child.once('error', () => reject(new Error('Could not open sign-in. Try again from the agent.')))
    child.once('close', code => complete(code === 0))
    child.once('spawn', resolve)
  })
}
