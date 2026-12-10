// Who may do what on this host: what each of the person's other devices may see here and do here.
//
// A host is a computer or a server that runs agents. It shares the sessions of one folder, and gives every other device
// as much as the person granted that device on this host:
//
//   view       the list of the shared sessions             every paired computer and phone
//   read       a session's conversation                    a device that views, while it is connected
//   control    refuse a request, stop a task, answer       "Other devices may act" is on here, and it holds Control
//   reply      a message into a session                    it may control, and holds Chat
//   terminal   the agent's own screen, Allow once, YOLO,   it may control, and holds Terminal. Computers only
//              new tasks, folders and groups
//   usage      the agents' usage and limits                the managing computer, and a phone that holds Usage
//
// A device that another device added with its own access (its pass says pairedBy) holds Control and Chat wherever the
// device that added it holds them, until this host turns them off for it. With a phone on the way it holds them as a
// phone. On the device that added it, it holds both from the start. Terminal and Usage are never passed on.
//
// The rules keep nothing. They read the host's facts each time, so a rule asked again after a wait answers for now.
// A grant by name is not checked against the pass here: Reach takes a note only from a device whose pass holds, and
// asks after that. test/reach-access.test.mjs has every rule as a table.
import path from 'node:path'
import type { DeviceKind } from '@shared/courier-protocol'
import type { HostPhoneAccess, PhoneAccessLevel, ReachState, RemoteAct } from '@shared/reach'
import type { Book } from './book'
import type { Pass } from './crypto'

