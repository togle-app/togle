import type { ChatFollowNote } from './chat-follow'
import type { RelayPass } from './cloudflare-client'
import type { PhoneQuery, WirePhoneReport } from './phone-report'
import type { PairingApprovalNote } from './pairing-approval'
import type { RemoteTerminalFrame, RemoteTerminalRequest } from './remote-terminal'
import type { TaskListRequest, TaskSyncFeatures } from './task-changes'
import type { TaskDeliveryAck, TaskDeliveryFeatures, TaskDeliveryNote } from './task-delivery'
import type { HostUpdateStatus } from './updates'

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
