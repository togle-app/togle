import type { Settings } from './types'
import type { SettingsPatch } from './api'

/** Keep private context, account and hardware identifiers, connection
 * details, launch commands and any new settings out of tool output. */
export function readSetting(s: Settings, field: string): unknown {
  const sections = {
    provider: s.provider, hotkeys: s.hotkeys,
    appearance: { theme: s.appearance.theme },
    meetings: { notice: s.meetings.notice, apps: s.meetings.apps, confirmNames: s.meetings.confirmNames },
    microphone: { suggestions: s.microphone.suggestions, autoStart: s.microphone.autoStart },
    tasks: { notices: s.tasks.notices, finished: s.tasks.finished, notificationPreviews: s.tasks.notificationPreviews,
      view: s.tasks.view, sortBySubject: s.tasks.sortBySubject },
    dictation: { mode: s.dictation.mode, polish: s.dictation.polish, speech: s.dictation.speech, showBar: s.dictation.showBar },
    assist: { auto: s.assist.auto, autoNotes: s.assist.autoNotes, rememberCalls: s.assist.rememberCalls,
      voiceLabels: s.assist.voiceLabels, rememberVoices: s.assist.rememberVoices },
    transcription: { language: s.transcription.language },
    window: { opacity: s.window.opacity, alwaysOnTop: s.window.alwaysOnTop, keepOutOfCaptures: s.window.keepOutOfCaptures },
    updates: { automatic: s.updates.automatic, installOnQuit: s.updates.installOnQuit }
  }
  const path = field.split('.')
  if (!Object.hasOwn(sections, path[0]) || path.length > 2) return
  const section = sections[path[0] as keyof typeof sections]
  if (path.length === 1) return section
  if (section && typeof section === 'object' && Object.hasOwn(section, path[1])) return Reflect.get(section, path[1])
}

/** Never forward an arbitrary settings object supplied by a model. */
export function settingPatch(field: string, value: string): SettingsPatch | undefined {
  const enabled = value === 'true'
  if (field === 'appearance.theme' && ['dark', 'light', 'system'].includes(value))
    return { appearance: { theme: value as 'dark' | 'light' | 'system' } }
  if (field === 'tasks.view' && (value === 'session' || value === 'cards')) return { tasks: { view: value } }
  if (value !== 'true' && value !== 'false') return
  switch (field) {
    case 'tasks.notices': return { tasks: { notices: enabled } }
    case 'tasks.finished': return { tasks: { finished: enabled } }
    case 'tasks.notificationPreviews': return { tasks: { notificationPreviews: enabled } }
    case 'tasks.sortBySubject': return { tasks: { sortBySubject: enabled } }
    case 'meetings.notice': return { meetings: { notice: enabled } }
    case 'meetings.confirmNames': return { meetings: { confirmNames: enabled } }
    case 'dictation.polish': return { dictation: { polish: enabled } }
    case 'dictation.showBar': return { dictation: { showBar: enabled } }
  }
}
