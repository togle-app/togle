// The group: which devices are this person's, what each may do, and which were removed. Every device keeps its own copy
// and verifies passes and removals against the original managing computer’s pinned key.
import { isDeviceId } from '@shared/courier-protocol'
import { CLOCK_AHEAD_MS, RENEW_WITHIN_MS } from '@shared/reach-time'
import { recoveryAnchor, verifiesGroupRecovery, verifiesRecoveryNotice, type GroupRecoveryProof, type RecoveryAnchor } from '@shared/reach-recovery'
import { deviceId, issuePass, passHolds, signWith, signedBy, type DeviceKeys, type Identity, type Pass, type PresenceKey, type Role } from './crypto'

export interface Removal { device: string; by: string; at: number; signature: string }
export interface BookData {
  v: 1; owner?: string; members: Pass[]; removed: Removal[]
  recovery?: RecoveryAnchor
  recoveredFrom?: GroupRecoveryProof
}

export { RENEW_WITHIN_MS }
/** A removal is kept this long: longer than a pass lasts, so a removed device's last pass runs out first. */
export const REMOVAL_KEEP_MS = 30 * 86_400_000

const REMOVAL = 'togle-reach-removal'
const ROLES: Role[] = ['computer', 'server', 'phone']
const text = (value: unknown, max: number): boolean => typeof value === 'string' && value.length > 0 && value.length <= max

/** Whether something sent as a pass has a pass's shape (its signature is checked separately). */
export function isPass(value: unknown): value is Pass {
  if (!value || typeof value !== 'object') return false
  const pass = value as Record<string, unknown>
  const presence = pass.presence as Record<string, unknown> | undefined
  return pass.v === 1 && text(pass.device, 22) && text(pass.sign, 43) && text(pass.agree, 43) && text(pass.name, 80)
    && ROLES.includes(pass.role as Role) && typeof pass.issuedAt === 'number' && typeof pass.expiresAt === 'number'
    && text(pass.issuer, 22) && text(pass.signature, 200) && (pass.starts === undefined || typeof pass.starts === 'boolean')
    && (pass.pairedBy === undefined || (isDeviceId(pass.pairedBy) && pass.pairedBy !== pass.device))
    && (pass.joinedAt === undefined || typeof pass.joinedAt === 'number')
    && (presence === undefined || (!!presence && (presence.kind === 'ed25519' || presence.kind === 'rsa-pkcs1-sha256') && text(presence.key, 2048)))
}

function isRemoval(value: unknown): value is Removal {
  if (!value || typeof value !== 'object') return false
  const removal = value as Record<string, unknown>
  return text(removal.device, 22) && text(removal.by, 22) && typeof removal.at === 'number' && text(removal.signature, 200)
}

export class Book {
  readonly me: string
  private owner?: string
  private recovery?: RecoveryAnchor
  private recoveredFrom?: GroupRecoveryProof
  private readonly members = new Map<string, Pass>()
  private readonly removed = new Map<string, Removal>()

  constructor(me: string, data?: BookData) {
    this.me = me
    for (const pass of data?.members ?? []) if (isPass(pass)) this.members.set(pass.device, pass)
    for (const removal of data?.removed ?? []) if (isRemoval(removal)) this.removed.set(removal.device, removal)
    if (data?.owner) this.bindOwner(data.owner)
    this.pinRecovery(data?.recovery)
    if (this.manages(me)) this.recoveredFrom = data?.recoveredFrom
  }

  /** Pin the original computer once, using keys already held in the encrypted local book. */
  bindOwner(device: string): boolean {
    const member = this.members.get(device)
    if ((this.owner && this.owner !== device) || member?.role !== 'computer' || this.removed.has(device)
      || member.issuer !== device || deviceId(member.sign, member.agree) !== device || !passHolds(member, [member], member.issuedAt)) return false
    this.owner = device
    return true
  }

  manages(device: string): boolean { return this.owner === device }
  ownerPass(device: string): Pass | undefined { return this.manages(device) ? this.members.get(device) : undefined }

