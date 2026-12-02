import { createPrivateKey, createPublicKey, sign, verify } from 'node:crypto'
import { setTimeout as wait } from 'node:timers/promises'
import { isDeviceId, isKey } from '@shared/courier-protocol'
import { type DeviceKeys, type Identity, type Pass } from './crypto'

export interface RelayPass {
  account: string
  pass: string
}

const ROSTER_PURPOSE = 'togle-courier-roster-pass-v1'
const DEVICE_PURPOSE = 'togle-courier-device-admission-v1'
const ED25519 = Buffer.from('302a300506032b6570032100', 'hex')
const ACCOUNT = /^[A-Za-z0-9_-]{1,64}$/
const HOSTED_RELAY = 'wss://togle-courier.togle.app/v1'
const DENIED_RETRY_DELAY = 5 * 60_000
declare const __TOGLE_USE_HOSTED_CLOUDFLARE_RELAY__: boolean

export function cloudflareRelayUrl(value?: string): string | undefined {
  const hosted = typeof __TOGLE_USE_HOSTED_CLOUDFLARE_RELAY__ !== 'undefined' && __TOGLE_USE_HOSTED_CLOUDFLARE_RELAY__
  const endpoint = value ?? (hosted ? HOSTED_RELAY : '')
  try {
    const url = new URL(endpoint)
    const togleHost = url.hostname === 'togle-courier.togle.workers.dev' || url.hostname.endsWith('.togle.app')
    if (url.protocol === 'wss:' && togleHost &&
        url.pathname === '/v1' && !url.username && !url.password && !url.search && !url.hash && !url.port) return url.href
  } catch { /* No Cloudflare relay configured. */ }
}

function signText(identity: Identity, text: string): string {
  const key = createPrivateKey({ key: Buffer.from(identity.signKey, 'base64url'), type: 'pkcs8', format: 'der' })
  return sign(null, Buffer.from(text), key).toString('base64url')
}

export function issueRelayPass(identity: Identity, account: string, member: Pass): RelayPass {
  const { device, sign, agree, role, issuedAt, expiresAt } = member
  const payload = Buffer.from(JSON.stringify({
    device, sign, agree, kind: role, account, owner: identity.device, issuedAt, expiresAt
  })).toString('base64url')
  return { account, pass: payload + '.' + signText(identity, ROSTER_PURPOSE + '\n' + payload) }
}

/** Checks the relay pass received inside the encrypted book against the pinned owner and local device. */
export function acceptRelayPass(value: unknown, owner: DeviceKeys, member: Pass, now: number): RelayPass | undefined {
  if (!value || typeof value !== 'object') return
  const { account, pass } = value as Partial<RelayPass>
  if (typeof account !== 'string' || !ACCOUNT.test(account) || typeof pass !== 'string' || pass.length > 2048) return
  const split = /^([A-Za-z0-9_-]+)\.([A-Za-z0-9_-]{86})$/.exec(pass)
  if (!split || !isDeviceId(owner.device) || !isKey(owner.sign)) return
  const [, payload, signature] = split
  try {
    const key = createPublicKey({ key: Buffer.concat([ED25519, Buffer.from(owner.sign, 'base64url')]), type: 'spki', format: 'der' })
    if (!verify(null, Buffer.from(ROSTER_PURPOSE + '\n' + payload), key, Buffer.from(signature, 'base64url'))) return
    const claim = JSON.parse(Buffer.from(payload, 'base64url').toString('utf8'))
    if (claim.account === account && claim.owner === owner.device && claim.device === member.device &&
        claim.sign === member.sign && claim.agree === member.agree && claim.kind === member.role &&
        Number.isSafeInteger(claim.issuedAt) && claim.issuedAt <= now &&
        Number.isSafeInteger(claim.expiresAt) && claim.expiresAt > now &&
        claim.issuedAt === member.issuedAt && claim.expiresAt === member.expiresAt &&
        claim.expiresAt - claim.issuedAt <= 7 * 86_400_000) return { account, pass }
  } catch { /* Malformed or invalid pass. */ }
}

export async function requestCloudflareAdmission(
  relay: string, owner: DeviceKeys, credential: RelayPass, access: string | Identity, signal: AbortSignal
): Promise<string> {
  const url = new URL(relay)
  url.protocol = url.protocol === 'wss:' ? 'https:' : 'http:'
  url.pathname += '/admission'
  const at = Date.now()
  const { account, pass } = credential
  const body = { owner: { device: owner.device, sign: owner.sign, agree: owner.agree }, pass }
  const headers: Record<string, string> = { 'Content-Type': 'application/json' }

  const payload = typeof access === 'string'
    ? body
    : { ...body, deviceProof: { account, at, signature: signText(access, DEVICE_PURPOSE + '\n' + JSON.stringify({ origin: url.origin, pass, at })) } }
  if (typeof access === 'string') headers.Authorization = 'Bearer ' + access
  const response = await fetch(url, {
    method: 'POST', headers, body: JSON.stringify(payload), redirect: 'error',
    signal: AbortSignal.any([signal, AbortSignal.timeout(10_000)])
  })
  if (!response.ok) {
    // Many beta accounts are outside the rollout. Keep serving them through the existing relay.
    if (response.status === 403) {
      await response.body?.cancel()
      await wait(DENIED_RETRY_DELAY, undefined, { signal, ref: false })
    }
    throw new Error('The Cloudflare relay could not admit this device.')
  }
  const { token, expiresAt } = await response.json() as { token?: unknown; expiresAt?: unknown }
  if (typeof token !== 'string' || token.length > 4089 || !/^[A-Za-z0-9_-]+\.[A-Za-z0-9_-]{86}$/.test(token) ||
      typeof expiresAt !== 'number' || !Number.isSafeInteger(expiresAt) || expiresAt <= Date.now()) {
    throw new Error('The Cloudflare relay returned an invalid admission.')
  }
  return token
}
