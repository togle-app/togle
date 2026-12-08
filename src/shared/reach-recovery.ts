import { verifiesRelayText, type DeviceKeys } from './cloudflare-client'
import { isDeviceId, isKey } from './courier-protocol'

export const RECOVERY_ANCHOR = 'togle-reach-recovery-key-v1'
export const REPLACEMENT_INVITATION = 'Your managing computer was replaced. Use an invitation from the replacement computer.'

export interface RecoveryAnchor {
  owner: string
  account: string
  key: string
  signature: string
}

export interface GroupRecoveryProof {
  origin: string
  account: string
  owner: DeviceKeys
  recovery: string
  previousOwner: string
  at: number
  recoveryProof: string
}

export function groupRecoveryText({ origin, account, owner, recovery, previousOwner, at }: Omit<GroupRecoveryProof, 'recoveryProof'>): string {
  return 'togle-courier-group-recovery-v1\n' + JSON.stringify({
    origin, account, owner: { device: owner.device, sign: owner.sign, agree: owner.agree }, recovery, previousOwner, at
  })
}

type Verify = (key: string, purpose: string, value: unknown, signature: string) => boolean

export function recoveryAnchor(value: unknown, manager: DeviceKeys, verify: Verify): RecoveryAnchor | undefined {
  if (!value || typeof value !== 'object') return
  const { owner, account, key, signature } = value as Partial<RecoveryAnchor>
  if (owner !== manager.device || typeof account !== 'string' || !/^[A-Za-z0-9_-]{1,64}$/.test(account) || !isKey(key) ||
      typeof signature !== 'string' || !/^[A-Za-z0-9_-]{86}$/.test(signature)) return
  if (verify(manager.sign, RECOVERY_ANCHOR, { owner, account, key }, signature)) return { owner, account, key, signature }
}

export function verifiesGroupRecovery(proof: GroupRecoveryProof, previous: RecoveryAnchor, successor: RecoveryAnchor | undefined,
  manager: DeviceKeys, account: string, origin: string, now: number): boolean {
  return successor?.owner === manager.device && successor.account === account && successor.key === proof.recovery &&
    proof.owner?.device === manager.device && proof.owner.sign === manager.sign && proof.owner.agree === manager.agree &&
    verifiesRecoveryNotice(proof, previous, account, origin, now)
}

export function verifiesRecoveryNotice(value: unknown, previous: RecoveryAnchor, account: string, origin: string, now: number): boolean {
  if (!value || typeof value !== 'object') return false
  const proof = value as GroupRecoveryProof
  const replacement = proof.owner
  return previous.account === account && proof.account === account && proof.origin === origin && proof.previousOwner === previous.owner &&
    !!replacement && isDeviceId(replacement.device) && replacement.device !== previous.owner && isKey(replacement.sign) && isKey(replacement.agree) &&
    isKey(proof.recovery) && proof.recovery !== previous.key && Number.isSafeInteger(proof.at) && proof.at > 0 && proof.at <= now + 60_000 &&
    verifiesRelayText(previous.key, groupRecoveryText(proof), proof.recoveryProof)
}
