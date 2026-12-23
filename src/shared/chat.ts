import type { ChatAttachment } from './remote-attachments'
import { hideSecrets } from './secret-redaction'

/** The conversation shared by desktop and phone. A history row is never an actionable
 * permission request. The host publishes live requests separately with their own IDs. */
export type ChatActivity = {
  kind: 'you' | 'agent' | 'work'
  text: string
  id?: number
  at?: number
  replyTo?: string
  delivery?: 'sent' | 'delivered'
  queued?: true
  attachments?: ChatAttachment[]
}

export const RECORD_WORDS_MOST = 20_000
export const CHAT_PROGRESS_CHARS = 600

/** A short, plain-text preview. Redact before clipping so a cut cannot expose a partial secret. */
export function chatProgress(raw: string): string {
  const line = hideSecrets(raw).replace(/\s+/g, ' ').trim()
  return line.length <= CHAT_PROGRESS_CHARS ? line
    : line.slice(0, CHAT_PROGRESS_CHARS - 1).replace(/[\uD800-\uDBFF]$/, '').trimEnd() + '…'
}

/** Preserve the conclusion as well as the beginning. Mask before choosing an excerpt so
 * cutting through a credential cannot separate a value from the label that identifies it. */
export function chatReply(raw: string, limit = RECORD_WORDS_MOST): string {
  if (raw.length <= limit) return raw
  const words = hideSecrets(raw)
  if (words.length <= limit) return words
  const gap = '\n\n…\n\n'
  const available = limit - gap.length
  const head = Math.floor(available * 2 / 3)
  return words.slice(0, head).replace(/[\uD800-\uDBFF]$/, '').trimEnd() + gap +
    words.slice(-(available - head)).replace(/^[\uDC00-\uDFFF]/, '').trimStart()
}
