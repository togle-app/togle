// Who may do what on this host: what each of the person's other devices may see here and do here.
//
// A host is a computer or a server that runs agents. It shares its sessions, and gives every other device
// as much as the person granted that device on this host:
//
//   view       the list of the shared sessions             every paired computer and phone
//   read       a session's conversation                    a device that views, while it is connected
//   control    refuse a request, stop a task, answer       "Other devices may act" is on here, and it holds Control
//   reply      messages and reviewable phone approvals    it may control, and holds Chat
//   terminal   the agent's own screen, Allow once, YOLO,   it may control, and holds Terminal. Computers only
//              new tasks, folders and groups
//   watch      the agent's own screen, without typing      a phone that may reply, while it is connected
//   usage      the agents' usage and limits                the managing computer, desktop viewers on phones,
//                                                          and phones with a Usage grant on servers
//
// A device that another device added with its own access (its pass says pairedBy) holds Control and Chat wherever the
// device that added it holds them, until this host turns them off for it. With a phone on the way it holds them as a
// phone. On the device that added it, it holds both from the start. Terminal and Usage are never passed on.
//
// A grant is given to one membership. A device's pass names the time the managing computer added it, and a grant counts
// while the pass still names the time it named when the grant was given. A device that was removed and added again
// therefore holds nothing it held before, whether or not this host was there to see the removal.
//
// The rules keep nothing. They read the host's facts each time, so a rule asked again after a wait answers for now.
// A grant by name is not checked against the pass here: Reach takes a note only from a device whose pass holds, and
// asks after that. test/reach-access.test.mjs has every rule as a table.
import path from 'node:path'
import type { DeviceKind } from '@shared/courier-protocol'
import type { HostPhoneAccess, PhoneAccessLevel, ReachState, RemoteAct } from '@shared/reach'
import type { Book } from './book'
import type { Pass } from './crypto'

/**
 * A saved list of the devices that hold one grant on this host, made under one managing computer, and of those it is turned
 * off for. `joined` keeps, for a device whose pass named one, the time of joining that was set under.
 */
export type DeviceAccess = { owner: string; devices: string[]; blocked?: string[]; scope?: string; joined?: Record<string, number> }
/** The grants a host keeps a list for. Terminal has its own list, with the sharing settings. */
export const DEVICE_ACCESS_KINDS = ['chat', 'control', 'usage'] as const
export type DeviceAccessKind = typeof DEVICE_ACCESS_KINDS[number]

/** What this install is: its kind, and which agents' side it has. */
export interface AccessOptions {
  kind: DeviceKind
  tasks?: { phone?: unknown; phoneMessage?: unknown; status?: unknown; terminal?: unknown; watchTerminal?: unknown }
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

  // ---- What this host shares at all -----------------------------------------------------------------------------------

  /** The work folder for Terminal and new tasks. It also scopes a server's session list. */
  sharingFolder(): string | undefined {
    return this.host.sharedFolder
  }

  private sharesFolder(): boolean {
    return path.isAbsolute(this.sharingFolder() ?? '')
  }

  /** Computers share terminal conversations with their Agents list. Servers choose whether to share them. */
  get shareTerminalHistory(): boolean {
    return this.options.kind === 'computer' || (this.options.kind === 'server' && this.host.terminalHistoryScope !== undefined)
  }

  /** This host shares conversations with a device of that kind, and its agents can report them. Never with a server. */
  private conversationsOn(role: DeviceKind): boolean {
    return (role === 'computer' || role === 'phone') && this.options.kind !== 'phone' && !!this.options.tasks?.phone
  }

  /** Computers share the Agents list. Servers share conversations from their selected folder. */
  sharesConversationsWith(role: DeviceKind): boolean {
    return this.conversationsOn(role) && (this.options.kind === 'computer' || this.sharesFolder())
  }

  /** This host takes an answer to an agent's question from another device. */
  takesAnswers(): boolean {
    return this.options.kind !== 'phone' && this.host.actOnThis && (this.options.kind === 'computer' || this.sharesFolder())
  }

  /** This host takes messages into its sessions from another device. */
  takesReplies(): boolean {
    return this.sharesConversationsWith('phone') && this.takesAnswers() && !!this.options.tasks?.phoneMessage
  }

  /** Which Chat action a device of that kind may send at all: a phone each of them, a computer a message. */
  takesChatFrom(role: DeviceKind, what: RemoteAct['what']): boolean {
    return role === 'phone' || (role === 'computer' && what === 'send-message' && this.sharesConversationsWith('computer'))
  }

