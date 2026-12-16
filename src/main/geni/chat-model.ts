import type { GeniProvider } from './host'
import type { LLMProvider } from '../providers/types'

const toolsFor = (provider: LLMProvider, model: string) => provider.supportsToolsFor?.('deep', model) ?? provider.supportsTools

/** Only the selected connection may offer models. Don't copy provider metadata or credentials to the phone. */
export async function chatModels(source: GeniProvider) {
  const provider = source.chat?.() ?? source.provider
  if (!provider?.listModels) return []
  const seen = new Set<string>()
  const choices = []
  for (const { id, label } of await provider.listModels()) {
    if (!id || id.length > 240 || seen.has(id) || /[\r\n]/.test(id) ||
      /(?:^|[-/])(?:embeddings?|whisper|tts|dall-e|image|transcribe|moderation)(?:-|$)/i.test(id)) continue
    seen.add(id)
    choices.push({ id, label: (label || id).slice(0, 240), tools: toolsFor(provider, id) })
    if (choices.length === 500) break
  }
  return choices
}

/** Override only the deep lane, keeping account identity, meeting and background routes intact. */
export function chatSelection(source: GeniProvider, model?: string): GeniProvider {
  const original = source.provider
  if (!original?.listModels) return source
  const base = source.connection
  if (!model) return { ...source, connection: { ...base, chatModel: null } }
  const chat = source.chat?.() ?? original
  const tools = toolsFor(chat, model)
  const fallback = { name: base.name, model: base.model, windows: base.windows, available: base.available,
    limitedUntil: base.limitedUntil, saving: base.saving }
  const provider: LLMProvider = {
    id: chat.id, supportsTools: tools,
    supportsToolsFor: lane => lane === 'deep' ? tools : original.supportsToolsFor?.(lane) ?? original.supportsTools,
    listModels: () => chat.listModels(),
    stream: (input, options) => input.lane === 'deep'
      ? chat.stream({ ...input, model, fixedModel: true }, options) : original.stream(input, options)
  }
  return { ...source, provider, connection: { ...base, chatModel: model, model, tools,
    routes: { quick: fallback, background: fallback, vision: fallback, ...base.routes } } }
}