/** A saved list of the devices that hold one grant on this host, made under one managing computer. */
export type DeviceAccess = { owner: string; devices: string[]; blocked?: string[]; scope?: string }
/** The grants a host keeps a list for. Terminal has its own list, with the sharing settings. */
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

  // ---- What this host shares at all -----------------------------------------------------------------------------------

  /** The folder whose sessions are shared: the one chosen in a beta build, the pilot folder in a run from source. */
  sharingFolder(): string | undefined {
    return this.options.hostedBeta ? this.host.sharedFolder : this.options.pilotFolder
  }

  private sharesFolder(): boolean {
    return path.isAbsolute(this.sharingFolder() ?? '')
  }

  /** Recent conversations of terminal sessions are shared too. On a computer that choice counts for the pairing it was made in. */
  get shareTerminalHistory(): boolean {
    return this.host.terminalHistoryScope !== undefined &&
      (this.options.kind === 'server' || this.host.terminalHistoryScope === this.host.deviceAccessScope)
  }

  /** This build shares conversations with a device of that kind, and the agents here can report them. Never with a server. */
  private conversationsOn(role: DeviceKind): boolean {
    const enabled = role === 'computer' ? this.options.desktopActivity === true
      : role === 'phone' && this.options.phonePilot === true && this.options.phoneActivity === true
    return enabled && this.options.kind !== 'phone' && !!this.options.tasks?.phone
  }

  /** Conversations of the shared folder go to devices of that kind. */
  sharesConversationsWith(role: DeviceKind): boolean {
    return this.conversationsOn(role) && this.sharesFolder()
  }

  /** This host takes an answer to an agent's question from another device. */
  takesAnswers(): boolean {
    return this.options.kind !== 'phone' && this.options.phonePilot === true && this.host.actOnThis && this.sharesFolder()
  }

  /** This host takes messages into its sessions from another device. */
  takesReplies(): boolean {
    return this.options.phoneMessages === true && this.sharesConversationsWith('phone') && this.takesAnswers() && !!this.options.tasks?.phoneMessage
  }

  /** A computer's messages are taken by a server, and by a computer in a beta build. */
  private chatFromComputers(): boolean {
    return this.options.kind === 'server' || this.options.hostedBeta === true
  }

  /** Which Chat action a device of that kind may send at all: a phone each of them, a computer a message. */
  takesChatFrom(role: DeviceKind, what: RemoteAct['what']): boolean {
    return role === 'phone' || (role === 'computer' && what === 'send-message' &&
      this.chatFromComputers() && this.sharesConversationsWith('computer'))
  }

  // ---- What a device holds here -----------------------------------------------------------------------------------------

  /** This host has that grant to give to a device of that kind: Devices shows the switch for it. */
  offers(kind: DeviceAccessKind, role: DeviceKind): boolean {
    if (kind === 'usage') return role === 'phone' && this.options.hostedBeta === true && this.conversationsOn('phone')
    if (kind === 'control') return !!this.options.tasks && this.options.kind !== 'phone' &&
      (role === 'computer' || (role === 'phone' && this.options.phonePilot === true))
    return this.options.phoneMessages === true && this.conversationsOn('phone') && !!this.options.tasks?.phoneMessage &&
      (role === 'phone' || (role === 'computer' && this.chatFromComputers() && this.conversationsOn('computer')))
  }

  /** The saved list for a grant, as long as it was made under the present managing computer and pairing. */
  grants(kind: DeviceAccessKind): DeviceAccess | undefined {
    const access = this.host.deviceAccess[kind]
    if (access && this.host.book?.manages(access.owner) && (access.scope ?? null) === this.host.deviceAccessScope) return access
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
    if (kind === 'usage' || !this.options.cloudflareOnly || !member?.pairedBy || !book?.trusted(device, this.host.now)) return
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
    if (!this.options.cloudflareOnly || !pass.pairedBy) return true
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

  /** Its controls are a phone's (no Refuse, no End commands): it is a phone, or holds Control through one without Terminal of its own. */
  hasPhoneControls(pass: Pass): boolean {
    return pass.role === 'phone' || (this.holdsAs('control', pass.device) === 'phone' && !this.holdsTerminal(pass.device))
  }

  /** The desktop may open the agent's screen, approve, set YOLO, start tasks and work with folders and groups now. */
  mayUseTerminal(device: string): boolean {
    return this.holdsTerminal(device) && this.host.connectedDevice(device, 'computer')
  }

  /** A phone may continue a saved terminal session, on a server that shares those sessions with their history. */
  mayContinueFromPhone(pass: Pass): boolean {
    return pass.role === 'phone' && this.options.kind === 'server' && this.host.shareTerminalSessions && this.shareTerminalHistory &&
      this.takesReplies() && this.mayView(pass) && this.mayControl(pass.device) &&
      this.holds('chat', pass.device) && this.host.connectedDevice(pass.device, 'phone')
  }

  /** The managing computer sees the agents' usage here, in a beta build. */
  managerSeesUsage(pass: Pass): boolean {
    return pass.role === 'computer' && this.options.hostedBeta === true && this.host.book?.manages(pass.device) === true &&
      !!this.options.tasks?.status
  }

  /** A phone sees usage with the Usage grant. In a pilot run with account usage on, so does a phone the managing computer added. */
  phoneSeesUsage(pass: Pass): boolean {
    return pass.role === 'phone' && ((!pass.pairedBy && this.options.accountUsage === true) || this.holds('usage', pass.device))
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
    return this.options.hostedBeta === true && this.mayManageHost(controller) && this.takesReplies() &&
      this.takesChatFrom('computer', 'send-message') && this.holds('chat', controller)
  }

  /** On a computer in a beta build the person sets phone access in its own Devices. */
  setsPhoneAccessHere(): boolean {
    return this.options.kind === 'computer' && this.options.hostedBeta === true && this.offers('chat', 'phone')
  }

  phoneAccessLevel(device: string): PhoneAccessLevel {
    if (!this.holds('control', device)) return 'view'
    return this.holds('chat', device) ? 'chat' : 'control'
  }

  /** The phones of the group whose passes hold, with what each may do here. */
  phoneAccessRoster(): HostPhoneAccess[] {
    const book = this.host.book
    return (book?.list() ?? []).filter(peer => peer.role === 'phone' && book?.trusted(peer.device, this.host.now))
      .slice(0, 60).map(peer => ({ device: peer.device, access: this.phoneAccessLevel(peer.device) }))
  }
}
