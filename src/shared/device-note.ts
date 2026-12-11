import type { ChatFollowNote } from './chat-follow'
import type { RelayPass } from './cloudflare-client'
import type { PhoneQuery, WirePhoneReport } from './phone-report'
import type { PairingApprovalNote } from './pairing-approval'
import type { RemoteTerminalFrame, RemoteTerminalRequest } from './remote-terminal'
import type { TaskListRequest, TaskSyncFeatures } from './task-changes'
import type { TaskDeliveryAck, TaskDeliveryFeatures, TaskDeliveryNote } from './task-delivery'
import type { HostUpdateStatus } from './updates'
import { LARGE_ATTACHMENT_CHUNK } from './remote-attachments'

export const ATTACHMENT_HEADER_BYTES = 2_048

/** Messages inside an encrypted device connection. Each client handles the actions it supports. */
export type DeviceNote<Book, Action, Result extends object> =
  | ({ kind: 'book'; book: Book; relayPass?: RelayPass; noise?: 1; actionReceiptResume?: true } & TaskSyncFeatures & TaskDeliveryFeatures)
  | TaskDeliveryNote
  | TaskDeliveryAck
  | TaskListRequest
  | ChatFollowNote
  | PairingApprovalNote
  | { kind: 'host-update'; status: HostUpdateStatus; at: number }
  | { kind: 'act'; act: Action; n: string; at: number }
  | ({ kind: 'acted'; n: string; ok: boolean; message?: string; at: number } & Result)
  | { kind: 'act-receipt'; n: string }
  | { kind: 'phone-read'; n: string; at: number; query: PhoneQuery }
  | { kind: 'phone-report'; n: string; report?: WirePhoneReport; error?: 'request-time' }
  | { kind: 'terminal-request'; id: string; at: number; request: RemoteTerminalRequest }
  | { kind: 'terminal-response'; id: string; frame?: RemoteTerminalFrame; error?: string }
  | { kind: 'terminal-output'; frame: RemoteTerminalFrame }

/** Binary attachments carry a small JSON header followed by bytes in the same encrypted message. */
export function readDeviceNote<T>(plain: Buffer): T {
  if (plain[0] !== 0) return JSON.parse(plain.toString('utf8')) as T
  const end = plain.indexOf(0, 1)
  const length = plain.length - end - 1
  if (end <= 1 || end - 1 > ATTACHMENT_HEADER_BYTES || length <= 0 || length > LARGE_ATTACHMENT_CHUNK)
    throw new Error('That attachment chunk is invalid.')
  // Hermes can return a plain Uint8Array when slicing a Buffer subclass.
  const note = JSON.parse(Buffer.from(plain.subarray(1, end)).toString('utf8'))
  const bytes = plain.subarray(end + 1)
  if (note?.kind === 'act' && note.act?.what === 'attachment-chunk' && note.act.data === undefined) note.act.data = bytes
  else if (note?.kind === 'acted' && note.ok === true && note.picture && typeof note.picture === 'object' &&
    !Array.isArray(note.picture) && note.picture.data === undefined) note.picture.data = bytes
  else throw new Error('That attachment chunk is invalid.')
  return note as T
}