  /** A group of one: this computer, its pass signed by itself. */
  static start(identity: Identity, name: string, presence?: PresenceKey, now = Date.now()): Book {
    const book = new Book(identity.device)
    const { device, sign, agree } = identity
    book.members.set(device, issuePass(identity, { device, sign, agree, name, role: 'computer', ...(presence ? { presence } : {}) }, now))
    book.owner = device
    return book
  }

  /**
   * The book a new device starts from: the computer that added it (known from the exchange its invitation protected), then what
   * that computer sent, each pass checked as usual. Undefined when the new device's own pass doesn't hold.
   */
  static joined(me: string, adder: Pass, sent: BookData, now = Date.now()): Book | undefined {
    if (!isPass(adder) || adder.role !== 'computer' || (sent.owner && sent.owner !== adder.device)
      || !passHolds(adder, [adder], now)) return undefined
    const book = new Book(me)
    book.members.set(adder.device, adder)
    book.owner = adder.device
    book.merge(sent, now)
    return book.trusted(me, now) ? book : undefined
  }

  data(members = this.list()): BookData {
    return { v: 1, owner: this.owner, members, removed: [...this.removed.values()],
      ...(this.recovery ? { recovery: this.recovery } : {}), ...(this.recoveredFrom ? { recoveredFrom: this.recoveredFrom } : {}) }
  }

  /** Servers also need the signed ancestors of the peers allowed to connect to them. */
  for(recipient: Pass): BookData {
    if (recipient.role !== 'server') return this.data()
    const visible = new Map(this.list().filter(pass => pass.role !== 'server' || pass.device === recipient.device)
      .map(pass => [pass.device, pass]))
    for (const pass of visible.values()) {
      if (!pass.pairedBy || visible.has(pass.pairedBy)) continue
      const parent = this.get(pass.pairedBy)
      if (parent) visible.set(parent.device, parent)
    }
    return this.data([...visible.values()])
  }

  pinRecovery(value: unknown): boolean {
    const owner = this.issuers()[0]
    if (!owner || this.recovery) return false
    this.recovery = recoveryAnchor(value, owner, signedBy)
    return !!this.recovery
  }

  recordRecovery(proof: GroupRecoveryProof): void {
    if (this.manages(this.me)) this.recoveredFrom = proof
  }

  recoveryTransition(): GroupRecoveryProof | undefined { return this.recoveredFrom }

  allowsRecovery(data: BookData, manager: DeviceKeys, account: string, origin: string, now: number): boolean {
    const proof = data.recoveredFrom
    return !this.recovery || !proof || proof.previousOwner !== this.owner ||
      verifiesGroupRecovery(proof, this.recovery, recoveryAnchor(data.recovery, manager, signedBy), manager, account, origin, now)
  }

  recognizesReplacement(proof: unknown, account: string, origin: string, now: number): proof is GroupRecoveryProof {
    return !!this.recovery && verifiesRecoveryNotice(proof, this.recovery, account, origin, now)
  }

  /** Every device of the group, this one included. */
  list(): Pass[] { return [...this.members.values()] }
  get(device: string): Pass | undefined { return this.members.get(device) }
  wasRemoved(device: string): boolean { return this.removed.has(device) }

  issuers(): Pass[] {
    const owner = this.owner && this.members.get(this.owner)
    return owner ? [owner] : []
  }

  /** A device of the group whose pass holds now; undefined for any other. */
  trusted(device: string, now = Date.now()): Pass | undefined {
    const issuers = this.issuers()
    const member = this.get(device)
    if (!member || this.removed.has(device) || !passHolds(member, issuers, now)) return
    if (!member.pairedBy) return member
    const seen = new Set([device])
    for (let pass = this.get(member.pairedBy); pass; pass = pass.pairedBy ? this.get(pass.pairedBy) : undefined) {
      if (seen.has(pass.device) || this.removed.has(pass.device) || !passHolds(pass, issuers, now)) return
      if (!pass.pairedBy) return member
      seen.add(pass.device)
    }
  }

  /** A device this computer just added, with the pass it signed. A device removed before can be added again. */
  add(pass: Pass, now = Date.now()): boolean {
    if (!isPass(pass) || !passHolds(pass, this.issuers(), now)) return false
    const removal = this.removed.get(pass.device)
    if (removal && pass.issuedAt <= removal.at) return false
    this.removed.delete(pass.device)
    this.members.set(pass.device, pass)
    return true
  }

