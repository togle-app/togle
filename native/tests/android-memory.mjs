// Use the fixture profile and its local, disposable agent. Inspect the
// second client's saved state after every significant tap.
import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import path from 'node:path'

export async function testAndroidMemory({local, root, context, ask, openShortcut, tapEditor, tapLabel, type, until,
  seeLabel, seeSummary, capture, reloadState, end}) {
  const memory = async (command = {op:'open'}) => {
    const result = await local.call('geni_memory',{context,command})
    assert.equal(result.result,'geni_memory')
    return result.data
  }
  const live = async () => (await local.call('list')).data.map(({id,pid}) => [id,pid])
  const before = await live()
  const saved = 'Show blockers first.'
  const label = 'What should Geni remember?'
  assert.deepEqual((await memory()).notes,[])
  await openShortcut('/settings, Assistant settings')
  await tapLabel('What Geni remembers')
  await until(() => seeLabel('Pause learning') && seeLabel('Teach Geni'), 'the memory panel', 20)
  capture('android-native-geni-memory.png')
  await tapLabel('Teach Geni')
  await tapLabel('Everywhere')
  await tapEditor(label)
  type('Show%sblockers%sfirst.')
  await until(() => seeSummary(saved) && reloadState().includes('TogleDevIssue=geni'), 'the unsaved preference')
  assert.deepEqual((await memory()).notes,[])
  capture('android-native-geni-teach.png')
  await tapLabel('Save preference')
  const first = await until(async () => {
    const current = await memory()
    return current.notes.length === 1 && current
  }, 'a preference shared with desktop')
  assert.equal(first.notes[0].area,'all')
  assert.equal(first.notes[0].text,saved)
  await tapLabel('Edit')
  await tapEditor(label)
  end()
  type('%sReview%srisks.')
  await until(() => seeSummary('Review risks.'), 'the phone edit')
  const newer = await memory({op:'preference',at:first.at,id:first.notes[0].id,text:'List milestones.',area:'agents'})
  await tapLabel('Save preference')
  await until(() => seeLabel('Refresh memory') && seeSummary('Review risks.'), 'the rejected stale preference', 15)
  assert.deepEqual(await memory(),newer)
  await tapLabel('Refresh memory')
  await until(() => seeLabel('Keep my edit') && seeLabel('List milestones.'), 'two versions for review', 15)
  assert.match(reloadState(),/TogleDevReload=busy/)
  capture('android-native-geni-memory-review.png')
  await tapLabel('Keep my edit')
  await until(() => !seeLabel('Keep my edit') && seeLabel('Save preference') && seeSummary('Review risks.'), 'the retained phone edit')
  assert.deepEqual(await memory(),newer)
  await tapLabel('Save preference')
  const edited = await until(async () => {
    const current = await memory()
    return current.at !== newer.at && current
  }, 'the reviewed phone edit')
  assert.equal(edited.notes[0].id,first.notes[0].id)
  assert.equal(edited.notes[0].text,saved + ' Review risks.')
  await tapLabel('Pause learning')
  await until(async () => !(await memory()).enabled, 'paused learning')
  await tapLabel('Reset memory')
  await tapLabel('Keep')
  await until(() => seeLabel('Reset memory'), 'the canceled reset')
  assert.deepEqual((await memory()).notes,edited.notes)
  await tapLabel('Reset memory')
  await tapLabel('Forget all')
  await until(async () => !(await memory()).notes.length && seeLabel('Teach Geni'), 'the confirmed reset')
  assert.equal((await memory()).enabled,false)
  await tapLabel('Resume learning')
  await until(async () => (await memory()).enabled && seeLabel('Back'), 'resumed learning')
  await tapLabel('Back')
  await tapLabel('Back to Ask Geni')
  await ask('/remember')
  await tapEditor(label)
  type('Only%sa%sdraft')
  await tapLabel('Back to memory')
  await tapLabel('Keep editing')
  await until(() => seeSummary('Only a draft') && seeLabel('Save preference'), 'the retained private draft')
  await tapLabel('Back to memory')
  await tapLabel('Discard draft')
  await tapLabel('Back')
  await ask('/memory')
  await until(() => seeLabel('Teach Geni'), 'the empty preferences from /memory')
  await tapLabel('Back')
  await until(() => seeLabel('Ask Geni a question') && reloadState().includes('TogleDevReload=ready'), 'the cleared editor no longer blocks Dev')
  assert.deepEqual((await memory()).notes,[])
  assert.deepEqual(await live(),before)
  await assert.rejects(readFile(path.join(root,'goal-models.jsonl')), {code:'ENOENT'})
  console.log('LDPlayer and desktop shared a preference. The phone reviewed a concurrent edit, paused, canceled and confirmed reset, and discarded a local draft without a model request or agent restart.')
}
