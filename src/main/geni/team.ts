import { app } from 'electron'
import { mkdir } from 'node:fs/promises'
import path from 'node:path'
import { GENI_LOCAL, type GeniResult, type GeniSnapshot, type GeniWorker, type WorkerPolicy } from '@shared/geni'
import { teamSkills, type TeamRole, type TeamSave, type TeamAgent } from '@shared/geni-team'
import { runsInTerminal } from '@shared/runner'
import { isProfile, type AgentProfile } from '@shared/agent-account'
import { digest, newId, type Check, type GeniWorkspace } from './workspace'
import { recordActivity, type GeniData, type GeniStore } from './store'
import { requireThat } from './validation'

export type SetupConnector = (profile: AgentProfile, role: TeamRole, check: Check) => Promise<void>

function removeBinding(data: GeniData, account: string, id: string) {
  const members = data.teams?.[account]
  const index = members?.findIndex(m => m.id === id) ?? -1
  requireThat(members && index !== -1, 'This team changed. Open it again.')
  const [removed] = members.splice(index, 1)
  data.jobs = data.jobs.filter(j => j.call.team?.id !== id)
  return removed
}

export function removeRole(store: GeniStore, account: string, id: string, now: number, check: Check) {
  return store.update(data => {
    check()
    const old = removeBinding(data, account, id)
    recordActivity(data, now, 'Removed team role', teamSkills[old.role].name)
    return { message: 'Role and its schedule removed. Your CLI profile and connectors are unchanged.' }
  })
}

/** Resolve a profile under the same worker, folder and sign-in grants for
 * both Inbox and Calendar. The caller commits the policy with its binding. */
export async function prepareProfile(worker: GeniWorker, view: GeniSnapshot, account: string, store: GeniStore,
  workspace: GeniWorkspace, check: Check, folderChoice?: string, prepareFolder = false) {
  const local = worker.device === GENI_LOCAL
  const stale = 'The profile changed. Choose it again.'
  const before = store.data.policies.find(p => p.id === worker.id)
  requireThat(before?.pool !== 'geni' || before.manager === account, 'Review the shared sign-in in Worker access first.')
  requireThat(!folderChoice || local && !worker.folder, 'Review the current working folder in Worker access.')
  let folder = worker.folder || folderChoice
  if (!folder && local && prepareFolder) {
    folder = path.join(app.getPath('userData'), 'team-work', digest(account, worker.id))
    await mkdir(folder, { recursive: true, mode: 0o700 })
  }
  requireThat(folder, 'Choose a working folder on the desktop that runs this profile.')
  check()
  const policy: WorkerPolicy = await workspace.bindWorker({
    ...before, id: worker.id, folder, auto: worker.auto, mailbox: worker.mailbox, login: worker.login?.tag,
    teamOnly: !worker.folder || before?.teamOnly
  }, worker)
  const policies = store.data.policies.filter(p => p.id !== worker.id).concat(policy)
  const selected = async () => {
    const current = (await workspace.workers(view.sessions, policies)).find(w => w.id === worker.id)
    check()
    requireThat(current?.start && current.online && !current.accountChanged && current.scope &&
      current.login?.tag === worker.login?.tag && current.folder === policy.folder, stale)
    return current.scope
  }
  const scope = await selected()
  return { before, policy, scope, selected }
}

/** Keep connections and credentials inside the selected CLI profile. Only the
 * owner can prepare a working directory or authorize a connector installation. */
export async function saveRole(c: TeamSave, view: GeniSnapshot, account: string, store: GeniStore,
  workspace: GeniWorkspace, connect: SetupConnector | undefined, check: Check, prepareFolder = false): Promise<GeniResult> {
  check()
  const worker = view.workers.find(w => w.id === c.worker && w.scope === c.scope)
  const stale = 'The profile changed. Choose it again.'
  requireThat(worker && worker.online && !worker.accountChanged && !runsInTerminal(worker.runner), stale)
  requireThat(!worker.mailbox || c.role === 'email', 'This profile is reserved for email.')
  requireThat(worker.login?.state !== 'signed-out', 'Finish signing in to the CLI first.')
  const local = worker.device === GENI_LOCAL
  const profile = local && view.profiles?.find(p => p.id === worker.runner)
  requireThat(!isProfile(worker.runner) || !local || profile, stale)
  requireThat(c.billing !== 'subscription' || worker.login?.tag || !['claude', 'codex'].includes(profile ? profile.agent : worker.runner),
    'Confirm your CLI subscription sign-in first, or choose API + MCP for an API profile.')
  requireThat(c.connector === 'existing' || profile && connect && isProfile(profile.id),
    'Choose a separate local Claude Code or Codex profile to add a connector.')
  // The role belongs to a particular CLI on one device. An additional
  // mailbox must never replace another profile or cancel its schedule.
  const matches = (m: TeamAgent) => m.role === c.role && m.worker === c.worker
  const previous = store.data.teams?.[account]?.find(matches)
  requireThat(previous?.id === c.previous, 'The team changed. Open it again.')
  const { before, policy, scope, selected } = await prepareProfile(worker, view, account, store, workspace, check, c.folder, c.auto || prepareFolder)
  if (c.connector === 'managed' && profile && connect) {
    await connect(profile, c.role, check)
    requireThat(await selected() === scope, stale)
  }
  const saved: TeamAgent = { id: newId(), role: c.role, worker: worker.id, scope,
    billing: c.billing, auto: c.auto, connector: c.connector }
  await store.update(data => {
    check()
    requireThat(digest(data.policies.find(p => p.id === worker.id)) === digest(before), stale)
    const teams = data.teams ??= {}
    const members = teams[account] ??= []
    requireThat(members.find(matches)?.id === c.previous, 'The team changed. Open it again.')
    requireThat(previous || members.length < 64, 'Remove an unused assignment before adding another.')
    if (previous) removeBinding(data, account, previous.id)
    data.policies = data.policies.filter(p => p.id !== worker.id).concat(policy)
    members.push(saved)
    recordActivity(data, view.now, 'Set up ' + teamSkills[c.role].name, worker.name + ' · ' + worker.host)
  })
  return { id: saved.id, message: 'Profile saved. Run a first check to confirm access.' }
}
