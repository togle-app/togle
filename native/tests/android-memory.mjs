// Preferences belong to the computer that answers. The phone says so and
// changes none of them. Use the fixture profile and its disposable agent.
import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import path from 'node:path'

export async function testAndroidMemory({local, root, context, nativeComputer, ask, openShortcut, tapLabel, until,
  seeLabel, seeSummary, seeComposer, capture, reloadState}) {
  const memory = async (command = {op:'open'}) => {
    const result = await local.call('geni_memory',{context,command})
    assert.equal(result.result,'geni_memory')
    return result.data
  }
  const live = async () => (await local.call('list')).data.map(({id,pid}) => [id,pid])
  const before = await live()
  assert.deepEqual((await memory()).notes,[])
  const mine = 'Show blockers first.'
  const saved = await memory({op:'preference',at:(await memory()).at,id:null,text:mine,area:'all'})
  assert.equal(saved.notes[0].text,mine)
  const managed = 'Use the managing computer'
  for (const command of ['/remember Keep it short','/remember','/memory']) {
    await ask(command)
    await until(() => seeLabel(managed) && seeSummary('Manage sign-ins, saved preferences and skills on ' + nativeComputer + '.'),
      command + ' names the computer that keeps preferences', 15)
    assert(!seeSummary(mine), 'The phone shows no saved preference')
    if (command === '/memory') capture('android-native-geni-memory.png')
    await tapLabel('Close dialog')
    await until(() => seeComposer() && !seeLabel(managed), 'the conversation again', 12)
    assert.deepEqual(await memory(),saved)
  }
  // The page about Geni names the computer that keeps its settings, and offers
  // no name, memory or skills to change here.
  await openShortcut('/settings')
  await until(() => seeSummary('Geni runs on ' + nativeComputer + '. Manage its settings there.') && seeLabel('Device access'),
    'the page about Geni on the phone', 20)
  assert(!seeSummary('Assistant name') && !seeSummary('Remember preferences') && !seeSummary(mine))
  await tapLabel('Close dialog')
  await until(() => seeComposer() && reloadState().includes('TogleDevReload=ready'), 'nothing unsaved blocks Dev')
  assert.deepEqual(await memory(),saved)
  assert.deepEqual(await live(),before)
  await assert.rejects(readFile(path.join(root,'goal-models.jsonl')), {code:'ENOENT'})
  console.log('LDPlayer named the computer that keeps preferences for /remember and /memory. The saved preference stayed as it was, without a model request or agent restart.')
}
