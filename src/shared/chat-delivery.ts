import { CLOCK_AHEAD_MS } from './reach-time'

export const remoteDeliveryLabel = {
  sending: 'Sending', sent: 'Sent to host', delivered: 'Delivered to agent', unconfirmed: 'Delivery unconfirmed'
} as const

/** A terminal submission can be accepted after its receipt times out. Older hosts also send
 * this text. A fresh user entry can resolve it, but retrying the text might submit it twice. */
export const CLAUDE_REPLY_UNCONFIRMED = 'Claude Code did not confirm the reply. Check Terminal before sending it again.'
export const CHECK_TERMINAL = 'Check Terminal. If your reply is still in the draft, press Enter once.'

export function checkTerminal(error?: string): boolean {
  return error === CLAUDE_REPLY_UNCONFIRMED
}

/** Never treat the host's optimistic row or older history loaded later as a late receipt.
 * Allow the same one-minute clock difference as paired device passes. */
export function confirmedAfter(entry: { at?: number; delivery?: string }, sentAt: number): boolean {
  return entry.delivery !== 'sent' && !!entry.at && entry.at >= sentAt - CLOCK_AHEAD_MS
}
