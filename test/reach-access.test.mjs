// Who may do what on a host, as a table. Each row is one situation: which host, what it granted, and then what every
// other device of the group may do there. The rules are in src/main/reach/access.ts; Reach asks them and decides nothing
// itself. A change to a rule shows here as a changed row.
import assert from 'node:assert/strict'
import { test } from 'node:test'

const { HostAccess } = await import('./.build/togle.mjs')

/** The switches of an installed beta build. A run from source sets them one by one. */
const BETA = { hostedBeta: true, cloudflareOnly: true, phonePilot: true, phoneActivity: true, phoneMessages: true, desktopActivity: true }
/** What the agents' side of a computer or a server can do for Reach. */
const TASKS = { phone: {}, phoneMessage() {}, status() {}, terminal() {} }

/** The person's devices. `pairedBy` names the device that added one and shared its own access with it. */
const GROUP = [
  { device: 'manager', role: 'computer' },
  { device: 'desktop', role: 'computer' },
  { device: 'laptop', role: 'computer' },
  { device: 'phone', role: 'phone' },
  { device: 'server', role: 'server' },
  { device: 'laptop-guest', role: 'computer', pairedBy: 'laptop' },
  { device: 'laptop-phone', role: 'phone', pairedBy: 'laptop' },
  { device: 'phone-guest', role: 'computer', pairedBy: 'phone' }
]

/**
 * A host as the rules see it. Without a word about it, the host is the desktop in a beta build that shares a folder.
 * `folder: false` shares none and `tasks: false` is a device without agents.
 */
function host({ me = 'desktop', build = BETA, tasks = TASKS, folder = '/work/app', acts = true, control = [], chat = [], usage = [],
  blocked = [], terminal = [], offline = [], expired = [], added = [], ...state } = {}) {
  const members = new Map([...GROUP, ...added].map(pass => [pass.device, pass]))
  const book = {
    get: device => members.get(device),
    list: () => [...members.values()],
    manages: device => device === 'manager',
    // As Book.trusted: the device's own pass holds, and so does the pass of each device on the way to the one that added it.
    trusted(device) {
      for (let pass = members.get(device); pass; pass = members.get(pass.pairedBy)) {
        if (expired.includes(pass.device)) return
        if (!pass.pairedBy) return members.get(device)
      }
    }
  }
  const saved = (devices, kind) => ({ owner: 'manager', devices, ...(kind !== 'usage' && blocked.length ? { blocked } : {}) })
  const facts = {
    me, book, now: 0, standing: 'member', legacyBinding: false, accountPaused: false, connection: 'on',
    actOnThis: acts, sharedFolder: folder || undefined, shareTerminalSessions: false, terminalHistoryScope: undefined, deviceAccessScope: null,
    deviceAccess: { control: saved(control, 'control'), chat: saved(chat, 'chat'), usage: saved(usage, 'usage') },
    terminalPeers: new Set(terminal), terminalOwner: terminal.length ? 'manager' : undefined, managingDesktop: 'manager',
    // As Reach.connectedDevice: this host is connected to the group, the device is online and its pass holds.
    connectedDevice: (device, role) => facts.standing === 'member' && facts.connection === 'on' && !offline.includes(device) &&
      book.trusted(device)?.role === role,
    ...state
  }
  const access = new HostAccess({ kind: members.get(me).role, ...build, tasks: tasks || undefined }, facts)
  return { access, book, connected: facts.connectedDevice, others: [...members.keys()].filter(device => device !== me) }
}

/** What the host offers at all, before any device is looked at. */
function offers({ access }) {
  return [
    access.sharingFolder() && 'folder',
    access.sharesConversationsWith('computer') && 'conversations-to-computers',
    access.sharesConversationsWith('phone') && 'conversations-to-phones',
    access.takesAnswers() && 'answers',
    access.takesReplies() && 'replies',
    access.shareTerminalHistory && 'history'
  ].filter(Boolean).join(' ') || 'nothing'
}

