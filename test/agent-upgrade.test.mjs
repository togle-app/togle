import assert from 'node:assert/strict'
import { test } from 'node:test'
import { randomUUID } from 'node:crypto'
import { agentUpgrade, upgradeProblem, cliVersion, newerVersion, validUpgrade, setupRequest,
  validSetupOffer, ServerAgentSetup, upgradeBusy, upgradeChanged, RunnerHub } from './.build/togle.mjs'

const restart = {agent:'codex',kind:'restart',from:'0.148.0',to:'0.178.0'}
const request = (plan = restart) => ({action:'upgrade',runner:plan.agent,id:randomUUID(),token:'r'.repeat(43),plan})

test('an older active daemon is repaired before a download and only an older selected package calls for a pin', () => {
  assert.deepEqual(agentUpgrade('codex','codex-cli 0.178.0','0.148.0','0.179.0','0.178.0'), restart)
  assert.deepEqual(agentUpgrade('codex','0.178.0','0.148.0','0.179.0','0.148.0'), {...restart,pin:true})
  assert.deepEqual(agentUpgrade('codex','0.178.0','0.178.0','0.179.0','0.178.0'),
    {agent:'codex',kind:'install',from:'0.178.0',to:'0.179.0',pin:true})
  assert.deepEqual(agentUpgrade('claude','2.1.9 (Claude Code)',undefined,'2.1.10'),
    {agent:'claude',kind:'install',from:'2.1.9',to:'2.1.10'})
  assert.equal(agentUpgrade('codex','0.178.0','0.179.0','0.179.0'), undefined)
  assert.equal(agentUpgrade('codex','0.178.0','0.148.0','0.179.0','0.200.0'), undefined)
  assert.equal(agentUpgrade('codex','0.178.0','unknown','0.179.0'), undefined)
  assert.equal(agentUpgrade('codex','0.178.0-beta.1',undefined,'0.179.0'), undefined)
  for (const v of ['0.1','0.1.3rc1','foo 1.2.3','0.1.23456789','1.2.03','0.1.2\n/path']) assert.equal(cliVersion(v),undefined)
  assert.equal(newerVersion('1.10.0','1.9.100'),true)
  assert.equal(newerVersion('1.1.1','1.1.1'),false)
})

test('only host-selected versions can be approved and a device cannot supply an executable or hidden flags', () => {
  const offer = {install:[],profiles:['codex'],upgrades:[restart]}
  assert.equal(validSetupOffer(offer),true)
  assert.equal(setupRequest(request()),true)
  for (const change of [{agent:'hermes'},{agent:'claude'},{pin:false},{kind:'run'}, {to:'0.1.0'},
    {url:'https://example.invalid'}, {file:'codex'}, {to:'0.180.0; echo'}, {from:'0.0.0-preview'}]) {
    const plan = {...restart,...change}
    assert.equal(validUpgrade(plan),false)
    assert.equal(setupRequest(request(plan)),false)
    assert.equal(validSetupOffer({...offer,upgrades:[plan]}),false)
  }
  assert.equal(validSetupOffer({...offer,upgrades:[restart,restart]}),false)
  assert.equal(setupRequest({...request(),runner:'claude'}),false)
  assert.equal(setupRequest({...request(),code:'someone-elses-code'}),false)
})

test('a clipped provider error shows one useful sentence and no request data', () => {
  const raw = '400 Bad Request {"error":{"message":"The \'gpt-6-astra\' model requires a newer version of Codex. Please upgrade to the latest app or CLI and try again.","detail":"secret"}'
  const brief = 'Codex needs an update to use gpt-6-astra.'
  assert.equal(upgradeProblem('codex',raw.slice(0,112)),brief)
  assert.equal(upgradeProblem('codex-p-'+'7'.repeat(20),raw),brief)
  assert.equal(upgradeProblem('codex',brief),brief)
  assert.equal(upgradeProblem('codex','A different API error'),undefined)
  assert.equal(upgradeProblem('claude','This version of Claude Code has expired.'),'Claude Code needs an update.')
  assert.equal(upgradeProblem('hermes',raw),undefined)
})

test('a busy host or a changed version cannot publish a staged file, and a cancelled update ends the grant', async t => {
  const seen = []
  let version = '0.178.0'
  let idle = true
  const backend = { runner:'codex', async detect() {
    return {installed:true, version:'codex-cli ' + version, command:'/already-installed',runningVersion:'0.148.0',managedVersion:version}
  }, async upgrade(plan,program,check) {
    assert.deepEqual(plan,restart)
    assert.equal(program,'/already-installed')
    check()
    seen.push('checked')
    if (!idle) throw new Error(upgradeBusy)
  }, resetProgram(){seen.push('reset')}, async close(){} }
  const hub = new RunnerHub({backends:[backend],changed(){}})
  t.after(() => hub.dispose())
  const programs = { stage: async () => assert.fail('A restart must not download') }
  await hub.upgradeAgent(restart,programs)
  assert.deepEqual(seen,['checked','reset'])
  idle = false
  await assert.rejects(hub.upgradeAgent(restart,programs), { message:upgradeBusy })
  version = '0.179.0'
  await assert.rejects(hub.upgradeAgent(restart,programs), { message:upgradeChanged })
  assert.deepEqual(seen,['checked','reset','checked'])
  const setup = new ServerAgentSetup(()=>{})
  const actions = { upgrade: async (_plan,signal,allowed) => {
    assert.equal(allowed(),true)
    setup.close('admin')
    assert.equal(allowed(),false)
    assert.equal(signal.aborted,true)
  }}
  await assert.rejects(setup.request('admin',request(),actions,()=>true))
  await assert.rejects(setup.request('admin',request(),{upgrade:async()=>{throw new Error('detail from CLI')}},()=>true),/didn’t finish/)
})
