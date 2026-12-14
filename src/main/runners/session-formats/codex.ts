import type { TaskState } from '@shared/runner'
import { list, text } from '../jsonrpc'
import codex from './codex.json'
import { contentText, groupOf, recordReaders } from './reader'

export const codexFormat = { ...codex, read: recordReaders(codex.records) }
const notificationKind = groupOf(codex.notifications)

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

/** Notifications describe a thread. They cannot grant access or answer a request.
 * Ignore unfamiliar shapes until the host knows what they mean. */
export function codexNotification(method: string, params: unknown) {
  const kind = notificationKind(method)
  if (!kind) return
  const event = codexFormat.read.notification(params)
  const threadId = text(event.threadId)
  if (!threadId) return
  switch (kind) {
    case 'threadStatus': {
      const status = codexFormat.read.threadStatus(event.status)
      if (!Object.hasOwn(codex.records.threadStatus.values.type, text(status.type))) return
      return { kind, threadId, status }
    }
    case 'threadName':
      if (typeof event.name !== 'string' && typeof event.threadName !== 'string') return
      return { kind, threadId, name: text(event.name) || text(event.threadName) }
    case 'threadSettings':
      if (event.serviceTier !== null && typeof event.serviceTier !== 'string') return
      return { kind, threadId, serviceTier: event.serviceTier }
    case 'turnStarted':
    case 'turnCompleted': {
      const turn = codexTurnReply(params)
      if (!text(turn.id)) return
      return { kind, threadId, turn }
    }
    case 'itemStarted':
    case 'itemCompleted': {
      const { item, turnId } = codexItemReply(params)
      if (!Object.hasOwn(codex.records.item.values.type, text(item.type))) return
      return { kind, threadId, turnId: text(turnId), item }
    }
    case 'requestResolved': {
      const id = event.requestId
      if (typeof id !== 'string' && !(typeof id === 'number' && Number.isSafeInteger(id))) return
      return { kind, threadId, requestId: id }
    }
  }
}