  // ---- What a device holds here -----------------------------------------------------------------------------------------

  /** This host can give that grant to a device of that kind. */
  offers(kind: DeviceAccessKind, role: DeviceKind): boolean {
    if (kind === 'usage') return this.options.kind === 'server' && role === 'phone' && this.conversationsOn('phone')
    if (kind === 'control') return !!this.options.tasks && this.options.kind !== 'phone' && (role === 'computer' || role === 'phone')
    return this.conversationsOn('phone') && !!this.options.tasks?.phoneMessage &&
      (role === 'phone' || (role === 'computer' && this.conversationsOn('computer')))
  }

  /**
   * The saved list for a grant, as long as it was made under the present managing computer and pairing. A device is on it,
   * or turned off on it, while its pass names the time of joining that was set under.
   */
  grants(kind: DeviceAccessKind): DeviceAccess | undefined {
    const access = this.host.deviceAccess[kind]
    const book = this.host.book
    if (!access || !book?.manages(access.owner) || (access.scope ?? null) !== this.host.deviceAccessScope) return
    const current = (device: string): boolean => access.joined?.[device] === book.get(device)?.joinedAt
    if (access.devices.every(current) && (access.blocked ?? []).every(current)) return access
    return { ...access, devices: access.devices.filter(current), ...(access.blocked ? { blocked: access.blocked.filter(current) } : {}) }
  }

  holds(kind: DeviceAccessKind, device: string): boolean {
    return this.holdsAs(kind, device) !== undefined
  }

  /**
   * As what a device holds a grant: as the kind of device it is, or as a phone when a phone passed it on. Undefined when
   * it does not hold it. It holds it by name, or because the device that added it does (see the top of this file).
   */
  holdsAs(kind: DeviceAccessKind, device: string): DeviceKind | undefined {
    const access = this.grants(kind)
    const book = this.host.book
    const member = book?.get(device)
    if (access?.devices.includes(device)) return member?.role
    if (kind === 'usage' || !member?.pairedBy || !book?.trusted(device, this.host.now)) return
    let role = member.role
    for (const link of this.wayUp(member)) {
      if (link.device === this.host.me) return role
      if (!this.offers(kind, link.role) || access?.blocked?.includes(link.device)) return
      if (link.role === 'phone') role = 'phone'
      if (access?.devices.includes(link.device)) return role
    }
  }

  /** A device, then the device that added it with its own access, then the one that added that, as far as the book has them. */
  private *wayUp(from: Pass | undefined): Generator<Pass, void, undefined> {
    const book = this.host.book
    for (let link = from; link; link = link.pairedBy ? book?.get(link.pairedBy) : undefined) yield link
  }

  /** The Terminal grant: by name, from the present managing computer's time, on a host that controls and shares a folder. */
  holdsTerminal(device: string): boolean {
    return this.host.standing === 'member' && !this.host.legacyBinding && !this.host.accountPaused && this.mayControl(device) && !!this.options.tasks?.terminal &&
      this.host.connection === 'on' &&
      this.host.terminalPeers.has(device) && this.host.terminalOwner === this.host.managingDesktop &&
      this.host.book?.trusted(device, this.host.now)?.role === 'computer' && !!this.sharingFolder()
  }

  // ---- What a device may do here ------------------------------------------------------------------------------------------

  /**
   * The device is told this host's shared sessions. A device that another device added is told them unless a server
   * stands on the way to it, or a phone does on a host that shares no conversations with phones. A grant of Control or
   * Chat on the way settles it.
   */
  mayView(pass: Pass): boolean {
    if (pass.role === 'server') return false
    if (!pass.pairedBy) return true
    const book = this.host.book
    if (!book?.trusted(pass.device, this.host.now)) return false
    const control = this.grants('control')
    const chat = this.grants('chat')
    for (const link of this.wayUp(book.get(pass.device))) {
      if (link.device === this.host.me ||
          control?.devices.includes(link.device) || chat?.devices.includes(link.device)) return true
      if (link.role === 'server' || (link.device !== pass.device && link.role === 'phone' && !this.sharesConversationsWith('phone'))) return false
    }
    return true
  }

  /** The device may open a session's conversation now. */
  mayRead(pass: Pass): boolean {
    return this.mayView(pass) && this.sharesConversationsWith(pass.role) && this.host.connectedDevice(pass.device, pass.role)
  }

  mayControl(device: string): boolean {
    return this.host.actOnThis && this.holds('control', device)
  }

