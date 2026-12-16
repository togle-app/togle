import { loginLabel, profileAgent, type ProfileAgent } from './agent-account'
import { GENI_LOCAL, geniWorkerId, type GeniSnapshot } from './geni'
import type { SpaceChoice } from './geni-space'

const providerName = (agent: ProfileAgent) => agent === 'claude' ? 'Claude Code' : 'Codex'

/** Keep identity, usage pools and workspace permissions independent. In
 * particular, a shared limit never grants another device access to a goal. */
export function accountGroups(view: GeniSnapshot) {
  const current = view.spaces?.find(space => space.current)
  const choices: SpaceChoice[] = [...(view.setup?.choices ?? [])]
  for (const w of view.workers) if (!choices.some(row => row.id === w.id)) choices.push({
    id: w.id, name: w.name, host: w.host, selected: true, login: w.login?.tag, status: w.login?.state,
  })
  // A just-created local profile may still be waiting for its first reading.
  for (const p of view.profiles ?? []) {
    const id = geniWorkerId(GENI_LOCAL, p.id)
    if (!choices.some(row => row.id === id)) choices.push({
      id, name: providerName(p.agent) + ' · ' + p.name, host: view.host, selected: false
    })
  }
  const entries = choices.map(row => {
    const profile = view.profiles?.find(p => geniWorkerId(GENI_LOCAL, p.id) === row.id)
    const worker = view.workers.find(w => w.id === row.id)
    const owner = row.assigned || (row.selected && current?.name)
    const changed = !!(row.mismatch || worker?.accountChanged)
    const status = changed ? 'Sign-in changed' : loginLabel(row.status && {state: row.status})
    const label = worker?.account || profile?.name
    const name = label && !row.name.endsWith(' · ' + label) ? row.name + ' · ' + label : row.name
    const runner = row.id.slice(row.id.lastIndexOf('/') + 1)
    const key = row.status === 'verified' && row.login && !changed
      ? JSON.stringify([profileAgent(runner), row.login]) : JSON.stringify([row.id])
    return { row, worker, profile, key, owner, name, changed, status }
  })
  const groups = new Map<string, typeof entries>()
  for (const entry of entries) {
    const group = groups.get(entry.key) ?? []
    group.push(entry)
    groups.set(entry.key, group)
  }
  return [...groups.values()]
}
