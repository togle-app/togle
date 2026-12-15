import type { AgentLogin } from './agent-account'
import type { GeniBadge } from './geni'

export type SpaceMember = { id: string; login?: string; existing?: boolean }
export type SpaceChoice = SpaceMember & { name: string; host: string; selected: boolean; assigned?: string; status?: AgentLogin['state']; mismatch?: boolean }
export type SpaceLabel = GeniBadge & { id: string; name: string; current?: boolean }
export type SpaceSetup = {
  /** Only this desktop can review the connections or change membership. */
  sources: { id: string; name: string; available: boolean }[]
  choices: SpaceChoice[]
  source: string
  locked?: boolean
  unreadable?: boolean
  revision: string
  separated: boolean
  archived?: { id: string; name: string; reason?: string }[]
}
export type SpaceChange =
  | { op: 'space-save'; revision: string; id?: string; name: string; source: string; members: SpaceMember[] }
  | { op: 'space-archive'; revision: string; id: string }
  | { op: 'space-restore'; revision: string; id: string }
export const SPACES = 12
export const SPACE_MEMBERS = 60
