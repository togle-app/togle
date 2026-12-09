import { createPrivateKey, createPublicKey, sign, verify } from 'node:crypto'
import { isDeviceId, isKey, type DeviceKind } from './courier-protocol'

export const CLOUDFLARE_RELAY = 'wss://togle-courier.togle.app/v1'
export interface DeviceKeys { device: string; sign: string; agree: string }
type SigningDevice = DeviceKeys & { signKey: string }
type AdmissionDevice = SigningDevice & { serverRegistration?: string | null }
type Member = DeviceKeys & { role: DeviceKind; issuedAt: number; expiresAt: number }
export interface RelayPass { account: string; pass: string }
export interface RelayAdmission { token: string; expiresAt: number; reconnectUntil?: number; serverRegistration?: string }

const ROSTER_PURPOSE = 'togle-courier-roster-pass-v1'
const DEVICE_PURPOSE = 'togle-courier-device-admission-v1'
const INVITE_PROOF = 'togle-courier-invitation-proof-v1'
const ED25519 = Buffer.from('302a300506032b6570032100', 'hex')
const ACCOUNT = /^[A-Za-z0-9_-]{1,64}$/
const INVITE = /^[A-Za-z0-9_-]{1,930}\.[A-Za-z0-9_-]{86}$/

export const isCloudflareInvite = (room: unknown): room is string => typeof room === 'string' && INVITE.test(room)

export const cloudflareInviteCode = (room: string, secret: string): string | undefined =>
  isCloudflareInvite(room) && /^[0-9A-F]{64}$/.test(secret) ? `togle-pair:v2:${room}:${secret}` : undefined

export function readCloudflareInvite(value: string): { room: string; secret: string } | undefined {
  const [scheme, version, room, secret, extra] = value.trim().split(':')
  if (extra === undefined && scheme === 'togle-pair' && version === 'v2' && cloudflareInviteCode(room ?? '', secret ?? '')) return { room, secret }
}

export const publicDeviceKeys = ({ device, sign, agree }: DeviceKeys): DeviceKeys => ({ device, sign, agree })

export function signRelayText(identity: SigningDevice, text: string): string {
  const key = createPrivateKey({ key: Buffer.from(identity.signKey, 'base64url'), type: 'pkcs8', format: 'der' })
  return Buffer.from(sign(null, Buffer.from(text), key)).toString('base64url')
}

export function verifiesRelayText(publicKey: string, text: string, signature: unknown): boolean {
  if (!isKey(publicKey) || typeof signature !== 'string' || !/^[A-Za-z0-9_-]{86}$/.test(signature)) return false
  try {
    const key = createPublicKey({ key: Buffer.concat([ED25519, Buffer.from(publicKey, 'base64url')]), type: 'spki', format: 'der' })
    return verify(null, Buffer.from(text), key, Buffer.from(signature, 'base64url'))
  } catch { return false }
}

export function issueRelayPass(identity: SigningDevice, account: string, member: Member): RelayPass {
  const { device, sign, agree, role, issuedAt, expiresAt } = member
  const payload = Buffer.from(JSON.stringify({ device, sign, agree, kind: role, account, owner: identity.device, issuedAt, expiresAt })).toString('base64url')
  return { account, pass: payload + '.' + signRelayText(identity, ROSTER_PURPOSE + '\n' + payload) }
}

/** Checks the relay pass received inside the encrypted book against the pinned owner and local device. */
export function acceptRelayPass(value: unknown, owner: DeviceKeys, member: Member, now: number): RelayPass | undefined {
  if (!value || typeof value !== 'object') return
  const { account, pass } = value as Partial<RelayPass>
  if (typeof account !== 'string' || !ACCOUNT.test(account) || typeof pass !== 'string' || pass.length > 2048) return
  const split = /^([A-Za-z0-9_-]+)\.([A-Za-z0-9_-]{86})$/.exec(pass)
  if (!split || !isDeviceId(owner.device)) return
  const [, payload, signature] = split
  try {
    if (!verifiesRelayText(owner.sign, ROSTER_PURPOSE + '\n' + payload, signature)) return
    const claim = JSON.parse(Buffer.from(payload, 'base64url').toString('utf8'))
    if (claim.account === account && claim.owner === owner.device && claim.device === member.device &&
        claim.sign === member.sign && claim.agree === member.agree && claim.kind === member.role &&
        Number.isSafeInteger(claim.issuedAt) && claim.issuedAt <= now &&
        Number.isSafeInteger(claim.expiresAt) && claim.expiresAt > now &&
        claim.issuedAt === member.issuedAt && claim.expiresAt === member.expiresAt &&
        claim.expiresAt - claim.issuedAt <= 7 * 86_400_000) return { account, pass }
  } catch { /* Malformed or invalid pass. */ }
}

export class RelayResponseError extends Error {
  constructor(readonly status: number, message: string, readonly recoveredFrom?: unknown, readonly recoveryGrant?: string) { super(message) }
}

export const relayHttp = (relay: string): string => relay.replace(/^ws(s?):/, 'http$1:')

export type RelayPost = (url: string, options: {
  method: 'POST'
  headers: Record<string, string>
  body: string
  redirect: 'error'
  signal: AbortSignal
}) => Promise<Response>

