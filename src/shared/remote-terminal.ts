/** Terminal traffic lives inside encrypted device messages. Coordinates and sizes are in terminal cells. */
import { MAX_TERMINAL_PANES } from './terminal-layout'
export type RemoteTerminalRequest =
  | { op: 'open'; task: string; pane?: number; shell?: string; cursor?: TerminalCursor; resume?: string; size?: TerminalSize; outputReceipts?: true; screenCompression?: true }
  | { op: 'open'; setup: 'hermes'; token: string; cursor?: never; resume?: never; size?: never; outputReceipts?: true; screenCompression?: true }
  | { op: 'open'; review: string; cursor?: never; resume?: never; size?: never; outputReceipts?: true; screenCompression?: true }
  | { op: 'read'; lease: string; from: number }
  | { op: 'watch'; lease: string; from: number }
  | { op: 'keep'; lease: string; from: number; queued?: true }
  | { op: 'receipt'; lease: string; from: number }
  | { op: 'sync'; lease: string; sequence: number; from: number; input?: string; size?: TerminalSize; watch?: true }
  | { op: 'close'; lease: string }

export interface RemoteTerminalFrame {
  lease: string
  data: string
  next: number
  end: number
  reset?: true
  /** A full screen encoded as base64 deflate data. Live PTY output stays uncompressed. */
  compressed?: true
  reply?: true
  /** Opens an independent output read while keyboard input is in flight. */
  read?: true
  /** Accepts several ordered keyboard batches before acknowledging them. */
  pipelined?: true
  /** The host can push screen output while the lease is open. */
  streaming?: true
  /** The first sync can start live output together with the initial resize. */
  watchOnSync?: true
  /** The host applied the size sent with open. */
  sized?: true
  /** How big the terminal is, with each whole screen that someone gets who only watches it. */
  size?: TerminalSize
  /** Limit live output until the viewer confirms that it has applied it. */
  outputReceipts?: true
  stream?: string
}

export type TerminalCursor = { stream: string; from: number }
export type TerminalSize = { cols: number; rows: number }

// Also leave space for JSON escaping and the relay's encrypted envelope.
export const TERMINAL_CHUNK = 12_000
export const TERMINAL_SCREEN_CHUNK = 4 * TERMINAL_CHUNK
export const TERMINAL_SCREEN_BYTES = 384 * 1024
export const TERMINAL_INPUT = 12_000
export const TERMINAL_INPUT_WINDOW = 6
// Leave room for a keep reply and its retry, even when nearly the full request timeout passes twice.
export const TERMINAL_LEASE_MS = 24_000
export const TERMINAL_DISCONNECTED = 'The terminal was disconnected.'
export const TERMINAL_TIMED_OUT = 'The remote terminal connection timed out.'
const counter = (value: unknown): value is number => typeof value === 'number' && Number.isSafeInteger(value) && value >= 0
const dimension = (value: unknown): value is number => counter(value) && value >= 2 && value <= 500
function validSize(value: unknown): boolean {
  const size = value as Partial<TerminalSize> | null | undefined
  return size === undefined || (!!size && typeof size === 'object' && dimension(size.cols) && dimension(size.rows))
}
export const terminalId = (value: unknown): value is string => typeof value === 'string' && /^[A-Za-z0-9_-]{22}$/.test(value)

export const paneId = (value: unknown): value is string =>
  typeof value === 'string' && /^pane\/[A-Za-z0-9_-]{22}$/.test(value)

export function terminalRequest(value: unknown): value is RemoteTerminalRequest {
  if (!value || typeof value !== 'object') return false
  const given = value as Record<string, unknown>
  if (given.shell !== undefined && (given.op !== 'open' || 'setup' in given || 'review' in given || !paneId(given.shell))) return false
  if (given.pane !== undefined && (given.op !== 'open' || 'setup' in given || 'review' in given ||
    !counter(given.pane) || given.pane < 1 || given.pane >= MAX_TERMINAL_PANES)) return false
  if (given.op === 'open') {
    if ((given.outputReceipts !== undefined && given.outputReceipts !== true) ||
        (given.screenCompression !== undefined && given.screenCompression !== true)) return false
    if ('setup' in given) return given.setup === 'hermes' && typeof given.token === 'string' && /^[A-Za-z0-9_-]{43}$/.test(given.token) &&
      given.task === undefined && given.review === undefined && given.cursor === undefined && given.resume === undefined && given.size === undefined
    if ('review' in given) return typeof given.review === 'string' && /^(?:[a-f0-9]{24}|[A-Za-z0-9_-]{43})$/.test(given.review) &&
      given.task === undefined && given.cursor === undefined && given.resume === undefined && given.size === undefined
    const cursor = given.cursor as Partial<TerminalCursor> | null | undefined
    return typeof given.task === 'string' && given.task.length > 0 && given.task.length <= 200 &&
      (cursor === undefined || (!!cursor && terminalId(cursor.stream) && counter(cursor.from))) &&
      (given.resume === undefined || terminalId(given.resume)) && validSize(given.size)
  }
  if (!terminalId(given.lease)) return false
  if (given.op === 'close') return true
  if (given.op === 'keep') return counter(given.from) && (given.queued === undefined || given.queued === true)
  if (given.op === 'read' || given.op === 'watch' || given.op === 'receipt') return counter(given.from)
  if (given.op !== 'sync' || !counter(given.sequence) || !counter(given.from) ||
    (given.watch !== undefined && given.watch !== true) ||
    (given.input !== undefined && (typeof given.input !== 'string' || given.input.length > TERMINAL_INPUT))) return false
  return validSize(given.size)
}

export function terminalFrame(value: unknown): value is RemoteTerminalFrame {
  if (!value || typeof value !== 'object') return false
  const frame = value as Partial<RemoteTerminalFrame>
  const dataLimit = frame.compressed === true ? TERMINAL_SCREEN_CHUNK : TERMINAL_CHUNK + 256
  return terminalId(frame.lease) && typeof frame.data === 'string' && frame.data.length <= dataLimit &&
    counter(frame.next) && counter(frame.end) && frame.end >= frame.next &&
    (frame.compressed === undefined || (frame.compressed === true && frame.reset === true && frame.next === frame.end && frame.reply === undefined)) &&
    (frame.reset === undefined || frame.reset === true) && (frame.reply === undefined || frame.reply === true) &&
    (frame.read === undefined || frame.read === true) && (frame.pipelined === undefined || frame.pipelined === true) &&
    (frame.streaming === undefined || frame.streaming === true) && (frame.watchOnSync === undefined || frame.watchOnSync === true) &&
    (frame.outputReceipts === undefined || frame.outputReceipts === true) && (frame.sized === undefined || frame.sized === true) &&
    (frame.size === undefined || (frame.reset === true && validSize(frame.size))) &&
    (frame.stream === undefined || terminalId(frame.stream))
}
