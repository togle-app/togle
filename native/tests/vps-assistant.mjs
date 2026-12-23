// Exercise the selected server's local enrollment bridge with a test phone.
// The manager receives only the permitted choices. Profile IDs and the
// assistant's account context must never cross this setup channel.
import assert from 'node:assert/strict'

export async function verifyVpsAssistant({server, info, phone, computer, target, review}) {
  const inspect = () => review(target)
  const change = (before, action) => review({...target, change:{review:before.review, action}})
  const verify = async (before, action, access) => {
    const next = await change(before, action)
    assert.notEqual(next, 'unavailable', action.kind)
    assert.notEqual(next.review, before.review)
    assert.equal(next.connection,'codex')
    assert.deepEqual(next.profiles,[])
    assert.equal(next.access, access)
    const member = (await info()).phones.find(p => p.device === phone)
    assert.equal(member.geni, access!=='off')
    assert.equal(!!member.assistant_history, access==='history')
    assert(!member.task_checks && !member.terminal)
    return next
  }
  assert.equal(await review(computer),'unavailable')
  assert.equal(await review({...target, scope:'other-host'}),'unavailable')
  const first=await inspect()
  assert.equal(first.connection, 'empty')
  assert.equal(first.access, 'off')
  assert.deepEqual(first.profiles, ['Server reports'])
  assert.equal(await change(first, {kind:'allow'}),'unavailable')
  const connected=await verify(await inspect(),{kind:'connect',index:0},'off')
  assert.equal(await change(connected,{kind:'share_history'}),'unavailable')
  const stale=await inspect()
  // Even choosing the same account again invalidates an earlier review.
  const selected=await server.call('use_geni_profile',{profile:'profile-1'})
  assert.equal(selected.result, 'geni_connection')
  assert(selected.data.context)
  assert.equal(await change(stale,{kind:'allow'}),'unavailable')
  assert.equal((await info()).phones.find(p=>p.device===phone)?.geni,false)
  const before = await inspect()
  const phoneOnly = await verify(before,{kind:'allow'},'ask')
  const history = await verify(phoneOnly,{kind:'share_history'},'history')
  const privateChat = await verify(history,{kind:'hide_history'},'ask')
  await verify(privateChat,{kind:'revoke'},'off')
  assert.equal(await change(before,{kind:'allow'}),'unavailable')
  console.log('The VPS connected a reviewed sign-in without granting the phone access. A changed account review, computer request and replay failed. Questions and history had separate receipts.')
  return async enabled => {
    const current = await inspect()
    assert.equal(current.access, enabled?'off':'ask')
    await verify(current,{kind:enabled?'allow':'revoke'},enabled?'ask':'off')
  }
}
