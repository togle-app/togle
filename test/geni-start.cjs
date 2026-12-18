// Render the real setup flow with an isolated host and the offline Accounts fixture.
const assert = require('node:assert/strict')
const { ipcMain } = require('electron')

module.exports = async function testGeniSetup({ T, agent, open }) {
  for (const method of ['chatgpt','key']) {
    const plan = method === 'chatgpt'
    const ai = { identity:'fixture', connection:{ name:plan ? 'ChatGPT' : 'Claude', available:false, tools:true, windows:[] },
      provider:{ id:'setup', supportsTools:true, stream:async () => { throw new Error('Unexpected model call') } } }
    const workspace = { workers: async () => [], sessions: async () => [], host: () => 'Desktop',
      reset() {}, releaseExpired() {}, refreshUsage:async () => {}, refreshLogins:async () => {} }
    const host = new T.GeniHost({ workspace, ai: () => ai, phones: () => [], currentCall: () => undefined, live: () => undefined, changed() {}, stream() {},
      calendar:{ load:async () => {}, status:() => [], dispose() {} }, todo:{ list:async () => [] },
      storage:{ read:async () => null, write:async () => {} } })
    await host.start(false)
    ipcMain.handle('test:geni', (_event, query) => host.query(query))
    let ui
    try {
      ui = await open(T, agent, 'geni', plan ? 490 : 1288, 775)
      const query = expr => ui.evaluate(expr)
      const click = label => ui.click('.g-panel button, .g-trigger, #settings-accounts button, .ai-key-form button',label)
      const waitText = text => ui.wait('document.body.innerText.includes('+JSON.stringify(text)+')')
      const originalTab = () => query("document.querySelector('.workspace-nav [aria-current=page]').getAttribute('aria-label')")
      const focusAccount = () => ui.wait("document.activeElement?.classList.contains('continue-chatgpt')")
      const ready = () => ui.wait("document.activeElement?.matches('.g-composer textarea')")
      const starter = () => ui.wait("document.querySelector('.g-start button')?.textContent.trim()==='Set up AI'")
      assert.equal(await originalTab(),'Tasks')
      if (plan) {
        await ui.click('.workspace-nav button','Agents')
        await query("window.togleUITest.slow('apiConnections',450);window.togleUITest.failNext('subscriptionAccounts')")
      }
      await click('Ask Geni')
      if (plan) {
        await waitText('Checking your AI connections')
        assert.equal(await query("!!document.querySelector('.g-start button')"),false)
        await waitText('I couldn’t check your AI connections')
        await query("window.togleUITest.slow('apiConnections',0)")
        await click('Try again')
      }
      await starter()
      assert.equal(await query("!!document.querySelector('.g-composer, #geni-skills')"),false)
      assert.equal(await query("document.activeElement===document.querySelector('.g-start button')"),true)
      await ui.capture('geni-setup-'+method)
      await click('Set up AI')
      await focusAccount()
      assert.equal(await originalTab(),'Settings')
      await waitText('Use a key')
      await ui.fitsWidth()
      await ui.capture('geni-accounts-'+method)
      if (plan) {
        await click('Cancel setup')
        await starter()
        assert.equal(await originalTab(),'Agents')
        assert.deepEqual(await ui.calls('signInAccount'),[])
        await click('Set up AI')
        await focusAccount()
        await query("window.togleUITest.failNext('signInAccount')")
        await click('Sign in with ChatGPT')
        await waitText('It did not answer.')
        await waitText('Use a key')
        assert.equal(await originalTab(),'Settings')
        await click('Sign in with ChatGPT')
        await ui.wait("window.togleUITest.calls().some(c=>c.name==='signInAccount')")
      } else {
        await click('Use a key')
        await ui.wait("!!document.querySelector('form.ai-key-form')")
        await ui.fill('.ai-key-form input[aria-label=Key]', 'fictional-setup-key')
        await click('Use this key')
        await ui.wait("!document.querySelector('form.ai-key-form')")
        assert.equal((await ui.calls('addApiConnection')).length,1)
        assert.deepEqual(await ui.calls('signInAccount'),[])
      }
      ai.connection.available = true
      await ui.emit('onGeniChanged')
      await ready()
      await waitText('What would you like help with first?')
      assert.equal(await originalTab(),plan ? 'Agents' : 'Tasks')
      await ui.fitsWidth()
      await ui.capture('geni-connected-'+method)
      if (plan) {
        const draft = 'Unsent question before expiry'
        await ui.fill('.g-composer textarea',draft)
        ai.connection = { ...ai.connection,available:false,expired:true }
        await ui.emit('onGeniChanged')
        await waitText('Reconnect ChatGPT')
        assert.equal(await query("!!document.querySelector('.g-composer')"),false)
        ai.connection = { ...ai.connection,available:true,expired:false }
        await ui.emit('onGeniChanged')
        await ready()
        assert.equal(await query("document.querySelector('.g-composer textarea').value"),draft)
      }
      assert.deepEqual((await ui.calls('geni')).filter(([q])=>['ask','change','start'].includes(q.op)),[])
      const send = async words => {
        await ui.fill('.g-composer textarea',words)
        await click('Send to Geni')
        await ui.wait("!!document.querySelector('.g-quick-replies')")
      }
      if (plan) {
        await send('Check my email')
        await waitText('I need a CLI profile')
        await ui.fitsWidth()
        await ui.capture('geni-no-profile')
        await click('I don’t have one')
        await waitText('install a CLI')
        assert.equal(await query("document.querySelectorAll('.g-quick-replies button').length"),2)
        assert.deepEqual((await ui.calls('geni')).filter(([q])=>q.op==='change'),[])
      } else {
        const work = {id:'local/codex',device:'local',runner:'codex',host:'Desktop',name:'Codex · Work',profile:'Work',
          scope:'work',windows:[],online:true,start:true,busy:0,measuredAt:Date.now(),login:{state:'verified',tag:'work'}}
        workspace.workers = async () => [work,{...work,id:'remote/claude',runner:'claude',host:'Mac',device:'remote',
          name:'Claude · Personal',profile:'Personal',scope:'personal',login:{state:'verified',tag:'personal'}}]
        await send('Set up a Jira agent')
        await waitText('Which profile')
        await ui.capture('geni-choose-profile')
        await click('Personal')
        await waitText('Atlassian')
        await ui.capture('geni-profile-guide')
        await click('Cancel')
        await waitText('I stopped here')
        assert.equal(await query("!!document.querySelector('.g-quick-replies')"),false)
      }
      assert.deepEqual((await host.query({op:'snapshot'})).data.team,[])
      assert.deepEqual(ui.errors,[])
    } catch (error) {
      if (ui) {
        await ui.capture('geni-setup-error')
        console.error(await ui.evaluate('document.body.innerText.slice(-920)'), ui.errors)
      }
      throw error
    } finally {
      ui?.window.destroy()
      ipcMain.removeHandler('test:geni')
      await host.dispose()
    }
  }
  console.log('Geni setup, ChatGPT and key paths, cancellation, recovery and drafts passed')
}
