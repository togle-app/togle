/**
 * How Togle and Togle Studio find and talk to each other on one computer. This file is the same in both apps.
 *
 * Togle Studio writes `link.json` into its own user-data folder each time it starts: where its local socket is
 * (a named pipe on Windows, a Unix socket elsewhere), a token that changes on every start, and how to start the app
 * again. Togle reads the file, connects, sends the token in `hello`, and can then read the microphone's state, watch
 * it change, or ask the microphone to start, stop or show its window. Only the state travels over the link, never
 * audio. A process that can read the file runs as the same user, which is the boundary this relies on.
 *
 * Messages are single-line JSON objects, one per line (UTF-8, `\n`-terminated), at most MICROPHONE_LINK_MAX_LINE bytes.
 */

export const MICROPHONE_LINK_API = 1
/** The app's product name. Electron names its user-data folder after it. */
export const MICROPHONE_PRODUCT = 'Togle Studio'
/** The input that call apps list once Togle Studio is installed. */
export const MICROPHONE_DEVICE = 'Togle Microphone'
export const MICROPHONE_LINK_FILE = 'link.json'
/** `togle-studio://open`, `togle-studio://start`, `togle-studio://stop`. */
export const MICROPHONE_PROTOCOL = 'togle-studio'
export const MICROPHONE_LINK_MAX_LINE = 64 * 1024

/** Labels of the Togle Microphone input as Chromium lists them on Windows, macOS and Linux. */
export function isTogleMicrophoneLabel(label: string | undefined): boolean {
  return !!label && /\bTogle Microphone\b(?! Feed)/i.test(label)
}

export interface MicrophoneLaunch {
  /** Absolute path of the program to run. */
  command: string
  args: string[]
}

export interface MicrophoneLinkFile {
  api: number
  product: string
  version: string
  pid: number
  /** Named pipe (`\\.\pipe\...`) on Windows, Unix socket path elsewhere. */
  socket: string
  /** 64 hex characters, new on every start. */
  token: string
  /** Starts Togle Studio when it isn't running. */
  launch?: MicrophoneLaunch
  startedAt: number
}

export type MicrophoneLinkPhase = 'off' | 'starting' | 'on' | 'error'

export interface MicrophoneLinkState {
  phase: MicrophoneLinkPhase
  /** Why it stopped or can't start, in words for the user. */
  error?: string
  /** The input call apps should use: `Togle Microphone`. */
  device: string
  /** The physical microphone being cleaned. */
  input?: string
  /** The system's default input is Togle Microphone right now, so calls on the default microphone get clean audio. */
  systemDefault: boolean
  /** Which noise model is heard: DeepFilterNet 3, RNNoise, or none (passing the microphone through). */
  engine?: 'deepfilter' | 'rnnoise' | 'bypass'
  /** A calibration or voice profile for this microphone is in use. */
  personalized: boolean
  /** Processing delay of the cleaned audio in milliseconds, so dictation can wait for the last words. */
  bufferMs?: number
  /** Whether the audio driver is installed: `restart` means the computer must restart first. */
  setup?: 'ready' | 'missing' | 'restart'
  /** Togle Studio runs only for someone signed in to it: `signed-out` means it waits for that, in its own window. */
  account?: 'signed-in' | 'signed-out'
  version: string
}

/** Optional additions to v1. Older servers simply open Settings for a review.
 * A review can only focus a Studio control. Permission to record, erase a
 * recording, enroll or sign in is never conveyed over this channel. */
const STUDIO_READS = ['mic.listening', 'mic.access', 'recording.state', 'recording.list', 'plan.status', 'app.info'] as const
export type StudioRead = typeof STUDIO_READS[number]
export const studioRead = (name: unknown): name is StudioRead => STUDIO_READS.some(op => op === name)