export async function postToRelay(
  relay: string, endpoint: string, body: object, access: string | undefined, signal: AbortSignal, failure: string,
  post: RelayPost = fetch
): Promise<{ body: Record<string, unknown>; headers: Headers }> {
  const request = new AbortController()
  const abort = () => request.abort()
  if (signal.aborted) abort()
  signal.addEventListener('abort', abort, { once: true })
  const timeout = setTimeout(abort, 10_000)
  try {
    const headers: Record<string, string> = { 'Content-Type': 'application/json' }
    if (access) headers.Authorization = 'Bearer ' + access
    const response = await post(relayHttp(relay) + endpoint, {
      method: 'POST', headers, body: JSON.stringify(body), redirect: 'error', signal: request.signal
    })
    if (!response.ok) {
      const failureBody = await response.json().catch(() => null)
      const error = failureBody?.error
      throw new RelayResponseError(response.status, typeof error === 'string' && error.length <= 240 ? error : failure,
        failureBody?.recoveredFrom, readShortCredential(failureBody?.recoveryGrant))
    }
    return { body: await response.json(), headers: response.headers }
  } finally {
    clearTimeout(timeout)
    signal.removeEventListener('abort', abort)
  }
}

const ADMISSION_STAGES = ['auth', 'owner', 'member', 'policy', 'lookup', 'worker'] as const
type RelayAdmissionStages = Partial<Record<`${typeof ADMISSION_STAGES[number]}Ms`, number>>
export type RelayAdmissionTiming = RelayAdmissionStages & { requestMs: number }

function readAdmissionTiming(header: string | null): RelayAdmissionStages | undefined {
  if (!header || header.length > 512) return
  const metrics = header.split(',').map(metric => metric.trim())
  const stages: RelayAdmissionStages = {}
  for (const stage of ADMISSION_STAGES) {
    const prefix = `togle-${stage};dur=`
    const value = metrics.find(metric => metric.startsWith(prefix))?.slice(prefix.length)
    if (value && /^\d{1,5}$/.test(value) && Number(value) <= 10_000) stages[`${stage}Ms`] = Number(value)
  }
  if (Object.keys(stages).length) return stages
}

function readShortCredential(value: unknown): string | undefined {
  if (typeof value === 'string' && value.length <= 512 && /^[A-Za-z0-9_-]+\.[A-Za-z0-9_-]{86}$/.test(value)) return value
}

export const readServerRegistration = readShortCredential

function readAdmission({ token, expiresAt, reconnectUntil, serverRegistration }: Record<string, unknown>): RelayAdmission {
  const now = Date.now()
  if (typeof token !== 'string' || token.length > 4089 || !/^[A-Za-z0-9_-]+\.[A-Za-z0-9_-]{86}$/.test(token) ||
      typeof expiresAt !== 'number' || !Number.isSafeInteger(expiresAt) || expiresAt <= now) {
    throw new Error('The Cloudflare relay returned an invalid admission.')
  }
  const canReconnect = typeof reconnectUntil === 'number' && Number.isSafeInteger(reconnectUntil) &&
    reconnectUntil > now && reconnectUntil < expiresAt
  const registered = readServerRegistration(serverRegistration)
  return { token, expiresAt, ...(canReconnect ? { reconnectUntil } : {}), ...(registered ? { serverRegistration: registered } : {}) }
}

export async function requestCloudflareAdmission(...args: Parameters<typeof requestCloudflareAdmissionDetails>): Promise<string> {
  return (await requestCloudflareAdmissionDetails(...args)).token
}

export async function requestCloudflareAdmissionDetails(
  relay: string, owner: DeviceKeys, credential: RelayPass, access: string | AdmissionDevice, signal: AbortSignal,
  timing?: (value: RelayAdmissionTiming) => void, post?: RelayPost
): Promise<RelayAdmission> {
  const { account, pass } = credential
  const claim = { owner: publicDeviceKeys(owner), pass }
  const at = Date.now()
  const origin = new URL(relayHttp(relay)).origin
  const body = typeof access === 'string' ? claim : { ...claim, serverRegistration: access.serverRegistration, deviceProof: { account, at,
    signature: signRelayText(access, DEVICE_PURPOSE + '\n' + JSON.stringify({ origin, pass, at })) } }
  const started = timing ? performance.now() : 0
  const reply = await postToRelay(relay, '/admission', body, typeof access === 'string' ? access : undefined, signal,
    'The Cloudflare relay could not admit this device.', post)
  const admission = readAdmission(reply.body)
  if (timing) {
    const requestMs = Math.round(performance.now() - started)
    timing({ requestMs, ...readAdmissionTiming(reply.headers.get('Server-Timing')) })
  }
  return admission
}

export async function requestCloudflarePair(
  relay: string, invitation: string, identity: SigningDevice, kind: DeviceKind, access: string | undefined, signal: AbortSignal
): Promise<string> {
  const guest = { ...publicDeviceKeys(identity), kind }
  const at = Date.now()
  const origin = new URL(relayHttp(relay)).origin
  const signature = signRelayText(identity, INVITE_PROOF + '\n' + JSON.stringify({ origin, invitation, guest, at }))
  const reply = await postToRelay(relay, '/invitations/admission', { invitation, guest, at, signature }, access, signal,
    'Togle could not open this invitation.')
  return readAdmission(reply.body).token
}
