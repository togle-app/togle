// Prove that a Dev update can't discard a real request in the Inbox worker.
// The reply comes from the disposable local model in geni-goal-fixture.rs.
import assert from 'node:assert/strict'
import { existsSync } from 'node:fs'
import { writeFile } from 'node:fs/promises'
import path from 'node:path'

export async function checkInboxUpdate({client, chat, access, source, view, root, until}) {
  const text = 'What needs review?'
  const answer = 'Review the project update.'
  const pending = async () => {
    const review = await client.call('review_host_update')
    assert.equal(review.result, 'host_update_review')
    return review.data.blockers.filter(item => item.title === 'Inbox reply')
  }
  const masters = async () => (await client.call('list')).data.map(row => [row.id, row.pid])
  const before = await masters()
  assert.equal(view.can_ask, true)
  const send = () => chat(access, {operation:'ask', revision:view.revision, text, draft:false})
  try {
    const result = await send()
    assert.equal(result.result, 'discussion')
    assert.equal(result.data.waiting, true)
    await until(() => existsSync(path.join(root, 'inbox-answering')), 'the isolated Inbox request')
    assert.deepEqual(await pending(), [{title:'Inbox reply', folder:null, terminal:null}])
    assert.deepEqual(await client.call('shutdown'), {result:'error', data:'An Inbox agent is still answering'})
    assert.equal((await chat(access)).data.waiting, true)
    assert.notEqual((await send()).result, 'discussion')
    assert.deepEqual(await masters(), before)
  } finally {
    await writeFile(path.join(root, 'inbox-release'), '', {flag:'wx'})
  }
  const saved = await until(async () => {
    const {data} = await chat(access)
    return data && !data.waiting && data
  }, 'a saved private Inbox answer')
  assert.equal(saved.notice, null)
  assert.deepEqual(saved.turns.slice(view.turns.length).map(({role, text}) => [role, text]),
    [['question', text], ['answer', answer]])
  assert(!JSON.stringify(await chat(source)).includes(answer))
  assert.deepEqual(await pending(), [])
  assert.deepEqual(await masters(), before)
  console.log('Inbox held the host update until the private answer was saved once. No agent sessions changed.')
  return saved
}
