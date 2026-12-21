import { profileAgent } from './agent-account'
import { splitPictures } from './pasted-pictures'
import type { LogEntry, TaskView } from './runner'
import type { SentMessage } from './sent-messages'

type Receipt = 'togle_queue' | 'agent_queue' | 'sending' | 'handed_to_agent' | 'failed'
type Source = { provider: 'codex' | 'claude' | 'hermes'; profile: string; thread: string }
type Pending = { text: string; receipt: Receipt }

export type NativeChatWindowCopy = {
  format: 'togle-legacy-chat-window-1'
  source: Source
  draft: string
  unsent: Pending[]
}

export function nativeChatSource(task: Pick<TaskView, 'runner' | 'id' | 'sessionId' | 'accountChanged' | 'background'>): Source | undefined {
  const provider = profileAgent(task.runner)
  const thread = task.sessionId || task.id
  if (task.accountChanged || task.background ||
      (provider !== 'codex' && provider !== 'claude' && provider !== 'hermes') ||
      ![task.runner, thread].every(id => /^[a-z0-9_-]{1,128}$/i.test(id))) return
  return { provider, profile: task.runner, thread }
}

export function nativeChatWindowCopy(source: Source, draft: string, held: readonly string[],
  agentQueue: readonly string[], entries: readonly LogEntry[], tail: readonly SentMessage[]) {
  const paths: string[][] = []
  const row = (text: string, receipt: Receipt): Pending => {
    const { words, files } = splitPictures(text)
    paths.push(files)
    return { text: words, receipt }
  }
  const unsent = [
    ...agentQueue.map(text => row(text, 'agent_queue')),
    ...held.map(text => row(text, 'togle_queue')),
    ...entries.filter(entry => entry.kind === 'you' && entry.delivery === 'sent' && !entry.queued)
      .map(entry => row(entry.text, 'handed_to_agent')),
    ...tail.map(message => row(message.text, message.state === 'sent' ? 'handed_to_agent' : message.state))
  ]
  const copy: NativeChatWindowCopy = { format: 'togle-legacy-chat-window-1', source, draft, unsent }
  return { copy, paths }
}

export function validateNativeChatWindowCopy(input: unknown, source: Source): NativeChatWindowCopy {
  const copy = input as Partial<NativeChatWindowCopy> | null
  if (!copy || copy.format !== 'togle-legacy-chat-window-1' || copy.source?.provider !== source.provider ||
      copy.source.profile !== source.profile || copy.source.thread !== source.thread)
    throw new Error('The conversation changed. Reopen it to export its draft and receipts.')
  const fits = (text: unknown): text is string => typeof text === 'string' && new TextEncoder().encode(text).length <= 12_000
  const receipts: readonly Receipt[] = ['agent_queue', 'togle_queue', 'sending', 'handed_to_agent', 'failed']
  if (!fits(copy.draft) || !Array.isArray(copy.unsent) || copy.unsent.length > 16 ||
      !copy.unsent.every(row => row && fits(row.text) && receipts.includes(row.receipt)))
    throw new Error('The draft or pending messages exceed the Native Dev import limits.')
  return { format: copy.format, source, draft: copy.draft, unsent: copy.unsent.map(({ text, receipt }) => ({ text, receipt })) }
}
