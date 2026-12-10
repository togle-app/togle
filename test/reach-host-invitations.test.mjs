// Adding a device by invitation over the Cloudflare test relay: a wrong secret adds nothing, and a connection that drops while the
// managing computer is asked to approve a device dismisses that approval; the next invitation works.
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { WRONG_CODE } from './.build/togle.mjs'
import { cloudflareWorld, signedIn, until } from './host-harness.mjs'

const tamper = code => code.slice(0, -3) + (code.at(-3) === 'A' ? 'B' : 'A') + code.slice(-2)

test('an invitation with a wrong secret adds nothing', async t => {
  const { relay, device } = await cloudflareWorld(t)
  const managing = await device('Pairing PC', 'computer', { account: signedIn('token-headless'), hostedBeta: true })
  await managing.connectAccount()
  await until(() => managing.state().connection === 'on', 'the device group')
  const phone = await device('Phone', 'phone', { account: managing.options.account })
  await managing.openInvite()
  const code = managing.state().invite.code
  await phone.joinInvitation(tamper(code))
  await until(() => managing.state().adding?.stage === 'failed', 'the computer to give up')
  assert.equal(managing.state().adding.message, WRONG_CODE)
  assert.equal(phone.state().standing, 'alone')
  await until(() => phone.state().problem === 'Could not finish pairing. Show a new QR code on your computer.', 'the phone to say why')
  assert.equal(relay.members.has(phone.state().me.device), false, 'the relay never admitted it as a device of the group')
  assert.deepEqual(managing.state().devices.map(item => item.name), ['Pairing PC'])
  await assert.rejects(managing.confirmAdd(), /There is no device waiting/)
})

test('a connection that drops while a device waits for approval dismisses the approval, and the next invitation works', async t => {
  const { relay, device } = await cloudflareWorld(t)
  const managing = await device('Pairing PC', 'computer', { account: signedIn('token-headless'), hostedBeta: true })
  await managing.connectAccount()
  await until(() => managing.state().connection === 'on', 'the device group')
  const host = await device('New Linux server', 'server', { hostedBeta: true })
  await managing.openInvite()
  await host.joinInvitation(managing.state().invite.code)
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
  await host.joinInvitation(replacement)
  await until(() => managing.state().adding?.stage === 'confirm', 'the replacement approval prompt')
  await managing.confirmAdd(managing.state().adding.device)
  await until(() => host.state().standing === 'member', 'the host to join after approval')
})