  /** Removes a device, signed by this computer. The removal travels with the book to every other device. */
  remove(identity: Identity, device: string, now = Date.now()): Removal {
    if (!this.manages(identity.device) || this.manages(device)) throw new Error('Remove a paired device on the computer that manages the group.')
    const body = { device, by: identity.device, at: now }
    const removal = { ...body, signature: signWith(identity, REMOVAL, body) }
    this.removed.set(device, removal)
    this.members.delete(device)
    return removal
  }

  /**
   * Renews the passes within the renewal window, signed by this computer, and returns them. A computer renews
   * its own too: a group of one has nobody else to.
   */
  renew(identity: Identity, now = Date.now()): Pass[] {
    if (!this.manages(identity.device)) return []
    const renewed: Pass[] = []
    for (const pass of this.members.values()) {
      if (this.removed.has(pass.device) || pass.issuer !== identity.device || pass.expiresAt - now > RENEW_WITHIN_MS) continue
      const { v: _v, issuedAt: _issued, expiresAt: _expires, issuer: _issuer, signature: _signature, ...device } = pass
      const fresh = issuePass(identity, device, now)
      this.members.set(pass.device, fresh)
      renewed.push(fresh)
    }
    for (const [device, removal] of this.removed) if (now - removal.at > REMOVAL_KEEP_MS) this.removed.delete(device)
    return renewed
  }

  /**
   * Takes in another device's book: removals signed by a computer of the group, then passes that hold and are newer than
   * what this book has. A device's keys never change, so a pass naming other keys for a known device is not taken.
   * Returns whether anything changed and optionally collects devices that gained valid passes.
   */
  merge(incoming: BookData, now = Date.now(), newlyTrusted?: string[]): boolean {
    if (!incoming || incoming.v !== 1 || (incoming.owner && incoming.owner !== this.owner)
      || !Array.isArray(incoming.members) || !Array.isArray(incoming.removed)) return false
    let changed = this.pinRecovery(incoming.recovery)
    for (const removal of incoming.removed) {
      if (!isRemoval(removal) || !Number.isFinite(removal.at) || removal.at > now + CLOCK_AHEAD_MS || now - removal.at > REMOVAL_KEEP_MS
        || !this.manages(removal.by) || this.manages(removal.device)) continue
      const known = this.removed.get(removal.device)
      if (known && known.at >= removal.at) continue
      const signer = this.members.get(removal.by)
      if (!signer || signer.role !== 'computer') continue
      if (!signedBy(signer.sign, REMOVAL, { device: removal.device, by: removal.by, at: removal.at }, removal.signature)) continue
      const current = this.members.get(removal.device)
      if (current && current.issuedAt > removal.at) continue
      this.removed.set(removal.device, { device: removal.device, by: removal.by, at: removal.at, signature: removal.signature })
      this.members.delete(removal.device)
      changed = true
    }
    const updated = new Set<string>()
    for (const pass of incoming.members) {
      if (!isPass(pass)) continue
      const removal = this.removed.get(pass.device)
      if (removal && pass.issuedAt <= removal.at) continue
      const current = this.members.get(pass.device)
      if (current && (current.issuedAt >= pass.issuedAt || current.sign !== pass.sign || current.agree !== pass.agree)) continue
      if (!passHolds(pass, this.issuers(), now)) continue
      if (newlyTrusted && !this.trusted(pass.device, now)) updated.add(pass.device)
      if (removal) this.removed.delete(pass.device)
      this.members.set(pass.device, pass)
      changed = true
    }
    if (newlyTrusted && updated.size) {
      const children = new Map<string, string[]>()
      for (const pass of this.members.values()) {
        if (!pass.pairedBy) continue
        const direct = children.get(pass.pairedBy) ?? []
        direct.push(pass.device)
        children.set(pass.pairedBy, direct)
      }
      for (const device of updated) {
        if (!this.trusted(device, now)) continue
        newlyTrusted.push(device)
        for (const child of children.get(device) ?? []) updated.add(child)
      }
    }
    return changed
  }
}