/**
 * What one device may do on the host, in words:
 *   view      it is told the host's shared sessions
 *   read      it may open a session's conversation now (it is connected)
 *   control   refuse a request, stop a task, answer a question
 *   reply     send a message into a session
 *   terminal  the agent's own screen, Allow once, YOLO, new tasks, folders and groups
 *   usage     the agents' usage and limits
 *   manage    update the host from the managing computer
 *   manage-phones  set what a phone may do on this host, from the managing computer
 *   continue  continue a saved terminal session from a phone
 *   as-phone  its controls are a phone's: no Refuse, no End commands
 */
function may({ access, book, connected }, device) {
  const pass = book.get(device)
  const view = access.mayView(pass)
  const control = access.mayControl(device)
  return [
    view && 'view',
    access.mayRead(pass) && 'read',
    control && 'control',
    access.mayReply(pass) && 'reply',
    access.mayUseTerminal(device) && 'terminal',
    (access.phoneSeesUsage(pass) || access.managerSeesUsage(pass)) && 'usage',
    access.mayManageHost(device) && 'manage',
    access.maySetPhoneAccess(device) && 'manage-phones',
    access.mayContinueFromPhone(pass) && 'continue',
    control && access.hasPhoneControls(pass) && 'as-phone'
  ].filter(Boolean).join(' ') || 'nothing'
}

/** With nothing granted: every computer and phone views and reads, the managing computer also sees usage, a server nothing. */
const UNGRANTED = { manager: 'view read usage', server: 'nothing' }
const VIEWER = 'view read'
const EVERYTHING = { control: ['manager', 'laptop', 'phone'], chat: ['manager', 'laptop', 'phone'], terminal: ['laptop'] }
const NEW_PHONE = { device: 'new-phone', role: 'phone', pairedBy: 'desktop' }
/** The pilot switches of a run from source, with the folder that stands in for the shared one. */
const PILOT = { phonePilot: true, phoneActivity: true, phoneMessages: true, desktopActivity: true, pilotFolder: '/work/pilot' }

