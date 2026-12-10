// Who may do what on this host: what another device of the group may see here and do here. Reach asks these rules
// before it shares a task or acts on one. The rules keep nothing themselves: they read the host's facts each time.
import path from 'node:path'
import type { DeviceKind } from '@shared/courier-protocol'
import type { HostPhoneAccess, PhoneAccessLevel, ReachState, RemoteAct } from '@shared/reach'
import type { Book } from './book'
import type { Pass } from './crypto'

/** A saved list of the devices that hold one kind of access on this host, for one managing computer. */
export type DeviceAccess = { owner: string; devices: string[]; blocked?: string[]; scope?: string }
export const DEVICE_ACCESS_KINDS = ['chat', 'control', 'usage'] as const
export type DeviceAccessKind = typeof DEVICE_ACCESS_KINDS[number]

/** What this install is and which parts of device access its build has switched on. */
export interface AccessOptions {
  kind: DeviceKind
  hostedBeta?: boolean
  cloudflareOnly?: boolean
  phonePilot?: boolean
  phoneActivity?: boolean
  accountUsage?: boolean
  desktopActivity?: boolean
  phoneMessages?: boolean
  pilotFolder?: string
  tasks?: { phone?: unknown; phoneMessage?: unknown; status?: unknown; terminal?: unknown }
}

/** What the rules read of the host. Reach answers each from its state at that moment. */
export interface HostFacts {
  readonly me: string | undefined
  readonly book: Book | undefined
  readonly now: number
  readonly standing: ReachState['standing']
  readonly legacyBinding: boolean
  readonly accountPaused: boolean
  readonly connection: string | undefined
  readonly actOnThis: boolean
  readonly sharedFolder: string | undefined
  readonly shareTerminalSessions: boolean
  readonly terminalHistoryScope: string | null | undefined
  readonly deviceAccessScope: string | null
  readonly deviceAccess: Partial<Record<DeviceAccessKind, DeviceAccess>>
  readonly terminalPeers: ReadonlySet<string>
  readonly terminalOwner: string | undefined
  readonly managingDesktop: string | undefined
  connectedDevice(device: string, role: DeviceKind): boolean
}

export class HostAccess {
  constructor(private readonly options: AccessOptions, private readonly host: HostFacts) {}

  mayManageHost(controller: string): boolean {
    return this.options.kind !== 'phone' && this.host.standing === 'member' && this.host.connection === 'on' &&
      !this.host.accountPaused && !this.host.legacyBinding && this.host.book?.trusted(controller, this.host.now)?.role === 'computer' &&
      this.host.book.manages(controller) && this.canActFrom(controller)
  }

  mayManagePhoneAccess(controller: string): boolean {
    return this.options.hostedBeta === true && this.mayManageHost(controller) && this.phoneChatOn() &&
      this.acceptsChat('computer', 'send-message') && this.deviceAllowed('chat', controller)
  }

  canManageLocalPhoneAccess(): boolean {
    return this.options.kind === 'computer' && this.options.hostedBeta === true && this.canConfigureDeviceAccess('chat', 'phone')
  }

  phoneAccessLevel(device: string): PhoneAccessLevel {
    if (!this.deviceAllowed('control', device)) return 'view'
    return this.deviceAllowed('chat', device) ? 'chat' : 'control'
  }

  phoneAccessRoster(): HostPhoneAccess[] {
    const book = this.host.book
    return (book?.list() ?? []).filter(peer => peer.role === 'phone' && book?.trusted(peer.device, this.host.now))
      .slice(0, 60).map(peer => ({ device: peer.device, access: this.phoneAccessLevel(peer.device) }))
  }

  currentDeviceAccess(kind: DeviceAccessKind): DeviceAccess | undefined {
    const access = this.host.deviceAccess[kind]
    if (access && this.host.book?.manages(access.owner) && (access.scope ?? null) === this.host.deviceAccessScope) return access
  }

  hasTerminalGrant(device: string): boolean {
    return this.host.standing === 'member' && !this.host.legacyBinding && !this.host.accountPaused && this.canActFrom(device) && !!this.options.tasks?.terminal &&
      this.host.connection === 'on' &&
      this.host.terminalPeers.has(device) && this.host.terminalOwner === this.host.managingDesktop &&
      this.host.book?.trusted(device, this.host.now)?.role === 'computer' && !!this.sharingFolder()
  }

  canHostTerminal(device: string): boolean {
    return this.hasTerminalGrant(device) && this.host.connectedDevice(device, 'computer')
  }

  pilotChoicesOn(): boolean {
    return this.options.kind !== 'phone' && this.options.phonePilot === true && this.host.actOnThis
      && path.isAbsolute(this.sharingFolder() ?? '')
  }

  canShareReports(role: DeviceKind): boolean {
    return this.reportsEnabled(role) && path.isAbsolute(this.sharingFolder() ?? '')
  }

