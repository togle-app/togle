// Adding a device by invitation over the Cloudflare test relay: a wrong secret adds nothing, a connection that drops while the
// managing computer is asked to approve a device dismisses that approval and the next invitation works, and clocks that differ by
// seconds between the devices and the relay do not stop a device from being added or from keeping its place.
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { WRONG_INVITATION_SHOWN, WRONG_INVITATION_USED } from './.build/togle.mjs'
import { cloudflareWorld, signedIn, until } from './host-harness.mjs'

const tamper = code => code.slice(0, -3) + (code.at(-3) === 'A' ? 'B' : 'A') + code.slice(-2)

test('an invitation with a wrong secret adds nothing', async t => {
  const { relay, device } = await cloudflareWorld(t)
  const managing = await device('Pairing PC', 'computer', { account: signedIn('token-headless') })
  await managing.connectAccount()
  await until(() => managing.state().connection === 'on', 'the device group')
  const phone = await device('Phone', 'phone', { account: managing.options.account })
  await managing.openInvite()
  const code = managing.state().invite.code
  await phone.joinInvitation(tamper(code))
  await until(() => managing.state().adding?.stage === 'failed', 'the computer to give up')
  assert.equal(managing.state().adding.message, WRONG_INVITATION_SHOWN)
  assert.equal(phone.state().standing, 'alone')
  await until(() => phone.state().problem === 'Could not finish pairing. Show a new QR code on your computer.', 'the phone to say why')
  assert.equal(relay.members.has(phone.state().me.device), false, 'the relay never admitted it as a device of the group')
  assert.deepEqual(managing.state().devices.map(item => item.name), ['Pairing PC'])
  await assert.rejects(managing.confirmAdd(), /There is no device waiting/)
})

test('a Linux host that used a wrong invitation is told to get a new one from the other device', async t => {
  const { device } = await cloudflareWorld(t)
  const managing = await device('Pairing PC', 'computer', { account: signedIn('token-headless') })
  await managing.connectAccount()
  await until(() => managing.state().connection === 'on', 'the device group')
  const host = await device('New Linux server', 'server')
  await managing.openInvite()
  await assert.rejects(host.joinInvitation(managing.state().invite.code), /Sign in with the same Togle account/)
  assert.equal(managing.state().invite.joined, false)
  await host.joinInvitation(tamper(managing.state().invite.code), managing.options.account)
  await until(() => host.state().problem === WRONG_INVITATION_USED, 'the server to say what to do there')
  await until(() => managing.state().adding?.message === WRONG_INVITATION_SHOWN, 'the computer to say what to do there')
  assert.equal(host.state().standing, 'alone')
  assert.deepEqual(managing.state().devices.map(item => item.name), ['Pairing PC'])
})

test('a connection that drops while a device waits for approval dismisses the approval, and the next invitation works', async t => {
  const { relay, device } = await cloudflareWorld(t)
  const managing = await device('Pairing PC', 'computer', { account: signedIn('token-headless') })
  await managing.connectAccount()
  await until(() => managing.state().connection === 'on', 'the device group')
  const host = await device('New Linux server', 'server', {})
  await managing.openInvite()
  await host.joinInvitation(managing.state().invite.code, managing.options.account)
  await until(() => managing.state().adding?.stage === 'confirm', 'the invitation to open the approval screen')
  assert.equal(host.state().standing, 'alone')
  relay.dropAll()
  await until(() => managing.state().adding?.stage === 'failed', 'the old approval to be dismissed when the connection drops')
  await assert.rejects(managing.confirmAdd(), /There is no device waiting/)
  await until(() => managing.state().connection === 'on' && managing.state().link === 'member', 'the managing computer to reconnect')
  managing.cancelAdd()
  await managing.openInvite()
  const replacement = managing.state().invite.code
  await until(() => !host.state().invitation, 'the server to leave its dropped invitation')
  await host.joinInvitation(replacement, managing.options.account)
  await until(() => managing.state().adding?.stage === 'confirm', 'the replacement approval prompt')
  await managing.confirmAdd(managing.state().adding.device)
  await until(() => host.state().standing === 'member', 'the host to join after approval')
})

// A person's devices and the relay never agree on the time to the second. A pass counts from a little before its issuer's clock
// says it starts, in every place a pass is checked: the device's own pass, the relay pass that comes with it, and the relay.
const DAY = 86_400_000

async function groupWithClocks(t, { managing: managingClock = () => Date.now(), relay: relayClock = () => Date.now() } = {}) {
  const world = await cloudflareWorld(t, { now: relayClock })
  const managing = await world.device('Managing PC', 'computer', { account: signedIn('token-clocks'), now: managingClock })
  await managing.connectAccount()
  await until(() => managing.state().connection === 'on', 'the device group')
  return { ...world, managing }
}

for (const [kind, label] of [['phone', 'a phone'], ['computer', 'a computer'], ['server', 'a Linux host']]) {
  test(`${label} whose clock runs behind the managing computer’s is added and connects`, async t => {
    const { device, add, managing } = await groupWithClocks(t)
    const late = await device('Late clock', kind, { now: () => Date.now() - 30_000 })
    await add(managing, late)
    await until(() => late.state().link === 'member', 'the device to connect with its new pass')
    assert.equal(late.state().needsInvitation ?? false, false)
    assert.equal(late.state().problem, undefined)
  })
}

test('a managing computer whose clock runs ahead of the relay’s starts its group and adds a device that connects', async t => {
  const { device, add, managing } = await groupWithClocks(t, { managing: () => Date.now() + 20_000 })
  const phone = await device('Phone', 'phone')
  await add(managing, phone)
  await until(() => phone.state().link === 'member', 'the phone to connect with a pass the relay sees as starting in 20 seconds')
  assert.equal(phone.state().needsInvitation ?? false, false)
})

test('a renewed pass reaches a device whose clock runs behind, and the device keeps its place', async t => {
  // Every clock moves on three days together, so the managing computer renews the passes. By then the phone's is 30 seconds behind.
  let passed = 0, behind = 0
  const { relay, device, add, managing } = await groupWithClocks(t, { managing: () => Date.now() + passed, relay: () => Date.now() + passed })
  const phone = await device('Phone', 'phone', { now: () => Date.now() + passed - behind })
  await add(managing, phone)
  await until(() => phone.state().link === 'member' && managing.state().devices.some(peer => peer.name === 'Phone' && peer.online), 'the phone online')
  const phoneId = phone.state().me.device
  const before = managing.book.get(phoneId).issuedAt
  passed = 3 * DAY
  behind = 30_000
  await managing.renew()
  assert.ok(managing.book.get(phoneId).issuedAt > before, 'the managing computer renewed the phone’s pass')
  await until(() => phone.book.get(phoneId).issuedAt > before, 'the renewed pass to reach the phone')
  assert.equal(phone.state().needsInvitation ?? false, false, 'the phone still holds a relay pass that matches its pass')
  // Its next connection is admitted with the renewed pass.
  relay.dropAll()
  await until(() => phone.state().link === 'member' && managing.state().devices.some(peer => peer.name === 'Phone' && peer.online), 'the phone to reconnect')
  assert.equal(phone.state().needsInvitation ?? false, false)
})
