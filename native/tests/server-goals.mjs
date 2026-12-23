// The local and remote CLIs have the same number and label. Only a reviewed
// handoff to the paired computer may write to its original master terminal.
import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import path from 'node:path'

export async function checkServerGoal({
  owner, until, permission, device, manager, session, profileName, chat, output, server, terminalInput,
  master, running, list, shells, draft, root, launchTerminalFixture, stopFixture, share,
}) {
  const local = await launchTerminalFixture(owner,share,profileName)
  assert.equal(local.session,session)
  // The default provider suffix differs on Windows and Linux. Give the
  // local session the same title too, before either version is captured.
  const {version} = (await owner.call('agent_groups')).data
  const renamed = await owner.call('change_agent_groups', {
    version, change:{kind:'title', session:local.session, name:(await master()).label},
  })
  assert.equal(renamed.result,'agent_groups')
  const localInput = async () => (await readFile(local.log,'utf8')).trimEnd().split(/\r?\n/).slice(3)
  const profile = await owner.call('save_profile',{provider:'codex',name:'Goal assistant'})
  assert.equal(profile.result,'profile')
  const chosen = await owner.call('use_geni_profile',{profile:profile.data.id})
  assert.equal(chosen.result,'geni_connection',JSON.stringify(chosen))
  const {context} = chosen.data
  const ask = command => owner.call('geni_goal',{context,command})
  const goal = async (command, expected='geni_goal') => {
    let next = command
    return until(async () => {
      const result = await ask(next)
      if (result.result==='geni_goal' && result.data.result==='checking') {
        next = {op:'resolve',ticket:result.data.ticket}
        return false
      }
      assert.equal(result.result,expected,JSON.stringify(result))
      return result.data
    },'reviewing '+command.op+' on the other computer', 22)
  }
  const read = async () => (await goal({op:'view'})).view
  const initial = await read()
  assert(initial.computers)
  assert.equal(initial.sessions.length,1)
  const localTarget = initial.sessions[0].target
  assert.equal(localTarget.host,undefined)
  const discovered = (await goal({op:'discover'})).view
  assert.equal(discovered.sessions.length,2,JSON.stringify(discovered))
  assert(!discovered.partial)
  const remote = discovered.sessions.find(item => item.target.host===device)
  assert.equal(remote.target.session,session)
  assert.match(remote.project,/Fixture VPS/)
  assert(remote.can_send,JSON.stringify(remote))
  const updates = () => goal({op:'updates'})
  const browse = target => ({op:'open',target,at:null})
  const report = await updates()
  assert.equal(report.result,'updates')
  assert.equal(report.partial,false)
  assert.equal(report.rows.length,2)
  assert.deepEqual(report.rows.find(row => !row.session.target.host)?.session.target,localTarget)
  const shared = report.rows.find(row => row.session.target.host===device)
  assert.deepEqual(shared.session.target,remote.target)
  assert.equal(shared.session.title,report.rows.find(row=>!row.session.target.host).session.title)
  assert.match(shared.session.project,/Fixture VPS/)
  assert.equal(shared.detail,'The server layout is ready for review.')
  assert(shared.updated_at > 0)
  assert(!/Private fixture|Inspect the server layout/.test(JSON.stringify(report)))
  assert(!JSON.stringify(report).includes(draft.data.text))
  assert.deepEqual(await goal(browse(remote.target)),{result:'located',target:remote.target,terminal:true})
  await goal(browse({...localTarget,host:device}),'error')
  await goal(browse({...remote.target,host:undefined}),'error')
  assert.deepEqual(await localInput(),[])
  const save = {op:'save',at:initial.at,title:'Review the server layout',sources:[remote.target]}
  const both = (await goal({...save,sources:[localTarget,remote.target]})).view
  assert.deepEqual(both.linked,[localTarget,remote.target])
  const active = (await goal({...save,at:both.at})).view
  assert.deepEqual(active.linked,[remote.target])
  const action = (op,fields={}) => ({op,at:active.at,...fields})
  const open = target => action('open',{target})
  await goal(open(localTarget),'error')
  await goal(open({...remote.target,host:undefined}),'error')
  await goal(open({...remote.target,session:shells[0].id}),'error')
  assert.deepEqual(await goal(open(remote.target)),{result:'located',target:remote.target,terminal:true})

  const plan = async () => {
    const started = await goal(action('plan'))
    assert.equal(started.result,'started')
    const ticket = started.ticket
    const answer = await until(async () => {
      const result = await goal(action('poll',{ticket}))
      if (result.result==='pending') return false
      assert.equal(result.result,'planned')
      return result
    },'a handoff proposal for the authorized VPS agent',30)
    const requests = (await readFile(path.join(root,'goal-requests.jsonl'),'utf8')).trim().split('\n')
    const input = JSON.parse(requests.at(-1))
    assert.equal(input.goal,active.title)
    assert.equal(input.sessions.length,1)
    assert.match(input.sessions[0].project,/Fixture VPS/)
    assert(!/Server private input|togle-native-reach-|--no-daemon/.test(requests.at(-1)))
    assert(!requests.at(-1).includes(device))
    return {ticket,drafts:answer.drafts}
  }
  const first = await plan()
  assert.deepEqual(first.drafts,[{target:remote.target,text:'Review the pricing page.'}])
  const text = 'Check the server layout.'
  const send = (ticket,target) => action('send',{ticket,target,text})
  await permission(manager,'terminal',false)
  await goal(browse(remote.target),'error')
  const limited = (await updates()).rows.find(row=>row.session.target.host===device).session
  assert(!limited.can_send)
  assert.deepEqual(await goal(browse(limited.target)),{result:'located',target:limited.target,terminal:false})
  await goal(open(remote.target),'error')
  const readOnly = await read()
  const allowed = readOnly.linked[0]
  assert.equal(readOnly.at,active.at)
  assert(!readOnly.sessions.find(item => item.target.host===device).can_send)
  assert.deepEqual(await goal(open(allowed)),{result:'located',target:allowed,terminal:false})
  assert.deepEqual((await plan()).drafts,[])
  await permission(manager,'terminal',true)
  const target = (await read()).linked[0]
  assert.notEqual(target.version,allowed.version)
  assert.notEqual(target.version,remote.target.version)
  await goal(send(first.ticket,remote.target),'error')
  const fresh = await plan()
  assert.deepEqual(fresh.drafts,[{target,text:'Review the pricing page.'}])
  await goal(send(fresh.ticket,localTarget),'error')
  await goal({...send(fresh.ticket,target),text:'/exit'},'error')
  assert(!(await output()).includes('Input delivered on server'))
  assert.deepEqual(await goal(send(fresh.ticket,target)),{result:'sent',target})
  await goal(send(fresh.ticket,target),'error')
  await until(async () => (await output()).includes(text),'approved input in the original server CLI')
  const transcript = await output()
  assert.equal(transcript.split(text).length-1,1)
  assert.equal(transcript.split('on your behalf').length-1,1)
  assert.equal((await master()).pid,running.pid)
  assert.deepEqual((await list()).filter(row=>row.parent===session && !row.ended).map(row=>row.pid).sort(),
    shells.map(row=>row.pid).sort())
  assert.deepEqual((await chat()).draft,draft.data)
  assert.deepEqual(await localInput(),[])
  await stopFixture(owner,local.session)
  console.log('The same session number on two hosts stayed distinct. One reviewed proposal reached the selected VPS master once. Its draft, shells and local namesake were untouched.')
  return {
    async phone(app,phoneId) {
      const {tapTab,tapLabel,tapEditor,type,seeLabel,seeSummary,seeTerminalText,capture} = app
      const grant = async (what,enabled) => {
        const changed = await owner.call('set_device_'+what,{device:phoneId,enabled})
        assert.equal(changed.result,'device_setup')
      }
      const resumed = await master()
      assert.notEqual(resumed.pid,running.pid)
      // The board follows a verified continuation, but old process actions expire.
      await goal(open(target),'error')
      const current = await read()
      const row = current.sessions.find(item=>item.target.host===device)
      assert.deepEqual(current.linked,[row.target])
      // The page names the agent below the title.
      const openLabel = 'Open session ' + row.title.replace(/ · (Claude Code|Codex|Hermes)$/, '')
      const original = (await list()).map(item=>[item.id,item.pid])
      await grant('chat',true)
      await grant('terminal',true)
      await grant('geni',true)
      const shell = async () => {
        await tapLabel('Terminal 3')
        await until(() => seeLabel('Close terminal') && !seeTerminalText('Original thread resumed'),
          'the independently selected server shell',16)
      }
      try {
        await shell()
        await tapTab('Ask Geni')
        await until(() => seeSummary(active.title) && seeLabel('1 session'), 'the shared goal after a VPS continuation',36)
        await tapLabel('1 session')
        await until(() => seeLabel('Linked sessions') && seeLabel(openLabel), 'the exact server item in linked sessions',22)
        assert(!seeSummary(draft.data.text))
        capture('android-native-server-links.png')
        await tapLabel(openLabel)
        await until(() => seeTerminalText('Original thread resumed') && seeLabel('Terminal 3') && !seeLabel('Close terminal'),
          'the original VPS master instead of its previously selected shell',30)
        await shell()
        await tapTab('Ask Geni')
        await until(() => seeLabel('Ask Geni a question'), 'the approved manager composer',30)
        await tapEditor('Ask Geni a question')
        type('/updates')
        await until(() => seeLabel('/updates'), 'the local updates command')
        await tapLabel('Send to Geni')
        await until(() => seeLabel('Latest updates') && seeLabel(openLabel) && seeLabel('Recent · 1'),
          'the VPS master in updates without two ordinary terminals',32)
        assert(!seeSummary(draft.data.text))
        capture('android-native-server-updates.png')
        await tapLabel(openLabel)
        await until(() => seeTerminalText('Original thread resumed') && seeLabel('Terminal 3') && !seeLabel('Close terminal'),
          'the same VPS master from Latest updates over the previously selected shell',32)
        assert.deepEqual((await list()).map(item=>[item.id,item.pid]),original)
        await shell()
        await terminalInput(server,session,'question')
        await until(async () => (await master()).waiting,'a decision on the original VPS agent')
        await tapTab('Ask Geni')
        await until(() => seeLabel('Review blocker') && seeSummary('needs a decision'), 'the remote decision on the shared goal',24)
        capture('android-native-server-blocker.png')
        await tapLabel('Review blocker')
        await until(() => seeTerminalText('Fixture VPS decision') && seeLabel('Terminal 2') && !seeLabel('Close terminal'),
          'the master still waiting for the person to answer',32)
        capture('android-native-server-reopen.png')
        assert((await master()).waiting,'Opening the blocker cannot answer it')
        await terminalInput(server,session,'later')
        await until(() => seeTerminalText('Server question deferred'), 'the human answer on the same VPS terminal')
        await tapTab('Ask Geni')
        await until(() => seeSummary(active.title), 'the goal on return to Ask Geni',24)
        await permission(phoneId,'chat',false)
        await until(() => !seeSummary(active.title) && seeLabel('Refresh goal'), 'the mixed goal hidden after direct access is revoked',26)
        assert(!seeLabel('Edit goal') && !seeLabel('Plan next steps') && !seeLabel('1 session'))
        assert.equal((await read()).title,active.title)
        capture('android-native-server-goal-revoked.png')
        await permission(phoneId,'chat',true)
        await permission(phoneId,'terminal',true)
        await tapLabel('Refresh goal')
        await until(() => seeSummary(active.title) && seeLabel('1 session'), 'fresh permission on both computers',32)
        await tapLabel('1 session')
        await until(() => seeLabel(openLabel),'reopened list of sessions')
        await tapLabel(openLabel)
        await until(() => seeLabel('Terminal 3') && seeLabel('Paste'), 'the newly authorized VPS master',32)
        assert.deepEqual((await list()).map(item=>[item.id,item.pid]),original)
        assert.deepEqual((await chat()).draft,draft.data)
        console.log('The phone followed the verified VPS continuation, reopened its master over a selected shell and left the decision to the person. Losing direct Chat access hid the goal.')
      } catch (error) {
        capture('android-native-server-goal-missed.png')
        throw error
      } finally {
        await grant('geni',false)
        await grant('chat',false)
      }
    },
    async clear() {
      await permission(manager,'chat',false)
      const revoked = await updates()
      assert(revoked.partial && !revoked.rows.some(row=>row.session.target.host===device))
      await goal(browse(remote.target),'error')
      const hidden = await read()
      assert(hidden.partial && hidden.missing===1 && hidden.linked.length===0)
      await permission(manager,'chat',true)
      const restored = await read()
      assert.equal(restored.missing,1,'The old goal cannot attach itself to a replacement Chat grant')
      assert.equal((await goal(action('clear'))).view.title,null)
    },
  }
}