  /** The device may send a message into a session. */
  mayReply(pass: Pass): boolean {
    return this.mayControl(pass.device) && this.holds('chat', pass.device) && this.takesReplies() && this.takesChatFrom(pass.role, 'send-message')
  }

  /** A phone with Chat access can decide a request the host can safely show in full. */
  mayApproveFromPhone(pass: Pass): boolean {
    return pass.role === 'phone' && this.host.standing === 'member' && this.host.connection === 'on' &&
      !this.host.legacyBinding && !this.host.accountPaused && this.mayRead(pass) && this.mayReply(pass)
  }

  /** Chat access lets a phone see the agent’s screen. Keyboard input requires a separate grant. */
  mayWatchTerminal(pass: Pass): boolean {
    return !!this.options.tasks?.watchTerminal && this.mayApproveFromPhone(pass)
  }

  /** Separate, non-inherited grant. Phones never gain the desktop’s setup, file or device controls. */
  mayDrivePhoneTerminal(pass: Pass): boolean {
    return this.mayWatchTerminal(pass) && !!this.options.tasks?.terminal && !!this.sharingFolder() &&
      this.host.terminalPeers.has(pass.device) && this.host.terminalOwner === this.host.managingDesktop &&
      this.host.book?.trusted(pass.device, this.host.now)?.role === 'phone'
  }

  /** Its controls are a phone's (no Refuse, no End commands): it is a phone, or holds Control through one without Terminal of its own. */
  hasPhoneControls(pass: Pass): boolean {
    return pass.role === 'phone' || (this.holdsAs('control', pass.device) === 'phone' && !this.holdsTerminal(pass.device))
  }

  /** The desktop may open the agent's screen, approve, set YOLO, start tasks and work with folders and groups now. */
  mayUseTerminal(device: string): boolean {
    return this.holdsTerminal(device) && this.host.connectedDevice(device, 'computer')
  }

  /** A phone or the managing desktop can reopen saved Chat. A server's desktop handoffs have their own review. */
  mayContinueFromChat(pass: Pass): boolean {
    const reader = pass.role === 'phone' ||
      (this.options.kind === 'computer' && pass.role === 'computer' && this.mayManageHost(pass.device))
    return reader && this.shareTerminalHistory &&
      (this.options.kind === 'computer' || this.host.shareTerminalSessions) &&
      this.mayRead(pass) && this.mayReply(pass)
  }

  /** The managing computer sees the agents' usage here. */
  managerSeesUsage(pass: Pass): boolean {
    return pass.role === 'computer' && this.host.book?.manages(pass.device) === true &&
      !!this.options.tasks?.status
  }

  /** A phone that can view a desktop sees its usage. Linux servers grant it separately. */
  phoneSeesUsage(pass: Pass): boolean {
    return pass.role === 'phone' && (this.options.kind === 'computer'
      ? this.sharesConversationsWith('phone') && this.mayView(pass)
      : this.holds('usage', pass.device))
  }

  // ---- The managing computer ----------------------------------------------------------------------------------------------

  /** The managing computer may update this host: it may control it, and this host is connected and signed in. */
  mayManageHost(controller: string): boolean {
    return this.options.kind !== 'phone' && this.host.standing === 'member' && this.host.connection === 'on' &&
      !this.host.accountPaused && !this.host.legacyBinding && this.host.book?.trusted(controller, this.host.now)?.role === 'computer' &&
      this.host.book.manages(controller) && this.mayControl(controller)
  }

  /** The managing computer may set what each phone may do on this host. */
  maySetPhoneAccess(controller: string): boolean {
    return this.mayManageHost(controller) && this.takesReplies() &&
      this.takesChatFrom('computer', 'send-message') && this.holds('chat', controller)
  }

  /** On a computer the person sets phone access in its own Devices. */
  setsPhoneAccessHere(): boolean {
    return this.options.kind === 'computer' && this.offers('chat', 'phone')
  }

  phoneAccessLevel(device: string): PhoneAccessLevel {
    if (!this.holds('control', device)) return 'view'
    return this.holds('chat', device) ? 'chat' : 'control'
  }

  /** The phones of the group whose passes hold, with what each may do here. */
  phoneAccessRoster(terminal = false): HostPhoneAccess[] {
    const book = this.host.book
    return (book?.list() ?? []).filter(peer => peer.role === 'phone' && book?.trusted(peer.device, this.host.now))
      .slice(0, 60).map(peer => ({ device: peer.device, access: this.phoneAccessLevel(peer.device),
        ...(terminal ? { terminal: this.host.terminalPeers.has(peer.device) && this.host.terminalOwner === this.host.managingDesktop } : {}) }))
  }
}
