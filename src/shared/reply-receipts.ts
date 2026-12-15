import { createHash } from 'node:crypto'
import type { PhoneDelivery } from './phone-report'
import type { RemoteAct } from './reach'
import { attachmentId } from './remote-attachments'

type Reply = Extract<RemoteAct, { what: 'send-message' }>
export type ReplyReceiptCheck = { id: string; digest: string }
export type ReplyReceiptMatch = ReplyReceiptCheck & { delivery: PhoneDelivery }
export const REPLY_RECEIPT_CHECK_LIMIT = 8

export function replyReceiptDigest({ task, text, quote, createdAt, attachments, ifLogin }: Omit<Reply, 'what' | 'id'>): string {
  return createHash('sha256').update(JSON.stringify([task, text, quote, createdAt, ...(attachments ? [attachments] : []), ...(ifLogin ? [ifLogin] : [])])).digest().toString('base64url')
}

export function isReplyReceiptChecks(value: unknown): value is ReplyReceiptCheck[] {
  return Array.isArray(value) && value.length > 0 && value.length <= REPLY_RECEIPT_CHECK_LIMIT && value.every(check =>
    check && attachmentId(check.id) && typeof check.digest === 'string' && /^[A-Za-z0-9_-]{43}$/.test(check.digest))
}

export function isReplyReceiptMatches(value: unknown): value is ReplyReceiptMatch[] {
  return isReplyReceiptChecks(value) && value.every(match => 'delivery' in match && (match.delivery === 'sent' || match.delivery === 'queued'))
}