const REVIEWS = [
  'mic.unmute', 'mic.refresh', 'mic.system', 'mic.calibrate', 'mic.cancelCalibration', 'mic.resetCalibration', 'mic.meter',
  'recording.request', 'recording.consent', 'recording.cancel', 'recording.mark', 'recording.stop',
  'recording.delete', 'recording.play', 'plan.startTrial', 'account.provider', 'account.cancel'
] as const
export type StudioReview = {
  operation: typeof REVIEWS[number]
  recording?: string
  enabled?: boolean
  provider?: 'github' | 'google'
}
export function studioReview(input: unknown): StudioReview | undefined {
  if (!input || typeof input !== 'object' || Array.isArray(input)) return
  const p = input as Partial<StudioReview>
  if (!p.operation || !REVIEWS.includes(p.operation)) return
  const operation = p.operation
  if (['recording.play', 'recording.delete', 'recording.consent', 'recording.cancel'].includes(operation)) {
    if (typeof p.recording !== 'string' || !/^[a-f0-9-]{36}$/.test(p.recording)) return
    return { operation, recording: p.recording }
  }
  if (operation === 'account.provider')
    return p.provider === 'google' || p.provider === 'github' ? { operation, provider: p.provider } : undefined
  if (operation === 'mic.meter') return typeof p.enabled === 'boolean' ? { operation, enabled: p.enabled } : undefined
  return { operation }
}

/** The only projections permitted across the Studio link, on both sides.
 * Recording IDs and durations are enough to select an entry. Keep audio,
 * titles, activity history, device identifiers and account details in Studio. */
export function studioProjection(kind: StudioRead, input: unknown): unknown {
  if (!input || typeof input !== 'object') return
  const data = input as Record<string, unknown>
  const count = (v: unknown) => typeof v === 'number' && Number.isSafeInteger(v) && v >= 0 ? v : undefined
  const id = (v: unknown) => typeof v === 'string' && /^[a-f0-9-]{36}$/.test(v) ? v : undefined
  const choice = (v: unknown, values: string[]) => typeof v === 'string' && values.includes(v) ? v : undefined
  switch (kind) {
    case 'mic.listening': return { apps: count(data.apps), callDetected: data.callDetected === true }
    case 'mic.access': return { access: choice(data.access, ['unknown', 'denied', 'restricted', 'granted', 'not-determined']) ?? 'unknown' }
    case 'recording.state': return { phase: choice(data.phase, ['off', 'tell', 'starting', 'recording', 'saving']),
      id: id(data.id), startedAt: count(data.startedAt), marks: count(data.marks) }
    case 'recording.list': return Array.isArray(input) ? input.slice(0, 25).flatMap(row => {
      if (!row || typeof row !== 'object' || !id(row.id)) return []
      return [{ id: id(row.id), startedAt: count(row.startedAt), durationMs: count(row.durationMs), marks: count(row.marks) }]
    }) : undefined
    case 'plan.status': return { plan: choice(data.plan, ['pro', 'beta', 'trial', 'free']), trialAvailable: data.trialAvailable === true,
      usedSeconds: count(data.usedSeconds), freeSeconds: count(data.freeSeconds), passThrough: data.passThrough === true }
    case 'app.info': return { version: typeof data.version === 'string' && /^[\d\w.+-]{1,64}$/.test(data.version) ? data.version : undefined,
      platform: choice(data.platform, ['darwin', 'linux', 'win32']), arch: choice(data.arch, ['arm64', 'x64', 'ia32', 'arm']) }
  }
}

export type MicrophoneLinkMethod = 'hello' | 'state' | 'watch' | 'start' | 'stop' | 'show' | 'inspect'
export type MicrophoneLinkPage = 'settings' | 'calibrate' | StudioReview

export type MicrophoneLinkRequest =
  | { id: number; method: 'hello'; params: { token: string; client: string; version: string } }
  | { id: number; method: 'state' | 'watch' }
  | { id: number; method: 'inspect'; params: { operation: StudioRead } }
  | { id: number; method: 'start' | 'stop'; params?: { reason?: 'call' | 'user' } }
  | { id: number; method: 'show'; params?: { page?: MicrophoneLinkPage } }

export interface MicrophoneLinkHello { product: string; version: string; api: number }

export type MicrophoneLinkMessage =
  | { id: number; result: unknown }
  | { id: number; error: string }
  | { event: 'state'; data: MicrophoneLinkState }

export function encodeLinkMessage(message: MicrophoneLinkRequest | MicrophoneLinkMessage): string {
  return JSON.stringify(message) + '\n'
}