// Each row: the situation, how it differs from the usual host, what the host then offers, and the devices that get
// something else than with nothing granted.
const ROWS = [
  // On the desktop, a paired computer in a beta build that shares a folder.
  ['nothing granted: computers and phones view and read, the managing computer also sees usage, a server gets nothing', {},
    'folder conversations-to-computers conversations-to-phones answers replies', {}],
  ['the laptop holds Control: so do the devices the laptop added, a phone among them as a phone', { control: ['laptop'] },
    'folder conversations-to-computers conversations-to-phones answers replies', {
    laptop: 'view read control',
    'laptop-guest': 'view read control',
    'laptop-phone': 'view read control as-phone'
  }],
  ['the laptop holds Control and Chat', { control: ['laptop'], chat: ['laptop'] },
    'folder conversations-to-computers conversations-to-phones answers replies', {
    laptop: 'view read control reply',
    'laptop-guest': 'view read control reply',
    'laptop-phone': 'view read control reply as-phone'
  }],
  ['Chat without Control gives nothing', { chat: ['laptop'] },
    'folder conversations-to-computers conversations-to-phones answers replies', {}],
  ['the laptop holds Control and Terminal: Terminal is not passed on to the devices it added', { control: ['laptop'], terminal: ['laptop'] },
    'folder conversations-to-computers conversations-to-phones answers replies', {
    laptop: 'view read control terminal',
    'laptop-guest': 'view read control',
    'laptop-phone': 'view read control as-phone'
  }],
  ['Terminal without Control gives nothing', { terminal: ['laptop'] },
    'folder conversations-to-computers conversations-to-phones answers replies', {}],
  ['a Terminal grant made under another managing computer gives nothing', { control: ['laptop'], terminal: ['laptop'], terminalOwner: 'laptop' },
    'folder conversations-to-computers conversations-to-phones answers replies', {
    laptop: 'view read control',
    'laptop-guest': 'view read control',
    'laptop-phone': 'view read control as-phone'
  }],
  ['the phone holds Control: the computer it added holds it as a phone', { control: ['phone'] },
    'folder conversations-to-computers conversations-to-phones answers replies', {
    phone: 'view read control as-phone',
    'phone-guest': 'view read control as-phone'
  }],
  ['the phone holds Control and Chat', { control: ['phone'], chat: ['phone'] },
    'folder conversations-to-computers conversations-to-phones answers replies', {
    phone: 'view read control reply as-phone',
    'phone-guest': 'view read control reply as-phone'
  }],
  ["a computer that holds Control through a phone and Terminal by name has a computer's controls", { control: ['phone'], terminal: ['phone-guest'] },
    'folder conversations-to-computers conversations-to-phones answers replies', {
    phone: 'view read control as-phone',
    'phone-guest': 'view read control terminal'
  }],
  ['the phone holds Usage', { usage: ['phone'] },
    'folder conversations-to-computers conversations-to-phones answers replies', {
    phone: 'view read usage'
  }],
  ['the managing computer holds Control: it may also update this host', { control: ['manager'] },
    'folder conversations-to-computers conversations-to-phones answers replies', {
    manager: 'view read control usage manage'
  }],
  ['the managing computer holds Control and Chat: it may also set what phones may do here', { control: ['manager'], chat: ['manager'] },
    'folder conversations-to-computers conversations-to-phones answers replies', {
    manager: 'view read control reply usage manage manage-phones'
  }],
  ['the host turned Control and Chat off for the devices that others added', { control: ['laptop', 'phone'], chat: ['laptop', 'phone'], blocked: ['laptop-guest', 'laptop-phone', 'phone-guest'] },
    'folder conversations-to-computers conversations-to-phones answers replies', {
    laptop: 'view read control reply',
    phone: 'view read control reply as-phone'
  }],
  ['a phone this host added itself holds Control and Chat here without a grant', { added: [NEW_PHONE] },
    'folder conversations-to-computers conversations-to-phones answers replies', {
    'new-phone': 'view read control reply as-phone'
  }],
  ['until the host turns that off for it', { added: [NEW_PHONE], blocked: ['new-phone'] },
    'folder conversations-to-computers conversations-to-phones answers replies', {}],
  ['a computer that a server added views nothing', { added: [{ device: 'server-guest', role: 'computer', pairedBy: 'server' }] },
    'folder conversations-to-computers conversations-to-phones answers replies', {
    'server-guest': 'nothing'
  }],
  ['unless it holds Control by name', { added: [{ device: 'server-guest', role: 'computer', pairedBy: 'server' }], control: ['server-guest'] },
    'folder conversations-to-computers conversations-to-phones answers replies', {
    'server-guest': 'view read control'
  }],
  ['or Chat by name, which alone lets it view', { added: [{ device: 'server-guest', role: 'computer', pairedBy: 'server' }], chat: ['server-guest'] },
    'folder conversations-to-computers conversations-to-phones answers replies', {}],
  // What the host itself has switched on or off.
  ['"Other devices may act on this computer" is off: nobody controls, whatever was granted', { ...EVERYTHING, acts: false },
    'folder conversations-to-computers conversations-to-phones', {}],
  ['no folder is shared: nothing to read, reply to or open in Terminal', { ...EVERYTHING, folder: false },
    'nothing', {
    manager: 'view control usage manage',
    laptop: 'view control',
    phone: 'view control as-phone',
    'laptop-guest': 'view control',
    'laptop-phone': 'view control as-phone',
    'phone-guest': 'view control as-phone'
  }],
  ['the laptop and the phone are offline: they read nothing and the laptop has no Terminal', { ...EVERYTHING, offline: ['laptop', 'phone'] },
    'folder conversations-to-computers conversations-to-phones answers replies', {
    manager: 'view read control reply usage manage manage-phones',
    laptop: 'view control reply',
    phone: 'view control reply as-phone',
    'laptop-guest': 'view read control reply',
    'laptop-phone': 'view read control reply as-phone',
    'phone-guest': 'view read control reply as-phone'
  }],
  ['this host is not connected to the group: nobody reads, no Terminal, no managing', { ...EVERYTHING, connection: undefined },
    'folder conversations-to-computers conversations-to-phones answers replies', {
    manager: 'view control reply usage',
    laptop: 'view control reply',
    phone: 'view control reply as-phone',
    'laptop-guest': 'view control reply',
    'laptop-phone': 'view control reply as-phone',
    'phone-guest': 'view control reply as-phone'
  }],
  ['the Togle account is signed out on this host: no Terminal, no managing. Reach also stops listening to other devices then', { ...EVERYTHING, accountPaused: true },
    'folder conversations-to-computers conversations-to-phones answers replies', {
    manager: 'view read control reply usage',
    laptop: 'view read control reply',
    phone: 'view read control reply as-phone',
    'laptop-guest': 'view read control reply',
    'laptop-phone': 'view read control reply as-phone',
    'phone-guest': 'view read control reply as-phone'
  }],
  ["the laptop's pass ran out: the devices it added lose everything. Reach asks no rule about the laptop itself any more", { ...EVERYTHING, expired: ['laptop'] },
    'folder conversations-to-computers conversations-to-phones answers replies', {
    manager: 'view read control reply usage manage manage-phones',
    laptop: 'view control reply',
    phone: 'view read control reply as-phone',
    'laptop-guest': 'nothing',
    'laptop-phone': 'nothing',
    'phone-guest': 'view read control reply as-phone'
  }],
  ['grants saved under another managing computer count for nothing', { ...EVERYTHING, deviceAccess: { control: { owner: 'laptop', devices: ['laptop', 'phone'] } } },
    'folder conversations-to-computers conversations-to-phones answers replies', {}],
  ['grants saved for an earlier pairing of this computer count for nothing', { ...EVERYTHING, deviceAccessScope: 'pairing-2' },
    'folder conversations-to-computers conversations-to-phones answers replies', {}],
  ['grants saved for this pairing count', { deviceAccessScope: 'pairing-2', deviceAccess: { control: { owner: 'manager', devices: ['laptop'], scope: 'pairing-2' } } },
    'folder conversations-to-computers conversations-to-phones answers replies', {
    laptop: 'view read control',
    'laptop-guest': 'view read control',
    'laptop-phone': 'view read control as-phone'
  }],
  ['a computer shares the recent conversations of terminal sessions', { control: ['laptop'], terminalHistoryScope: null },
    'folder conversations-to-computers conversations-to-phones answers replies history', {
    laptop: 'view read control',
    'laptop-guest': 'view read control',
    'laptop-phone': 'view read control as-phone'
  }],
  ['but not when that choice was made for an earlier pairing', { control: ['laptop'], terminalHistoryScope: 'pairing-1' },
    'folder conversations-to-computers conversations-to-phones answers replies', {
    laptop: 'view read control',
    'laptop-guest': 'view read control',
    'laptop-phone': 'view read control as-phone'
  }],
  ['a phone cannot continue a terminal session on a computer', { control: ['phone'], chat: ['phone'], shareTerminalSessions: true, terminalHistoryScope: null },
    'folder conversations-to-computers conversations-to-phones answers replies history', {
    phone: 'view read control reply as-phone',
    'phone-guest': 'view read control reply as-phone'
  }],
  // On the managing computer.
  ['on the managing computer, nothing granted', { me: 'manager' },
    'folder conversations-to-computers conversations-to-phones answers replies', {}],
  ['on the managing computer, a phone it added with its own access', { me: 'manager', added: [{ device: 'new-phone', role: 'phone', pairedBy: 'manager' }] },
    'folder conversations-to-computers conversations-to-phones answers replies', {
    'new-phone': 'view read control reply as-phone'
  }],
  // On a server.
  ['on a server, nothing granted', { me: 'server' },
    'folder conversations-to-computers conversations-to-phones answers replies', {}],
  ['on a server, the managing computer holds Control, Chat and Terminal', { me: 'server', control: ['manager'], chat: ['manager'], terminal: ['manager'] },
    'folder conversations-to-computers conversations-to-phones answers replies', {
    manager: 'view read control reply terminal usage manage manage-phones'
  }],
  ['on a server that shares terminal sessions with their history, the phone may continue one', { me: 'server', control: ['phone'], chat: ['phone'], shareTerminalSessions: true, terminalHistoryScope: null },
    'folder conversations-to-computers conversations-to-phones answers replies history', {
    phone: 'view read control reply continue as-phone',
    'phone-guest': 'view read control reply as-phone'
  }],
  ['not without Chat', { me: 'server', control: ['phone'], shareTerminalSessions: true, terminalHistoryScope: null },
    'folder conversations-to-computers conversations-to-phones answers replies history', {
    phone: 'view read control as-phone',
    'phone-guest': 'view read control as-phone'
  }],
  ['not while the server keeps its terminal sessions to itself', { me: 'server', control: ['phone'], chat: ['phone'], terminalHistoryScope: null },
    'folder conversations-to-computers conversations-to-phones answers replies history', {
    phone: 'view read control reply as-phone',
    'phone-guest': 'view read control reply as-phone'
  }],
  // What the agents on the host can do.
  ['a host whose agents can neither report conversations nor take messages', { ...EVERYTHING, tasks: {} },
    'folder answers', {
    manager: 'view control manage',
    laptop: 'view control',
    phone: 'view control as-phone',
    'laptop-guest': 'view control',
    'laptop-phone': 'view control as-phone',
    'phone-guest': 'view control as-phone'
  }],
  ['there, a computer that a phone added views nothing while the phone holds no grant', { tasks: {} },
    'folder answers', {
    manager: 'view',
    laptop: 'view',
    phone: 'view',
    'laptop-guest': 'view',
    'laptop-phone': 'view',
    'phone-guest': 'nothing'
  }],
  ['a host whose agents report conversations but take no messages', { ...EVERYTHING, tasks: { phone: {}, status() {}, terminal() {} } },
    'folder conversations-to-computers conversations-to-phones answers', {
    manager: 'view read control usage manage',
    laptop: 'view read control terminal',
    phone: 'view read control as-phone',
    'laptop-guest': 'view read control',
    'laptop-phone': 'view read control as-phone',
    'phone-guest': 'view read control as-phone'
  }],
  ['a phone runs no agents and offers nothing', { me: 'phone', tasks: false, folder: false },
    'nothing', {
    manager: 'view',
    desktop: 'view',
    laptop: 'view',
    'laptop-guest': 'view',
    'laptop-phone': 'view',
    'phone-guest': 'view'
  }],
  // A run from source. Its switches are set one by one, and a pilot folder stands in for the shared one.
  ['a run from source against the old relay: grants count by name only and are not passed on', { control: ['manager', 'laptop'], chat: ['manager', 'laptop'], terminal: ['laptop'], build: {} },
    'nothing', {
    manager: 'view control manage',
    laptop: 'view control',
    phone: 'view',
    'laptop-guest': 'view',
    'laptop-phone': 'view',
    'phone-guest': 'view'
  }],
  ['a run from source with the pilot switches and a pilot folder', { ...EVERYTHING, build: PILOT },
    'folder conversations-to-computers conversations-to-phones answers replies', {
    manager: 'view read control manage',
    laptop: 'view read control terminal',
    phone: 'view read control reply as-phone'
  }],
  ['the same without a pilot folder', { ...EVERYTHING, build: { ...PILOT, pilotFolder: undefined } },
    'nothing', {
    manager: 'view control manage',
    laptop: 'view control',
    phone: 'view control as-phone',
    'laptop-guest': 'view',
    'laptop-phone': 'view',
    'phone-guest': 'view'
  }],
  ['the pilot without conversations for computers', { ...EVERYTHING, build: { ...PILOT, desktopActivity: false } },
    'folder conversations-to-phones answers replies', {
    manager: 'view control manage',
    laptop: 'view control terminal',
    phone: 'view read control reply as-phone',
    'laptop-guest': 'view',
    'phone-guest': 'view'
  }],
  ['the pilot without conversations for phones', { ...EVERYTHING, build: { ...PILOT, phoneActivity: false } },
    'folder conversations-to-computers answers', {
    manager: 'view read control manage',
    laptop: 'view read control terminal',
    phone: 'view control as-phone',
    'laptop-phone': 'view'
  }],
  ['the pilot with account usage: for a phone the managing computer added, not for one another device added', { build: { ...PILOT, accountUsage: true } },
    'folder conversations-to-computers conversations-to-phones answers replies', {
    manager: 'view read',
    phone: 'view read usage'
  }]
]

