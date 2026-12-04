import { createHash } from 'node:crypto'
import type { ChatCursor } from './phone-report'

export function chatCursorToken({ session, recorded, entries }: ChatCursor): string {
  return createHash('sha256').update(JSON.stringify([session, recorded, entries])).digest().toString('base64url')
}
