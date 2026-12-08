import { hkdfSync } from 'node:crypto'
import { acceptRelayPass, postToRelay, publicDeviceKeys, signRelayText, verifiesRelayText, type DeviceKeys, type RelayPass, type RelayPost } from './cloudflare-client'
import { isDeviceId, isKey, type Box } from './courier-protocol'
import type { GroupRecoveryProof } from './reach-recovery'

export const RECOVERY_WINDOW_MS = 7 * 86_400_000
export const RECOVERY_WAITING = 'Waiting for approval in Settings → Devices on the replacement computer.'

export class RecoveryWaiting extends Error {
  readonly retryAfter: number

  constructor(since: number) {
    super(RECOVERY_WAITING)
    this.retryAfter = Date.now() - since < 120_000 ? 10_000 : 60_000
  }
}

type Signer = DeviceKeys & { signKey: string }
export interface RecoveryScope { origin: string; account: string; previousOwner: string; replacement: string }
type RequestDetails = { action: 'request'; previous: DeviceKeys; pass: string; box: Box }
type ListDetails = { action: 'list'; after: string }
type ApprovalDetails = { action: 'approve'; device: string; box: Box }
type Details = RequestDetails | ListDetails | ApprovalDetails
type ReturnRequest = RequestDetails & { actor: DeviceKeys; at: number; signature: string }

export const recoveryScope = (proof: GroupRecoveryProof): RecoveryScope => ({
  origin: proof.origin, account: proof.account, previousOwner: proof.previousOwner, replacement: proof.owner.device
})

export function handoffKey(pair: Uint8Array, { origin, account, previousOwner, replacement }: RecoveryScope): Uint8Array {
  return Buffer.from(hkdfSync('sha256', pair, Buffer.from(JSON.stringify([origin, account, previousOwner, replacement])),
    Buffer.from('togle-reach-recovery-handoff-v1'), 32))
}

function reconnectText({ origin, account, previousOwner, replacement }: RecoveryScope, actor: DeviceKeys, at: number, command: Details): string {
  const details = command.action === 'request' ? [command.previous, command.pass, command.box]
    : command.action === 'list' ? [command.after] : [command.device, command.box]
  return `togle-courier-reconnect-v1\n${JSON.stringify([origin, command.action, account, previousOwner, replacement, actor, at, ...details])}`
}

async function exchange(relay: string, scope: RecoveryScope, identity: Signer, command: Details,
  access: string, signal: AbortSignal, post?: RelayPost): Promise<Record<string, unknown>> {
  const actor = publicDeviceKeys(identity)
  const at = Date.now()
  const signature = signRelayText(identity, reconnectText(scope, actor, at, command))
  const { account, previousOwner, replacement } = scope
  return (await postToRelay(relay, '/groups/reconnect', { account, previousOwner, replacement, actor, at, signature, ...command },
    access, signal, 'Device recovery is temporarily unavailable.', post)).body
}

export function readHandoffBox(value: unknown, from: string, to: string): Box | undefined {
  if (!value || typeof value !== 'object') return
  const { from: sender, to: recipient, nonce, box } = value as Partial<Box>
  if (sender === from && recipient === to && typeof nonce === 'string' && /^[A-Za-z0-9_-]{16}$/.test(nonce) &&
      typeof box === 'string' && box.length >= 22 && box.length <= 12_000 && /^[A-Za-z0-9_-]+$/.test(box)) return { from, to, nonce, box }
}

function readKeys(value: unknown): DeviceKeys | undefined {
  if (!value || typeof value !== 'object') return
  const { device, sign, agree } = value as Partial<DeviceKeys>
  if (isDeviceId(device) && isKey(sign) && isKey(agree)) return { device, sign, agree }
}

export async function requestHandoff(relay: string, scope: RecoveryScope, identity: Signer, previous: DeviceKeys,
  credential: RelayPass, box: Box, grant: string, signal: AbortSignal, post?: RelayPost): Promise<Box | undefined> {
  const answer = await exchange(relay, scope, identity, { action: 'request', previous: publicDeviceKeys(previous), pass: credential.pass, box },
    grant, signal, post)
  if (answer?.box === null) return
  const offer = readHandoffBox(answer?.box, scope.replacement, identity.device)
  if (!offer) throw new Error('The relay returned an invalid recovery approval.')
  return offer
}

export async function listHandoffs(relay: string, scope: RecoveryScope, manager: Signer, access: string,
  signal: AbortSignal, post?: RelayPost): Promise<ReturnRequest[]> {
  const verified: ReturnRequest[] = []
  let after = ''
  for (;;) {
    const page = await exchange(relay, scope, manager, { action: 'list', after }, access, signal, post)
    if (!Array.isArray(page?.requests) || page.requests.length > 32) throw new Error('The relay returned an invalid recovery list.')
    for (const incoming of page.requests) {
      const previous = readKeys(incoming?.previous)
      const actor = readKeys(incoming?.actor)
      const box = actor && readHandoffBox(incoming.box, actor.device, manager.device)
      const { pass, at, signature } = incoming ?? {}
      if (previous?.device !== scope.previousOwner || !actor || actor.device === previous.device || actor.device === manager.device ||
          !box || typeof pass !== 'string' || pass.length > 2_048 || !Number.isSafeInteger(at) || typeof signature !== 'string') continue
      const request: ReturnRequest = { action: 'request', previous, actor, box, pass, at, signature }
      if (verifiesRelayText(actor.sign, reconnectText(scope, actor, at, request), signature)) verified.push(request)
    }
    if (page.next === undefined) return verified
    if (!isDeviceId(page.next) || page.next <= after || page.requests.length !== 32) throw new Error('The relay returned an invalid recovery list.')
    after = page.next
    signal.throwIfAborted()
  }
}

export function verifiesReturningPass(request: ReturnRequest, account: string,
  member: Parameters<typeof acceptRelayPass>[2], now: number): boolean {
  const { actor, previous } = request
  return actor.device === member.device && actor.sign === member.sign && actor.agree === member.agree &&
    !!acceptRelayPass({ account, pass: request.pass }, previous, member, now)
}

export async function approveHandoff(relay: string, scope: RecoveryScope, manager: Signer, device: string, box: Box,
  access: string, signal: AbortSignal, post?: RelayPost): Promise<void> {
  const result = await exchange(relay, scope, manager, { action: 'approve', device, box }, access, signal, post)
  if (result?.approved !== true) throw new Error('The relay did not confirm the device recovery.')
}