for (const [situation, setup, offered, differs] of ROWS) {
  test(`access: ${situation}`, () => {
    const world = host(setup)
    assert.equal(offers(world), offered, 'what the host offers')
    const expected = Object.fromEntries(world.others.map(device => [device, differs[device] ?? UNGRANTED[device] ?? VIEWER]))
    assert.deepEqual(Object.fromEntries(world.others.map(device => [device, may(world, device)])), expected)
  })
}

/** The switches a host shows for a device of each kind: the grants that exist there at all. */
function switches({ access }) {
  return ['control', 'chat', 'usage'].map(kind => {
    const roles = ['computer', 'phone', 'server'].filter(role => access.offers(kind, role))
    return roles.length ? `${kind}: ${roles.join(' ')}` : ''
  }).filter(Boolean).join(', ') || 'none'
}

test('access: which grants a host has to give, by the kind of device', () => {
  const beta = 'control: computer phone, chat: computer phone, usage: phone'
  assert.equal(switches(host()), beta)
  assert.equal(switches(host({ me: 'server' })), beta)
  assert.equal(switches(host({ folder: false, acts: false })), beta, 'the switches do not depend on what is shared now')
  assert.equal(switches(host({ me: 'phone', tasks: false })), 'none')
  assert.equal(switches(host({ tasks: false })), 'none', 'a computer without agents has nothing to control')
  assert.equal(switches(host({ tasks: {} })), 'control: computer phone')
  assert.equal(switches(host({ build: {} })), 'control: computer', 'a run from source: no phone controls without the pilot')
  assert.equal(switches(host({ build: { phonePilot: true } })), 'control: computer phone')
  assert.equal(switches(host({ build: { phonePilot: true, phoneActivity: true, phoneMessages: true } })), 'control: computer phone, chat: phone')
  assert.equal(switches(host({ build: { phonePilot: true, phoneActivity: true, phoneMessages: true, desktopActivity: true } })),
    'control: computer phone, chat: phone', 'Chat from a computer is for a beta build or a server')
  assert.equal(switches(host({ me: 'server', build: { phonePilot: true, phoneActivity: true, phoneMessages: true, desktopActivity: true } })),
    'control: computer phone, chat: computer phone')
  assert.equal(switches(host({ me: 'server', build: { phonePilot: true, phoneActivity: true, phoneMessages: true } })),
    'control: computer phone, chat: phone', 'no Chat for a computer that is shown no conversations')
})

