// The world for tests of what a host does for the other devices of its group: a Cloudflare test relay, devices that join it the way
// a person's devices do (the first computer starts the group, the others are added by invitation) and a stand-in for the agents.
// `cloudflareWorld(t)` makes one relay for a test and stops everything when the test ends. Every account token is the one account
// the tests sign in as.
import assert from 'node:assert/strict'
import { fastCourier } from './cloudflare-relay.mjs'
import { DeviceChannel, Reach } from './.build/togle.mjs'
import { Reach as PhoneReach } from './.build/phone-reach.mjs'

export const memoryStore = () => {
  const files = new Map()
  return { files, read: async (name) => structuredClone(files.get(name) ?? null), write: async (name, value) => { if (value === null) files.delete(name); else files.set(name, structuredClone(value)) } }
}

export const signedIn = (token) => ({ who: () => ({ email: 'ana@example.com', user: 'ana' }), token: async () => token, signOut: async () => {}, load: async () => {} })

export const until = async (check, what, ms = 8000) => {
  const began = Date.now()
  for (;;) {
    const value = await check()
    if (value) return value
    if (Date.now() - began > ms) throw new Error(`Timed out waiting for ${what}`)
    await new Promise((resolve) => setTimeout(resolve, 20))
  }
}

/** The agents on a computer, as Reach sees them: one task waits to run a command. */
export class Tasks {
  constructor() {
    this.done = []
    // One device snapshot. A clock tick between rows must not reorder this fixture.
    const updatedAt = Date.now()
    this.tasks = [{
      key: 'codex:t1', id: 't1', runner: 'codex', agent: 'Codex', title: 'Apply the staging plan', folder: '/work/infra', state: 'waiting',
      updatedAt, mine: true, commandsRunning: false, line: 'Wants to run terraform apply',
      pending: [{ id: 'r1', kind: 'command', command: 'terraform apply -var-file=staging.tfvars', offersAlways: false, danger: 'Changes what runs in production' }]
    }, {
      key: 'claude:s9', id: 's9', runner: 'claude', agent: 'Claude Code', title: 'Fix the login redirect', folder: '/work/website', state: 'working',
      updatedAt, mine: false, commandsRunning: false, line: 'Working', pending: []
    }, {
      // A task in the background with the agent's own screen (Claude Code): its screen is open in Togle on that computer.
      key: 'claude:bg1', id: 'bg1', runner: 'claude', agent: 'Claude Code', title: 'Rebuild the pricing page', folder: '/work/website', state: 'waiting',
      updatedAt, mine: true, commandsRunning: false, line: 'Wants to run npm run migrate', terminal: true, screen: true, job: 'abc12345',
      pending: [{ id: 'r2', kind: 'command', command: 'npm run migrate', offersAlways: false }]
    }, {
      // An agent without a protocol, run in a terminal of Togle's own: Togle only watches it.
      key: 'term-aider:t1', id: 't1', runner: 'term-aider', agent: 'Aider', title: 'Rename the module', folder: '/work/api-server', state: 'working',
      updatedAt, mine: true, commandsRunning: false, line: 'Working', terminal: true, pending: []
    }]
  }
  async list() { return structuredClone(this.tasks) }
  answer(key, request, decision) { this.done.push(['answer', key, request, decision]); const task = this.tasks.find((item) => item.key === key); task.pending = task.pending.filter((item) => item.id !== request) }
  async stop(key) { this.done.push(['stop', key]) }
  async endCommands(key) { this.done.push(['end-commands', key]); return 1 }
}


/**
 * A relay and the devices around it. `device(name, kind, extra)` starts a computer, a server or a phone (the phone's own Reach).
 * `add(computer, newDevice, allowControl)` adds it the way the person does: the computer shows an invitation, the device
 * joins with it, the computer reads the add screen and says yes. `relayOptions` go to fastCourier (deliver, now, reconnect, ...).
 */
export async function cloudflareWorld(t, { now, deliver, reconnect = false, ...relayOptions } = {}) {
  const started = []
  const relay = await fastCourier(now, deliver, reconnect, true, {
    enroll: (_frame, ok) => ok(), accounts: { get: token => (token ? 'ana' : undefined) }, ...relayOptions
  })
  relay.allowServer()
  t.after(async () => {
    for (const reach of started) await reach.stop()
    await relay.close()
  })
  const device = async (name, kind = 'computer', extra = {}) => {
    const Class = kind === 'phone' ? PhoneReach : Reach
    const reach = new Class({ courier: relay.url, store: memoryStore(), kind, name: () => name, delays: [50, 100], ...extra })
    await reach.start()
    started.push(reach)
    return reach
  }
  async function add(computer, newDevice, allowControl = false) {
    // A new device is signed in as the person the computer belongs to.
    if (!newDevice.options.account && computer.options.account) newDevice.options.account = computer.options.account
    await computer.openInvite()
    await newDevice.joinInvitation(computer.state().invite.code)
    await until(() => computer.state().adding?.stage === 'confirm', 'the add screen')
    const shown = computer.state().adding
    await computer.confirmAdd(shown.device)
    // The add screen gives no control. A test that wants it grants it as the person does in Devices, once the device is in.
    await until(() => newDevice.state().standing === 'member' && computer.state().adding?.stage === 'added', 'the device to be added')
    if (allowControl) {
      if (computer.access.offers('chat', shown.role)) await computer.setChatAccess(shown.device, true)
      await computer.setControlAccess(shown.device, true)
    }
    return shown
  }
  return { relay, device, add, started }
}

/**
 * Reads the notes devices send each other before they are sealed, so a test can see what was sent and hold or drop specific boxes
 * at the relay (`deliver`). Returns `box => note`. The notes seen so far are those sealed after the call.
 */
export function observeNotes(t) {
  const notes = new Map()
  const seal = DeviceChannel.prototype.seal
  t.mock.method(DeviceChannel.prototype, 'seal', function (plaintext) {
    const box = seal.call(this, plaintext)
    notes.set(box.box, JSON.parse(plaintext.toString('utf8')))
    return box
  })
  return box => notes.get(box.box)
}

/** A beta computer or server that shares one folder and takes actions from the devices that hold the grants. */
export async function shareFolder(reach, folder, options = {}) {
  await reach.setSharedFolder(folder, options)
  await reach.setActOnThis(true)
}
