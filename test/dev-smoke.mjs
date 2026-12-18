// Optional live check against the developer's loopback stack. No external mail or persistent client credentials.
import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { setTimeout as delay } from 'node:timers/promises'
import { devConfig, Reach, StudioAccount } from './.build/togle.mjs'

const settings = devConfig(process.cwd())
if (settings.accountUrl !== 'http://127.0.0.1:55431' || settings.relay !== 'ws://127.0.0.1:18787/v1') {
  throw Error('Start the local Togle Dev services before running this check.')
}
const inbox = 'http://127.0.0.1:55434/api/v1'
const email = 'smoke-' + randomUUID() + '@dev.example.com'
async function until(check, label) {
  for (let attempt = 0; attempt < 100; attempt++) {
    const result = await check()
    if (result) return result
    await delay(150)
  }
  throw Error('Timed out waiting for ' + label)
}
function memory() {
  const data = new Map()
  return { read: async key => data.get(key) ?? null, write: async (key, value) => { data.set(key, value) } }
}
const account = new StudioAccount({ url: settings.accountUrl, publicKey: settings.key, store: memory() })
const client = kind => new Reach({ courier: settings.relay, kind, account, name: () => 'Dev ' + kind, store: memory() })
const desktop = client('computer')
const phone = client('phone')
try {
  await account.sendCode(email)
  const code = await until(async () => {
    const { messages } = await (await fetch(inbox + '/messages')).json()
    const message = messages.find(m => m.To.some(to => to.Address === email))
    if (!message) return
    const body = await (await fetch(inbox + '/message/' + message.ID)).json()
    return /\b(\d{6,10})\b/.exec(body.Text)?.[1]
  }, 'a code in the local mailbox')
  await account.verify(email, code)
  assert((await account.plan())?.reachBeta, 'the local test account has access')
  await desktop.start()
  await desktop.connectAccount()
  await until(() => desktop.state().connection === 'on', 'desktop connection')
  await desktop.openInvite()
  await phone.start()
  await phone.joinInvitation(desktop.state().invite.code)
  await until(() => desktop.state().adding?.device, 'device approval')
  await desktop.confirmAdd(desktop.state().adding.device)
  await until(() => phone.state().connection === 'on', 'phone connection')
  assert.equal(desktop.state().devices.length, 2)
  console.log('Togle Dev sign-in, local relay, invitation and phone approval passed with two simulated clients.')
} finally {
  desktop.stop()
  phone.stop()
}
