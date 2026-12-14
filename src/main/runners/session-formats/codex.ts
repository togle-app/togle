import type { TaskState } from '@shared/runner'
import { list, text } from '../jsonrpc'
import codex from './codex.json'
import { contentText, recordReaders } from './reader'

export const codexFormat = { ...codex, read: recordReaders(codex.records) }

/** Only a request for the person makes a thread Waiting. Other flags describe activity. */
export function codexWaitingFor(status: unknown): string | undefined {
  const flags = list(codexFormat.read.threadStatus(status).activeFlags)
  if (codexFormat.listing.waitingOnApproval.some(flag => flags.includes(flag))) return 'approval'
  if (codexFormat.listing.waitingOnQuestion.some(flag => flags.includes(flag))) return 'an answer'
}

export function codexState(status: unknown): TaskState {
  const thread = codexFormat.read.threadStatus(status)
  if (thread.type === 'systemError') return 'failed'
  if (thread.type === 'active') return codexWaitingFor(thread) ? 'waiting' : 'working'
  return 'idle'
}

/** The same assistant item can reach Chat live or in a saved turn. */
export function codexReply(item: Record<string, unknown>): string {
  return text(item.text).trim() || contentText(item.content, codexFormat.read.contentPart).trim()
}

export function codexPage(value: unknown): { items: unknown[]; next: string | null } {
  const page = codexFormat.read.page(value)
  return { items: list(page.data), next: text(page.nextCursor) || null }
}

export function codexThreadReply(value: unknown) {
  const reply = codexFormat.read.threadReply(value)
  return { thread: codexFormat.read.thread(reply.thread), serviceTier: reply.serviceTier }
}

export function codexTurnReply(value: unknown) {
  return codexFormat.read.turn(codexFormat.read.turnReply(value).turn)
}

export function codexItemReply(value: unknown) {
  const reply = codexFormat.read.turnItem(value)
  return { turnId: reply.turnId, item: codexFormat.read.item(reply.item) }
}
