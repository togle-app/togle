import type { GeniSnapshot } from './geni'

/** Screens a conversation may reveal. No URLs, script, coordinates or write actions. */
export const places = {
  todo: 'To-do', agents: 'Agents', meetings: 'Meetings', usage: 'Usage', calls: 'Agent calls',
  checks: 'To-do checks', accounts: 'Agent accounts', models: 'Chat model', activity: 'Activity',
  decisions: 'Decisions', updates: 'Agent updates', settings: 'Assistant settings', skills: 'My skills'
} as const
export type GeniPlace = keyof typeof places
export const isPlace = (key: unknown): key is GeniPlace => typeof key === 'string' && Object.hasOwn(places, key)
export const wantsScreen = (words: string) =>
  /^(?:(?:please|can you|could you|would you)\s+)*(?:show(?: me)?|open|take me to|go to|bring up|switch to|navigate to|pull up)\s+/i.test(words.trim())

/** Obvious navigation never needs a model request. Keep compound questions for the assistant. */
export function requestedScreen(words: string, view: GeniSnapshot) {
  if (!wantsScreen(words)) return
  const target = words.trim().toLowerCase().replace(/^(?:(?:please|can you|could you|would you)\s+)*(?:show(?: me)?|open|take me to|go to|bring up|switch to|navigate to|pull up)\s+/, '')
    .replace(/^(?:my |the |our |all )+/, '').replace(/[?!.]+$/, '').trim()
  const choices: [GeniPlace, RegExp][] = [
    ['todo', /^(?:to[ -]?dos?|tasks?)(?: list)?$/], ['agents', /^(?:agents?|sessions?|agent sessions)$/],
    ['meetings', /^(?:my )?meetings?(?: list| help)?$/], ['accounts', /^(?:(?:agent|claude|codex) )?(?:accounts?|sign[ -]?ins?)$/],
    ['usage', /^(?:(?:agent|token|account) )?(?:usage|limits?|quota)$/],
    ['checks', /^to[ -]?do checks?$/], ['models', /^(?:geni |chat |ai )?models?(?: picker)?$/],
    ['activity', /^(?:geni |your )?activity$/], ['decisions', /^(?:waiting |pending )?(?:requests?|approvals?|decisions?|blockers?)$/],
    ['calls', /^(?:(?:scheduled|agent) )*(?:calls?|jobs?)$/], ['updates', /^(?:agent )?(?:updates|progress)$/],
    ['settings', /^(?:geni|assistant|your) settings$/], ['skills', /^(?:geni |your )?skills$/]
  ]
  const place = choices.find(([, pattern]) => pattern.test(target))?.[0]
  if (place) return { place }
  const name = target.replace(/^(?:agent |session )/, '').replace(/ session$/, '')
  const sessions = view.sessions.filter(s => s.online && !s.accountChanged &&
    [s.title, s.agent, s.agent + ' on ' + s.host, s.title + ' on ' + s.host].some(t => t.toLowerCase() === name))
  if (sessions.length) return { sessions }
}
