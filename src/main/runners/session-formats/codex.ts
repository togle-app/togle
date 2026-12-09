import { list, text } from '../jsonrpc'
import codex from './codex.json'
import { recordReaders } from './reader'

export const codexFormat = { ...codex, read: recordReaders(codex.records) }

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