/** Splits a byte stream into JSON messages. Throws on a line that is too long or isn't a JSON object. */
export class LinkLineReader {
  private buffered = ''
  push(chunk: string): unknown[] {
    this.buffered += chunk
    const messages: unknown[] = []
    let newline: number
    while ((newline = this.buffered.indexOf('\n')) >= 0) {
      const line = this.buffered.slice(0, newline).trim()
      this.buffered = this.buffered.slice(newline + 1)
      if (!line) continue
      if (line.length > MICROPHONE_LINK_MAX_LINE) throw new Error('Link message too long')
      const value: unknown = JSON.parse(line)
      if (!value || typeof value !== 'object' || Array.isArray(value)) throw new Error('Link message is not an object')
      messages.push(value)
    }
    if (this.buffered.length > MICROPHONE_LINK_MAX_LINE) throw new Error('Link message too long')
    return messages
  }
}

const text = (value: unknown, max = 4096): value is string => typeof value === 'string' && value.length > 0 && value.length <= max

/** The link file's contents, or undefined when it's missing a field or comes from an API this app doesn't speak. */
export function readLinkFile(value: unknown): MicrophoneLinkFile | undefined {
  if (!value || typeof value !== 'object') return
  const file = value as Partial<MicrophoneLinkFile>
  if (file.api !== MICROPHONE_LINK_API || file.product !== MICROPHONE_PRODUCT || !text(file.version, 64)) return
  if (!Number.isSafeInteger(file.pid) || file.pid! <= 0 || !text(file.socket) || !/^[0-9a-f]{64}$/.test(file.token ?? '')) return
  if (!Number.isFinite(file.startedAt)) return
  const launch = file.launch && text(file.launch.command) && Array.isArray(file.launch.args) && file.launch.args.length <= 8 &&
    file.launch.args.every(arg => typeof arg === 'string' && arg.length <= 256) ? { command: file.launch.command, args: [...file.launch.args] } : undefined
  return { api: file.api, product: file.product, version: file.version!, pid: file.pid!, socket: file.socket!, token: file.token!, launch, startedAt: file.startedAt! }
}

const PHASES: readonly MicrophoneLinkPhase[] = ['off', 'starting', 'on', 'error']
const ENGINES = ['deepfilter', 'rnnoise', 'bypass'] as const
const SETUPS = ['ready', 'missing', 'restart'] as const
const ACCOUNTS = ['signed-in', 'signed-out'] as const

/** A state received over the link, with anything unexpected dropped. */
export function readLinkState(value: unknown): MicrophoneLinkState | undefined {
  if (!value || typeof value !== 'object') return
  const state = value as Partial<MicrophoneLinkState>
  if (!PHASES.includes(state.phase as MicrophoneLinkPhase) || !text(state.device, 256) || !text(state.version, 64)) return
  // Optional fields only when they're there, so a state compares and travels (IPC, JSON) the same way.
  return {
    phase: state.phase!,
    ...(text(state.error, 1000) ? { error: state.error } : {}),
    device: state.device!,
    ...(text(state.input, 256) ? { input: state.input } : {}),
    systemDefault: state.systemDefault === true,
    ...(ENGINES.includes(state.engine as typeof ENGINES[number]) ? { engine: state.engine } : {}),
    personalized: state.personalized === true,
    ...(typeof state.bufferMs === 'number' && Number.isFinite(state.bufferMs) && state.bufferMs >= 0 && state.bufferMs < 5000 ? { bufferMs: state.bufferMs } : {}),
    ...(SETUPS.includes(state.setup as typeof SETUPS[number]) ? { setup: state.setup } : {}),
    ...(ACCOUNTS.includes(state.account as typeof ACCOUNTS[number]) ? { account: state.account } : {}),
    version: state.version!
  }
}

/**
 * The websites: togle.app for Togle and studio.togle.app for Togle Studio. togle.app must be registered before a
 * release (it wasn't on 2026-11-09). Change them here, in both apps.
 */
export const TOGLE_SITE = 'https://togle.app'
export const STUDIO_SITE = 'https://studio.togle.app'

/** Togle Studio's site, tagged with where in the app the visit came from. */
export function microphonePage(from: 'after-call' | 'settings' | 'call-strip' | 'microphone-check'): string {
  const url = new URL('/', STUDIO_SITE)
  url.search = new URLSearchParams({ utm_source: 'togle', utm_medium: 'app', utm_campaign: 'studio', utm_content: from }).toString()
  return url.toString()
}
