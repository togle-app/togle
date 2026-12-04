import { createHash } from 'node:crypto'
import type { PhoneQueue } from './phone-report'

export function phoneQueueToken({ revision, messages, canSend, note }: PhoneQueue): string {
  return createHash('sha256').update(JSON.stringify([revision, messages, canSend, note ?? null])).digest().toString('base64url')
}
