import type { GeniCall, GeniEventDraft, GeniMode } from './geni'

export type PreferenceArea = GeniMode | 'all'
export type GeniPreference = { id: string; area: PreferenceArea; text: string; version: number }
export type GeniHabit = {
  id: string
  title: string
  detail: string
  at: number
  count: number
  muted?: boolean
  action?: { kind: 'call'; call: GeniCall; edit?: { id: string; version: number } } | { kind: 'skill'; instructions: string; name: string }
}
export type MeetingHint = {
  sources?: string[]
  replies?: boolean
  screen?: string
}
export type GeniMemory = {
  enabled: boolean
  notes: GeniPreference[]
  habits: GeniHabit[]
  favoriteSkills: string[]
  defaultMeeting?: Pick<GeniEventDraft, 'minutes' | 'calendar'>
  meetings: Record<string, MeetingHint>
  quietSuggestions?: boolean
  style?: Partial<Record<GeniMode, string[]>>
  priorities: string[]
  preferredWorkers?: { project: string; worker: string }[]
}
export type MemoryChange =
  | { op: 'learn'; enabled: boolean }
  | { op: 'preference'; id?: string; version?: number; text: string; area: PreferenceArea }
  | { op: 'forget'; id: string; version?: number }
  | { op: 'mute-habit'; id: string; muted: boolean }
  | { op: 'reset-memory' }
export const preferenceArea = (area: PreferenceArea) => area === 'agents' ? 'Managing agents' : area === 'meeting' ? 'Meetings' : 'Everywhere'
/** The user reviews and can change the scope before saving. Never widen a
 * preference to both modes based on keywords. */
export function preferenceScope(text: string | undefined, mode: GeniMode): GeniMode {
  const meeting = /\b(?:meetings?|in[- ]call|calendar|agenda|attendees?|suggested replies)\b/i.test(text ?? '')
  const agents = /\b(?:agents?|sessions?|workers?|usage limits?|scheduled jobs?)\b/i.test(text ?? '')
  return meeting === agents ? mode : meeting ? 'meeting' : 'agents'
}
export const activeHabits = (memory?: GeniMemory) =>
  memory?.enabled ? memory.habits.filter(item => !item.muted && !!item.action) : []

export function preferenceHints(memory: GeniMemory | undefined, mode: GeniMode, request = ''): string[] | undefined {
  if (!memory?.enabled) return
  const words = (s: string) => new Set(s.toLowerCase().match(/[\p{L}\p{N}]{4,}/gu) ?? [])
  const tokens = words(request)
  const score = (note: GeniPreference) => Number(note.area === mode) +
    2 * [...words(note.text)].filter(w => tokens.has(w)).length
  const result = memory.notes.filter(item => item.area === mode || item.area === 'all')
    .sort((a, b) => score(b) - score(a)).slice(0, 5).map(item => item.text)
  for (const hint of memory.style?.[mode] ?? []) {
    if (result.length < 5) result.push('Inferred only when consistent with explicit preferences. ' + hint)
  }
  return result.length ? result : undefined
}
