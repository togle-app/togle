import type { GeniConnection, GeniRoute } from '@shared/geni'
import type { AIProfile, Lane, Settings } from '@shared/types'

/** Preview the same selection used by routedProvider and by the unpinned
 * providers. A plan can conserve usage only when no task pins a model.
 * The provider confirms the actual selection again when a request starts. */
export function geniRoutes(settings: Pick<Settings, 'provider' | 'chatgpt' | 'claude' | 'compat'>,
  source: string, profile: AIProfile | undefined, lookup: (id: string) => GeniRoute, tools: boolean): Omit<GeniConnection, 'tokens'> {
  const primary = lookup(source)
  const route = (lane: Lane) => {
    const task = profile?.tasks[lane]
    const connection = task && task.sourceId !== source ? lookup(task.sourceId) : primary
    const model = task ? task.model : settings.provider === 'chatgpt' ? settings.chatgpt.lanes[primary.saving ? 'quick' : lane].model :
      settings.provider === 'claude' ? settings.claude.lanes[lane].model : settings.compat.model
    return { ...connection, model: model || undefined }
  }
  const result: Omit<GeniConnection, 'tokens'> = { ...route('deep'), tools }
  for (const lane of ['quick', 'vision', 'background'] as const) {
    const other = route(lane)
    if (other.model !== result.model || (profile && profile.tasks[lane].sourceId !== source))
      (result.routes ??= {})[lane] = other
  }
  return result
}
