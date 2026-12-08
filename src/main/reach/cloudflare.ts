import { setTimeout as wait } from 'node:timers/promises'
import {
  CLOUDFLARE_RELAY, RelayResponseError, postToRelay, publicDeviceKeys, relayHttp,
  requestCloudflareAdmissionDetails as admit, signRelayText,
  type DeviceKeys, type RelayAdmission, type RelayAdmissionTiming, type RelayPass, type RelayPost
} from '@shared/cloudflare-client'
import { groupRecoveryText, type GroupRecoveryProof } from '@shared/reach-recovery'
import type { Identity } from './crypto'
import { recoveryPublicKey, signRecoveryText, type RecoveryKey } from './recovery'
import { nodeRelayPost } from './relay-http'

export { acceptRelayPass, issueRelayPass, type RelayPass } from '@shared/cloudflare-client'
const DENIED_RETRY_DELAY = 5 * 60_000
declare const __TOGLE_USE_HOSTED_CLOUDFLARE_RELAY__: boolean

export function cloudflareRelayUrl(value?: string): string | undefined {
  const hosted = typeof __TOGLE_USE_HOSTED_CLOUDFLARE_RELAY__ !== 'undefined' && __TOGLE_USE_HOSTED_CLOUDFLARE_RELAY__
  const endpoint = value ?? (hosted ? CLOUDFLARE_RELAY : '')
  try {
    const url = new URL(endpoint)
    const togleHost = url.hostname === 'togle-courier.togle.workers.dev' || url.hostname.endsWith('.togle.app')
    if (url.protocol === 'wss:' && togleHost &&
        url.pathname === '/v1' && !url.username && !url.password && !url.search && !url.hash && !url.port) return url.href
  } catch { /* No development endpoint configured. */ }
}

/** Released clients have one relay. Development builds can specify a separate endpoint. */
export const hostedCloudflareRelay = CLOUDFLARE_RELAY

export async function requestCloudflareAdmission(...args: Parameters<typeof requestCloudflareAdmissionDetails>): Promise<string> {
  return (await requestCloudflareAdmissionDetails(...args)).token
}

export async function requestCloudflareAdmissionDetails(
  relay: string, owner: DeviceKeys, credential: RelayPass, access: string | Identity, signal: AbortSignal,
  timing?: (value: RelayAdmissionTiming) => void, post: RelayPost = nodeRelayPost
): Promise<RelayAdmission> {
  try {
    return await admit(relay, owner, credential, access, signal, timing, post)
  } catch (error) {
    // Back off outside the account rollout while allowing the app to cancel on sign-out or exit.
    if (error instanceof RelayResponseError && error.status === 403) await wait(DENIED_RETRY_DELAY, undefined, { signal, ref: false })
    throw error
  }
}

export async function requestCloudflareGroup(
  relay: string, identity: Identity, account: string, access: string, key: RecoveryKey, previous: RecoveryKey | undefined, signal: AbortSignal
): Promise<GroupRecoveryProof | undefined> {
  const origin = new URL(relayHttp(relay)).origin
  const owner = publicDeviceKeys(identity)
  const recovery = recoveryPublicKey(key)
  const at = Date.now()
  let result: Record<string, unknown>
  let proof: GroupRecoveryProof | undefined
  if (previous) {
    const fields = { account, owner, recovery, previousOwner: previous.owner, at }
    const message = groupRecoveryText({ origin, ...fields })
    const recoveryProof = signRecoveryText(previous, message)
    const reply = await postToRelay(relay, '/groups/recover', { ...fields, signature: signRelayText(identity, message),
      recoveryProof }, access, signal, 'Togle could not recover your devices.')
    result = reply.body
    proof = { origin, ...fields, recoveryProof }
  } else {
    const fields = { account, owner, recovery, at }
    const message = 'togle-courier-group-setup-v1\n' + JSON.stringify({ origin, ...fields })
    const reply = await postToRelay(relay, '/groups', { ...fields, signature: signRelayText(identity, message) }, access, signal,
      'Togle could not create the device group.')
    result = reply.body
  }
  if (result.owner !== identity.device || result.recoveryConfigured !== true) throw new Error('The relay did not confirm this device group.')
  return proof
}
