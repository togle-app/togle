import { geniDate, type GeniConnection, type GeniRoute, type GeniSnapshot, type GeniStage, type GeniWork, type GeniWorkKind } from './geni'

export const DEFAULT_ASSISTANT = 'Geni'
export const ASSISTANT_ROLE = 'Personal assistant'
export const ASSISTANT_PURPOSE = 'I track your agents across devices, flag decisions that need you and help before, during and after meetings.'
export const assistantName = (view?: Pick<GeniSnapshot, 'assistant'>) => view?.assistant || DEFAULT_ASSISTANT
export const onBehalf = (name = DEFAULT_ASSISTANT) => name + ' · on your behalf'
export const validAssistantName = (name: unknown): name is string =>
  typeof name === 'string' && name.length <= 24 && name === name.trim() && /^\p{L}[\p{L}\p{M}\p{N} '’.-]*$/u.test(name)

export const workLabels: Record<GeniWorkKind, [active: string, finished: string]> = {
  local: ['Checking local information', 'Answered locally'],
  updates: ['Reading agent updates', 'Read agent updates'],
  analysis: ['Comparing agent progress', 'Compared agent progress'],
  chat: ['Answering your question', 'Answered your question'],
  prep: ['Preparing for a meeting', 'Prepared meeting help'],
  reply: ['Drafting a reply', 'Drafted a reply'],
  recap: ['Summarizing the meeting', 'Summarized the meeting'],
  compare: ['Checking decisions against agent work', 'Compared decisions with agent work'],
  vision: ['Reviewing a screenshot', 'Reviewed a screenshot'],
  suggestion: ['Checking priorities', 'Checked priorities']
}

export const stageLabels: Record<GeniStage, string> = {
  sessions: 'Reading agent updates', usage: 'Checking usage', meetings: 'Checking meeting details',
  tasks: 'Reading your to-dos', settings: 'Checking settings', calls: 'Checking agent calls'
}

export const workAction = (work: GeniWork) => work.stage ? stageLabels[work.stage] : workLabels[work.kind][0]
export const localWork = (work: GeniWork) => work.kind === 'local' || work.kind === 'updates'
export const workModel = (work: GeniWork) => localWork(work) ? 'Local · No AI call' : work.model || work.connection || 'Model unavailable'
export const routeLabel = (route: GeniRoute) => route.model && route.model !== route.name ? route.name + ' · ' + route.model : route.name
export const jobRoutes = (connection: GeniConnection) => [
  ['Chat & planning', connection],
  ['Replies & recaps', connection.routes?.quick ?? connection],
  ['Screenshots', connection.routes?.vision ?? connection],
  ['AI suggestions', connection.routes?.background ?? connection]
] as const

/** Same status on desktop and phone. A connected provider is not an active model request. */
export function assistantStatus(view: GeniSnapshot, replies?: { screen: boolean; suggesting: boolean }) {
  const presence = view.presence
  const active = presence?.active ?? []
  const work = active[0]
  const running = view.runs.filter(r => r.status === 'working' || r.status === 'sending')
  const waiting = view.runs.filter(r => r.status === 'waiting')
  const next = !view.enabled || view.paused ? undefined : view.schedules.filter(j => !j.paused && !j.finished).sort((a, b) => a.due - b.due)[0]
  const route = replies && !work ? view.connection.routes?.[replies.screen ? 'vision' : 'quick'] ?? view.connection : view.connection
  const model = work && !localWork(work) ? work.model || work.connection : route.model
  const connection = work?.connection || route.name
  const context = [view.host, model || connection].filter(Boolean).join(' · ')
  const suggestions = presence?.suggestions ?? (view.proactive ? 'ready' : 'off')
  const monitor = !view.enabled || view.paused ? 'Monitoring on hold' : suggestions === 'off' ? 'Local alerts only' :
    suggestions === 'limited' ? 'AI suggestions on hold for usage' :
    suggestions === 'unavailable' ? 'Suggestions model unavailable' :
    suggestions === 'quiet' ? 'AI suggestions on hold' : 'Watching for changes'
  const busy = work ? workAction(work) + (active.length > 1 ? ' +' + (active.length - 1) : '') :
    replies ? replies.suggesting ? 'Drafting a private reply' : 'Listening for questions' :
    waiting.length ? 'Waiting on ' + waiting.length + ' decision' + (waiting.length === 1 ? '' : 's') :
    running.length ? 'Following ' + running.length + ' delegated task' + (running.length === 1 ? '' : 's') : undefined
  const unavailable = !view.enabled ? 'Off' : view.paused ? 'Paused' : !view.connection.available ? 'Offline' :
    !presence ? 'Activity unavailable' : undefined
  const status = unavailable || busy || (suggestions === 'off' ? 'AI idle · Local alerts on' : monitor)
  const detail = unavailable || busy || 'No AI request in progress'
  return { status, detail, model, connection, context, monitor, active, running, waiting, next, latest: presence?.latest }
}

export function latestWorkLabel(work: NonNullable<NonNullable<GeniSnapshot['presence']>['latest']>) {
  return work.outcome === 'completed' ? workLabels[work.kind][1] : workLabels[work.kind][0] +
    (work.outcome === 'failed' ? ' · Failed' : ' · Stopped')
}

/** Self-report only from the owner's actual state. Never ask a model to guess its own identity. */
export function assistantAnswer(view: GeniSnapshot, text: string): string | undefined {
  const normalize = (s: string) => s.toLowerCase().replace(/[?!.,]+/g, ' ').replace(/’/g, "'").replace(/\s+/g, ' ').trim()
  const words = normalize(text)
  const name = normalize(assistantName(view))
  // A worker can share the assistant's name. Keep ambiguous worker questions
  // on the normal session path, e.g. “What is Claude doing?”
  const byName = words.includes(name) && !view.sessions.some(s => [s.agent, s.runner, s.agent.split(' ')[0]]
    .some(label => normalize(label) === name))
  const questions = words.split(/\s+(?:and\s+)?(?=(?:what|which|who|how)\b)/)
  const topics = new Set<string>()
  for (const question of questions) {
    let q = question.replace(/ (?:right now|now|currently)$/, '')
    if (byName) q = q === 'who is ' + name ? 'who are you' :
      q.replace(' ' + name + "'s ", ' your ').replace(' is ' + name + ' ', ' are you ').replace("'s " + name + ' ', ' are you ')
    q = q.replace('are you currently ', 'are you ')
    if (/^(?:who are you|what(?:'s| is) your (?:name|role|job)|what (?:can|do) you do|how can you help(?: me)?)$/.test(q)) topics.add('role')
    else if (/^what are you (?:doing|working on|watching|monitoring|up to)$/.test(q)) topics.add('status')
    else if (/^(?:what(?:'s| is) your (?:current )?(?:ai |llm )?model|(?:what|which) (?:ai |llm )?(?:model|connection) (?:are you(?: using| running(?: on)?| on)?|do you use))$/.test(q)) topics.add('model')
    else return
  }
  const { detail, active, latest, next, monitor } = assistantStatus(view)
  const answer = ['I’m ' + assistantName(view) + ', your personal assistant.']
  if (topics.has('role')) answer[0] += ' ' + ASSISTANT_PURPOSE + ' You decide what I send or change.'
  if (topics.has('status') || topics.has('model')) {
    answer.push(active.length ? active.map(w => workAction(w) + ' · ' + workModel(w)).join('\n') : detail + '.')
    if (topics.has('status')) {
      answer.push(monitor + ' on ' + view.host + '.')
      if (latest) answer.push('Last activity · ' + latestWorkLabel(latest) + ' · ' + workModel(latest) + ' · ' + geniDate(latest.ended, view.zone))
      if (next) answer.push('Next agent call · ' + geniDate(next.due, view.zone))
    }
  }
  if (topics.has('model')) {
    const routes = jobRoutes(view.connection)
    const choices = routes.map(([, route]) => routeLabel(route) + (route.available ? '' : ' · Offline'))
    answer.push('Configured on ' + view.host + '\n' + (new Set(choices).size === 1 ? choices[0] :
      routes.map(([label], i) => label + ' · ' + choices[i]).join('\n')))
  }
  return answer.join('\n\n')
}
