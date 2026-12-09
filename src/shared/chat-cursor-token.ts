import { createHash } from 'node:crypto'
import type { ChatCursor } from './phone-report'

export function chatCursorToken({ session, recorded, entries }: ChatCursor): string {
  return createHash('sha256').update(JSON.stringify([session, recorded, entries])).digest().toString('base64url')
}

/** Build the same incremental read from the cursor on either client. */
export function chatReadOptions(cursor?: ChatCursor | null) {
  if (cursor === undefined) return {}
  const token = cursor?.token && chatCursorToken(cursor) === cursor.token ? cursor.token : undefined
  return {
    since: token ? null : cursor && { ...cursor, usageToken: undefined },
    cursorToken: token ?? (true as const),
    ...(cursor === null ? { livePreview: true as const } : {}),
    ...(cursor?.usageToken ? { usageToken: cursor.usageToken } : {})
  }
}
