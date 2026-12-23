import type { GeniMessage, GeniSnapshot } from './geni'

/** Stable Togle destinations. The renderer chooses the actual controls. */
export const desktopPlaces = {
  connections: 'AI connections', agentSettings: 'Agent settings', devices: 'Devices', keys: 'Keyboard shortcuts',
  speech: 'Speech recognition', dictation: 'Voice typing', appearance: 'Appearance', appUpdates: 'App updates',
  meetingSettings: 'Meeting settings', recordings: 'Meeting recordings', addClaude: 'Add Claude Code', addCodex: 'Add Codex',
  existingProfile: 'Use a CLI configuration folder', newWorkspace: 'New workspace'
} as const
export const places = {
  ...desktopPlaces, preferences: 'Togle settings',
  todo: 'Tasks', agents: 'Agents', inbox: 'Inbox', meetings: 'Meetings', usage: 'Usage', calls: 'Scheduled jobs',
  checks: 'To-do checks', accounts: 'Agent accounts', models: 'Chat model', activity: 'Activity',
  decisions: 'Decisions', updates: 'Agent updates', settings: 'Assistant settings', skills: 'My skills',
  spaces: 'Workspaces', calendars: 'Calendars', workers: 'Worker access', memory: 'Memory', sessions: 'Agent sessions',
  newJob: 'Schedule a job', newMeeting: 'Schedule a meeting', newTodo: 'Add a to-do', newSkill: 'Create a skill', goal: 'Goal'
} as const
export type GeniPlace = keyof typeof places
export const isPlace = (key: unknown): key is GeniPlace => typeof key === 'string' && Object.hasOwn(places, key)
export type NativePlace = Exclude<keyof typeof desktopPlaces, 'addClaude' | 'addCodex' | 'existingProfile' | 'newWorkspace' | 'recordings'> | 'preferences' | 'todo' | 'agents' | 'inbox' | 'meetings' | 'accounts'
export type GeniUICommand = { action: 'open'; screen: GeniPlace; draft?: string } | { action: 'back' | 'review' }
export const draftScreens = ['newJob','newMeeting','newTodo','newSkill','goal']
export function validUI(value: unknown): value is GeniUICommand {
  if (!value || typeof value !== 'object' || Array.isArray(value)) return false
  const {action, screen, draft} = value as Record<string, unknown>
  if (action === 'review' || action === 'back') return Object.keys(value).length === 1
  return action === 'open' && isPlace(screen) && Object.keys(value).every(k => ['action','screen','draft'].includes(k)) &&
    (draft === undefined || draftScreens.includes(screen) && typeof draft === 'string' && !!draft.trim() && draft.length <= 160 && !/[\x00-\x1f]/.test(draft))
}
/** Only an explicit, validated destination can be reopened from a reply.
 * Reading history never runs a command. Back and Review are single-use. */
export function messageDestination(message: GeniMessage, phone = false) {
  if (message.role !== 'assistant') return
  const { ui, place } = message
  if (ui && (!validUI(ui) || ui.action !== 'open')) return
  const target = ui ?? (isPlace(place) ? { screen: place, draft: undefined } : undefined)
  if (!target || (phone && Object.hasOwn(desktopPlaces, target.screen))) return
  return target
}

export const wantsScreen = (words: string) =>
  /^(?:(?:please|can you|could you|would you)\s+)*(?:show(?: me)?|open|take me to|go to|bring up|switch to|navigate to|pull up)\s+/i.test(words.trim())

/** Obvious navigation never needs a model request. Keep compound questions for the assistant. */
export function requestedScreen(words: string, view: GeniSnapshot) {
  if (!wantsScreen(words)) return
  const target = words.trim().toLowerCase().replace(/^(?:(?:please|can you|could you|would you)\s+)*(?:show(?: me)?|open|take me to|go to|bring up|switch to|navigate to|pull up)\s+/, '')
    .replace(/^(?:my |the |our |all )+/, '').replace(/[?!.]+$/, '').trim()
  const choices: [GeniPlace, RegExp][] = [
    ['todo', /^(?:to[ -]?dos?|tasks?)(?: list)?$/], ['agents', /^(?:agents?|sessions?|agent sessions)$/],
    ['inbox', /^(?:inbox|background agents?|communications?)$/],
    ['meetings', /^(?:my )?meetings?(?: list| help)?$/], ['accounts', /^(?:(?:agent|claude|codex) )?(?:accounts?|profiles?|sign[ -]?ins?)$/],
    ['usage', /^(?:(?:agent|token|account) )?(?:usage|limits?|quota)$/],
    ['checks', /^to[ -]?do checks?$/], ['models', /^(?:geni |chat |ai )?models?(?: picker)?$/],
    ['activity', /^(?:geni |your )?activity$/], ['decisions', /^(?:waiting |pending )?(?:requests?|approvals?|decisions?|blockers?)$/],
    ['calls', /^(?:(?:scheduled|agent) )*(?:calls?|jobs?)$/], ['updates', /^(?:agent )?(?:updates|progress)$/],
    ['preferences', /^(?:togle )?(?:preferences|settings)$/], ['connections', /^(?:ai connections?|ai settings|api settings)$/],
    ['addCodex', /^(?:add |new )codex(?: (?:profile|account))?$/], ['addClaude', /^(?:add |new )claude(?: code)?(?: (?:profile|account))?$/],
    ['existingProfile', /^(?:existing )?cli (?:configuration|profile) folders?$/], ['agentSettings', /^agent settings$/],
    ['devices', /^(?:paired )?devices?$/], ['keys', /^(?:keyboard shortcuts|keys|hotkeys)$/], ['speech', /^speech(?: recognition)?$/],
    ['appearance', /^(?:theme|appearance)$/], ['appUpdates', /^(?:togle|app) updates$/], ['dictation', /^(?:voice typing|dictation)$/],
    ['recordings', /^(?:meeting )?recordings$/], ['meetingSettings', /^meeting settings$/], ['calendars', /^calendars?$/],
    ['spaces', /^(?:geni )?workspaces?$/], ['workers', /^worker access$/], ['memory', /^(?:your |geni )?memory$/],
    ['newJob', /^(?:new|schedule a) job$/], ['newMeeting', /^(?:new|schedule a) meeting$/], ['newTodo', /^new to[ -]?do$/],
    ['settings', /^(?:geni|assistant|your) settings$/], ['skills', /^(?:geni |your )?skills$/]
  ]
  const place = choices.find(([, pattern]) => pattern.test(target))?.[0]
  if (place) return { place }
  const name = target.replace(/^(?:agent |session )/, '').replace(/ session$/, '')
  const sessions = view.sessions.filter(s => s.online && !s.accountChanged &&
    [s.title, s.agent, s.agent + ' on ' + s.host, s.title + ' on ' + s.host].some(t => t.toLowerCase() === name))
  if (sessions.length) return { sessions }
}