  reportsEnabled(role: DeviceKind): boolean {
    const enabled = role === 'computer' ? this.options.desktopActivity === true
      : role === 'phone' && this.options.phonePilot === true && this.options.phoneActivity === true
    return enabled && this.options.kind !== 'phone' && !!this.options.tasks?.phone
  }

  canConfigureDeviceAccess(kind: DeviceAccessKind, role: DeviceKind): boolean {
    if (kind === 'usage') return role === 'phone' && this.options.hostedBeta === true && this.reportsEnabled('phone')
    if (kind === 'control') return !!this.options.tasks && this.options.kind !== 'phone' &&
      (role === 'computer' || (role === 'phone' && this.options.phonePilot === true))
    return this.options.phoneMessages === true && this.reportsEnabled('phone') && !!this.options.tasks?.phoneMessage &&
      (role === 'phone' || (role === 'computer' && (this.options.kind === 'server' || this.options.hostedBeta === true) && this.reportsEnabled('computer')))
  }

  canViewSessionsFrom(pass: Pass): boolean {
    if (pass.role === 'server') return false
    if (!this.options.cloudflareOnly || !pass.pairedBy) return true
    const book = this.host.book
    if (!book?.trusted(pass.device, this.host.now)) return false
    const control = this.currentDeviceAccess('control')
    const chat = this.currentDeviceAccess('chat')
    for (let peer = book.get(pass.device); peer; peer = peer.pairedBy ? book.get(peer.pairedBy) : undefined) {
      if (peer.device === this.host.me ||
          control?.devices.includes(peer.device) || chat?.devices.includes(peer.device)) return true
      if (peer.role === 'server' || (peer.device !== pass.device && peer.role === 'phone' && !this.canShareReports('phone'))) return false
    }
    return true
  }

  deviceAllowed(kind: DeviceAccessKind, device: string): boolean {
    return this.deviceAccessRole(kind, device) !== undefined
  }

  deviceAccessRole(kind: DeviceAccessKind, device: string): DeviceKind | undefined {
    const access = this.currentDeviceAccess(kind)
    const book = this.host.book
    const member = book?.get(device)
    if (access?.devices.includes(device)) return member?.role
    if (kind === 'usage' || !this.options.cloudflareOnly || !member?.pairedBy || !book?.trusted(device, this.host.now)) return
    let role = member.role
    for (let peer: Pass | undefined = member; peer; peer = peer.pairedBy ? book.get(peer.pairedBy) : undefined) {
      if (peer.device === this.host.me) return role
      if (!this.canConfigureDeviceAccess(kind, peer.role) || access?.blocked?.includes(peer.device)) return
      if (peer.role === 'phone') role = 'phone'
      if (access?.devices.includes(peer.device)) return role
    }
  }

  phoneTaskControls(pass: Pass): boolean {
    return pass.role === 'phone' || (this.deviceAccessRole('control', pass.device) === 'phone' && !this.hasTerminalGrant(pass.device))
  }

  canActFrom(device: string): boolean {
    return this.host.actOnThis && this.deviceAllowed('control', device)
  }

  phoneChatOn(): boolean {
    return this.options.phoneMessages === true && this.canShareReports('phone') && this.pilotChoicesOn() && !!this.options.tasks?.phoneMessage
  }

  canContinueFromPhone(pass: Pass): boolean {
    return pass.role === 'phone' && this.options.kind === 'server' && this.host.shareTerminalSessions && this.shareTerminalHistory &&
      this.phoneChatOn() && this.canViewSessionsFrom(pass) && this.canActFrom(pass.device) &&
      this.deviceAllowed('chat', pass.device) && this.host.connectedDevice(pass.device, 'phone')
  }

  acceptsChat(role: DeviceKind, what: RemoteAct['what']): boolean {
    return role === 'phone' || (role === 'computer' && what === 'send-message' &&
      (this.options.kind === 'server' || this.options.hostedBeta === true) && this.canShareReports('computer'))
  }

  desktopUsageFor(pass: Pass): boolean {
    return pass.role === 'computer' && this.options.hostedBeta === true && this.host.book?.manages(pass.device) === true &&
      !!this.options.tasks?.status
  }

  phoneUsageFor(pass: Pass): boolean {
    return pass.role === 'phone' && ((!pass.pairedBy && this.options.accountUsage === true) || this.deviceAllowed('usage', pass.device))
  }

  sharingFolder(): string | undefined {
    return this.options.hostedBeta ? this.host.sharedFolder : this.options.pilotFolder
  }

  get shareTerminalHistory(): boolean {
    return this.host.terminalHistoryScope !== undefined &&
      (this.options.kind === 'server' || this.host.terminalHistoryScope === this.host.deviceAccessScope)
  }
}