test('access: the phones of the group and what each may do here, as the managing computer is told', () => {
  const { access } = host({ control: ['phone', 'laptop'], chat: ['phone'], added: [NEW_PHONE], expired: ['laptop'] })
  assert.deepEqual(access.phoneAccessRoster(), [
    { device: 'phone', access: 'chat' },
    { device: 'new-phone', access: 'chat' }
  ], 'the phone the laptop added is left out while the laptop\'s pass does not hold')
  assert.deepEqual(host({ control: ['phone', 'laptop'] }).access.phoneAccessRoster(), [
    { device: 'phone', access: 'control' },
    { device: 'laptop-phone', access: 'control' }
  ])
  assert.deepEqual(host().access.phoneAccessRoster().map(item => item.access), ['view', 'view'])
  assert.equal(host().access.setsPhoneAccessHere(), true)
  assert.equal(host({ me: 'server' }).access.setsPhoneAccessHere(), false, 'a server\'s phones are set from the managing computer')
  assert.equal(host({ build: { phonePilot: true, phoneActivity: true, phoneMessages: true } }).access.setsPhoneAccessHere(), false)
})

test('access: the Terminal grant by itself, which a YOLO change checks again', () => {
  const granted = { control: ['laptop'], terminal: ['laptop'] }
  const holds = setup => host({ ...granted, ...setup }).access.holdsTerminal('laptop')
  assert.equal(holds({}), true)
  assert.equal(holds({ offline: ['laptop'] }), true, 'the grant stands while the desktop is offline; opening a terminal needs it connected')
  assert.equal(host({ ...granted, offline: ['laptop'] }).access.mayUseTerminal('laptop'), false)
  assert.equal(holds({ connection: undefined }), false, 'this host is not connected to the group')
  assert.equal(holds({ standing: 'removed' }), false)
  assert.equal(holds({ accountPaused: true }), false)
  assert.equal(holds({ legacyBinding: true }), false)
  assert.equal(holds({ expired: ['laptop'] }), false)
  assert.equal(holds({ tasks: { phone: {}, phoneMessage() {}, status() {} } }), false, 'the agents here have no terminal to give')
  assert.equal(host({ control: ['phone'], terminal: ['phone'] }).access.holdsTerminal('phone'), false, 'Terminal is for computers')
})
