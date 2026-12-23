import { nextAccountName, profileAgent, type ProfileAgent } from '@shared/agent-account'
import { setupAgent } from '@shared/agent-setup'
import type { SetupActions } from '../reach/agent-setup'
import type { AgentPrograms } from './agent-programs'
import type { RunnerHub } from './hub'
import type { RunnerProfiles } from './profiles'

/** Look up sign-in on the device that will run the task. */
export async function installedAgents(hub: RunnerHub) {
  const agents = await hub.status()
  return Promise.all(agents.map(async agent => agent.installed && setupAgent(profileAgent(agent.runner))
    ? { ...agent, login: await hub.readAccount(agent.runner) } : agent))
}

export async function installAgent(hub: RunnerHub, programs: AgentPrograms, agent: ProfileAgent, signal?: AbortSignal) {
  if (!setupAgent(agent) || !hub.has(agent)) throw new Error('Choose an available agent.')
  const present = async () => (await hub.rescanAgents()).some(row => row.runner === agent && row.installed)
  if (!await present()) {
    await programs.install(agent, signal)
    if (!await present()) throw new Error('Could not find the installed agent.')
  }
  await hub.readAccount(agent, true)
}

/** Shared by the desktop and Linux service. The service also tracks work
 * that must finish before the signed updater can restart the host. */
export function agentSetup(hub: RunnerHub, programs: AgentPrograms, profiles?: RunnerProfiles,
  work: <T>(start: () => Promise<T>) => Promise<T> = start => start()): SetupActions {
  return {
    available: programs.available,
    upgrade: (plan, cancel, allowed) => work(() => hub.upgradeAgent(plan, programs, cancel, allowed)),
    install: (agent, cancel) => work(() => installAgent(hub, programs, agent, cancel)),
    add: profiles && ((agent, allowed) => work(async () => {
      if (!allowed()) throw new Error('Access changed.')
      const profile = await profiles.add(agent, nextAccountName(profiles.list, agent, profiles.defaultNames?.[agent]), undefined, allowed)
      await hub.readAccount(profile.id, true)
      return profile.id
    })),
    rename: profiles && ((runner, name, allowed) => work(async () => {
      await profiles.rename(runner, name, allowed)
      await hub.rescanAgents()
    })),
    signIn: (runner, cancel) => work(() => hub.claudeLogin(runner, cancel)),
    hermes: checkAccess => work(() => hub.remoteHermesSetup(checkAccess))
  }
}
