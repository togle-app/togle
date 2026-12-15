/** The built renderer against the real manager and isolated API, without
 * desktop capture, credentials, calendar sign-in or a live model. */
const assert = require('node:assert/strict')
const { ipcMain, nativeImage, nativeTheme } = require('electron')
const { randomBytes } = require('node:crypto')

const key = () => randomBytes(16).toString('hex')
const session = (id, title, agent, line, host = 'Studio PC') => ({
  id, key: id, version: key(), title, agent, host, runner: id.split(':')[0], device: host === 'Studio PC' ? 'local' : host,
  state: 'working', at: Date.now() - 63000, line, requests: [], online: true, files: true,
  read: true, send: true, stop: true, status: 'Working', project: 'Website', yolo: { enabled: false, change: true }
})
const windows = (provider, usedPercent) => [{ provider, label: 'Weekly', usedPercent, resetsAt: Date.now() + 129600000 }]

module.exports = async function testGeni({ T, agent, open, confirmNotes }) {
  let ui, live
  const comparing = Promise.withResolvers()
  const prompt = 'Get updates from Codex and tell me what to do next.'
  const calls = [], changes = [], images = [], clips = [], chunks = []
  const sessions = [
    session('codex:t1', 'Add the status column', 'Codex', 'The migration is ready for review.'),
    session('claude:s2', 'Rebuild the pricing page', 'Claude Code', 'The two plans are ready. Checking layout.'),
    session('codex:r2', 'Check the release notes', 'Codex', 'Two changes need release notes.', 'Office Mac')
  ]
  sessions[0] = { ...sessions[0], state: 'waiting', status: 'Waiting', requests: [{ kind: 'command', text: 'npm run migrate',
    id: 'r1', folder: 'C:\\work\\api-server', canDecide: true, canRefuse: true }] }
  const workers = sessions.map((s, i) => ({
    id: s.device + '/' + s.runner, runner: s.runner, host: s.host, device: s.device, name: s.agent, online: true, start: true,
    folder: i < 2 ? 'C:\\work\\website' : 'work', windows: windows(s.agent, [42, 24, 94][i]), account: ['Geni', 'Personal', 'Office plan'][i],
    auto: i < 2, mailbox: i === 2, busy: i === 0 ? 0 : 1, measuredAt: Date.now(), scope: key(), project: 'Website'
  }))
  const workspace = {
    host: () => 'Studio PC', sessions: async () => sessions, workers: async () => workers,
    reset() {}, releaseExpired() {}, refreshUsage: async () => {}, refreshLogins: async () => {},
    evidence: async s => ({ id: s.id, version: s.version, text: s.line, kind: 'agent', at: s.at }),
    thread: async s => ({ rows: [{ kind: 'agent', text: s.line, at: s.at }] }),
    decide: async (d, _, check) => { check(); changes.push(d); return 'Sent.' }
  }
  const provider = { id: 'ui', supportsTools: true, stream: async (input, options) => {
    calls.push(input)
    if (input.user.includes(prompt)) {
      options.onModel('actual-model')
      await comparing.promise
      options.onDelta('Confirm the migration target on Studio PC. Release notes can wait.')
    } else if (!live && input.user.includes('this meeting recording')) {
      const { items } = JSON.parse(await input.tools.find(t => t.name === 'call_recordings').run({}))
      assert.equal(items.length, 1)
      const action = input.user.includes('Delete this') ? 'call_deleteRecording' : 'call_playRecording'
      await input.tools.find(t => t.name === action).run({ recording: items[0].recording })
      options.onDelta('Check the date and duration.')
    } else if (!live && input.user.includes('ongoing permission')) {
      await input.tools.find(t => t.name === 'session_allowAlways').run({ id: 'S1', request: 'Q1' })
      options.onDelta('Review the request in the original session.')
    } else if (!live && input.user.includes('Claude queue')) {
      await input.tools.find(t => t.name === 'queue_takeBack').run({ id: 'claude:s2' })
      options.onDelta('You can return the messages to Chat.')
    } else if (!live && input.user.includes('Tell Codex')) {
      await input.tools.find(t => t.name === 'session_send').run({ id: 'S1', text: 'Check the migration on staging.' })
      options.onDelta('Review this message for Codex.')
    } else options.onDelta(live ? 'We can ship once the migration is verified on staging.' :
      'Decide whether to deploy the database migration before the pricing page.')
    options.onUsage({ input: 120, cached: 60, output: 18 })
  } }
  const ai = { identity: 'fixture', connection: { name: 'ChatGPT', model: 'gpt-test', available: true, tools: true, windows: windows('ChatGPT', 42),
    routes: { quick: { name: 'ChatGPT', model: 'reply-test', available: true, windows: [] } } }, provider }
  const send = (name, arg) => { if (ui?.window && !ui.window.isDestroyed()) ui.window.webContents.send(name, arg) }
  let temporary
  const disk = new Map(), setups = [], profiles = []
  const host = new T.GeniSpaces({
    saved: null, write() {}, background: false, provider: () => ai,
    sources: () => [{ id: 'work', name: 'ChatGPT', available: true }], defaultSource: () => 'work',
    currentCall: () => live?.call, changed: () => send('test:geni-refresh'),
    create(link) {
      let members
      const selected = { ...workspace, restrict(items) { members = items },
        sessions: async () => sessions.filter(s => !members || members.some(m => m.id === s.device+'/'+s.runner)),
        workers: async (_sessions,_policies,all) => workers.filter(w => all || !members || members.some(m => m.id === w.id))
      }
      return { workspace: selected, host: new T.GeniHost({
        workspace: selected, profiles: { list: profiles }, ai: link.ai, focused: link.focused, isolated: !!link.get(), storage: {
          read: async () => structuredClone(disk.get(link.namespace) ?? null),
          write: async data => { disk.set(link.namespace, structuredClone(data)) }
        },
        phones: () => [{ id: 'phone', name: 'Pixel', eligible: true }],
        calendar: { load: async () => {}, status: () => ['google', 'outlook'].map(id => ({ id, connected: false, configured: false })), dispose() {} },
        changed: () => send('test:geni-refresh'), stream: (id, text) => send('test:geni-stream', { id, text }),
        currentCall: () => live?.call, live: () => live,
        readNative: async op => op === 'call.recordings' ? clips : undefined,
        savedMeeting: async call => temporary?.call === call ? temporary : ({ call, transcript: [], sources: [], notes: 'Review the migration before shipping' }), todo: { list: async () => [] }
      }) }
    }
  })
  await host.start()
  const preview = nativeImage.createFromBitmap(Buffer.alloc(240 * 135 * 4, 0xB0), { width: 240, height: 135 }).toDataURL()
  const screens = ['Display 1', 'Studio Display'].map((name, i) => ({ name, id: String(i + 1), width: 1440, height: 900, preview }))
  ipcMain.handle('test:geni-call', (_, active, meeting, current, remember) => {
    temporary = !active && !remember ? {call: current.key, transcript: current.transcript, sources: []} : undefined
    live = active ? { call: current.key, transcript: current.transcript, sources: [] } : undefined
    return active ? host.meetingStarted(meeting, current.key) : host.meetingEnded(current.key)
  })
  ipcMain.handle('test:geni', (_, query, current) => {
    live = current.session?.status === 'live' ? { call: current.key, transcript: current.transcript, sources: [] } : undefined
    if (query.request?.change?.op === 'meeting-setup') setups.push(query.request.change)
    return host.query(query)
  })
  ipcMain.handle('test:geni-media', (_, request) => {
    if (request.op === 'screens') return { screens }
    if (request.op === 'monitor') return { monitor: screens.find(s => s.id === request.screen) }
    if (request.op === 'picture') return { picture: { preview, id: key(), screen: 'Studio Display', at: Date.now() } }
    if (request.op === 'send') { images.push(request); return { message: 'Screenshot sent' } }
    if (request.op === 'record') return { recording: key() }
    if (request.op === 'append') chunks.push(Buffer.from(request.data))
    if (request.op === 'audio') return { audio: Buffer.concat(chunks) }
    if (request.op === 'stop') clips.push({ id: request.id, at: Date.now(), title: 'Meeting', duration: 2000, call: live?.call })
    if (request.op === 'clips') return { clips: clips.filter(clip => !request.call || clip.call === request.call) }
    if (request.op === 'delete') clips.splice(0)
    return {}
  })
  const checkLayout = async name => {
    await ui.fitsWidth()
    const overflow = await ui.evaluate(`[...document.querySelectorAll('.g-status-line, .g-scroll, .g-page, .g-head, .g-composer, .g-dialog, .g-live-tools, .g-plan')]
        .filter(el => el.clientWidth && el.scrollWidth > el.clientWidth + 1).map(el=>[el.className, el.clientWidth, el.scrollWidth])`)
    await ui.capture('geni-' + name)
    assert.deepEqual(overflow, [], name)
    assert.deepEqual(ui.errors, [])
  }

  try {
    nativeTheme.themeSource = 'dark'
    ui = await open(T, agent, 'geni', 1050, 836)
    const click = label => ui.click('.g-panel button, .g-trigger, .g-live-tools button, .g-dialog button', label)
    const text = label => ui.wait('document.querySelector(".g-panel").innerText.includes(' + JSON.stringify(label) + ')')
    const fill = words => ui.fill('.g-composer textarea', words)
    const ask = async words => { await fill(words); await click('Send to Geni') }
    await ui.click('.workspace-nav button', 'Agents')
    assert.equal(await ui.evaluate("!!document.querySelector('.g-panel')"), false, 'manual control starts without mounting Geni')
    await click('Ask Geni')
    await text('working')
    assert.equal(await ui.evaluate("document.querySelectorAll('.g-trigger').length"), 0, 'one Geni surface at a time')
    await text('Studio PC · gpt-test')
    await checkLayout('home')
    const motion = () => ui.evaluate(`Array.from(document.querySelector('.g-head .g-mark').getAnimations({subtree:true}))
      .map(a=>[a.effect.getTiming().duration, a.effect.getTiming().direction]).sort((a,b)=>a[0]-b[0])`)
    const reduced = await ui.evaluate('matchMedia("(prefers-reduced-motion: reduce)").matches')
    assert.deepEqual(await motion(), reduced ? [] : [[3000, 'normal'], [4500, 'normal'], [7200, 'reverse'], [9000, 'normal']])
    assert.equal(await ui.evaluate(`document.querySelector('.g-head').nextElementSibling.matches('.g-modes') &&
      document.querySelector('.g-status-line').closest('.g-scroll') !== null`), true, 'modes stay at the top, idle activity follows the feed')
    ui.window.setContentSize(1290, 860)
    await ui.paint()
    assert.equal(await ui.evaluate('getComputedStyle(document.querySelector(".g-panel")).position'), 'relative')
    await checkLayout('desktop')
    ui.window.setContentSize(1050, 836)
    await ui.paint()
    await click('Review delegation')
    await text('Select the sessions to check.')
    assert.equal(await ui.evaluate('document.querySelector(".g-page select").value'), workers[1].id)
    await checkLayout('suggested-delegation')
    await click('Back')
    await click('Activity')
    await text('Right now')
    await text('ChatGPT · reply-test')
    await checkLayout('activity')
    await click('Back')
    await click('Geni settings')
    await ui.fill('#g-name', 'Mira')
    await click('Save name')
    await text('Ask Mira')
    await click('Geni settings')
    await click('Close Mira')
    await click('Ask Mira')
    await fill('Who are you?')
    await click('Send to Mira')
    await text('I’m Mira, your personal assistant')
    await text('Local · No AI call')
    await checkLayout('identity')
    await click('Geni settings')
    await ui.fill('#g-name', 'Geni')
    await click('Save name')
    await text('Ask Geni')
    await click('Geni settings')
    await ask('/remember Lead with blockers')
    await text('Teach Geni')
    await checkLayout('teach')
    await click('Save preference')
    await ask('/memory')
    await text('Lead with blockers')
    await checkLayout('memory')
    await click('Learn my habits')
    await ui.wait(`document.querySelector('[aria-label="Learn my habits"]')?.getAttribute("aria-checked") === "false"`)
    await click('Learn my habits')
    await click('Forget')
    await ui.wait('!document.querySelector(".g-panel").innerText.includes("Lead with blockers")')
    await click('Back')
    await fill('Check the release when ready')
    await click('Close Geni')
    await ui.wait("document.querySelector('.g-panel').hidden")
    await click('Ask Geni')
    await ui.wait("!document.querySelector('.g-panel').hidden")
    assert.equal(await ui.evaluate("document.querySelector('.g-composer textarea').value"), 'Check the release when ready')
    await fill('')
    await click('Get updates')
    await text('Latest updates')
    await text('Needs a decision')
    assert.equal(await ui.evaluate("document.querySelector('.g-thread')"), null, 'read-only updates stay separate from chat')
    await text('The migration is ready')
    assert.equal(changes.length, 0)
    assert.equal(calls.length, 0)
    await checkLayout('updates')
    sessions[2] = { ...sessions[2], line: 'A new result appeared on the Mac.', version: key() }
    host.notice()
    await text('A new result appeared on the Mac.')
    assert.equal(calls.length + changes.length, 0, 'no AI call or message on a live progress update')
    try {
      await ask(prompt)
      await text('Comparing agent progress')
      await text('actual-model')
      await checkLayout('comparing')
    } finally {
      comparing.resolve()
    }
    await text('Confirm the migration target')
    assert.equal(calls.length, 1)
    assert.match(calls[0].user, /new result appeared/)
    assert.equal(changes.length, 0)
    await ui.wait('document.querySelector(".g-thread .g-message:last-child")?.innerText.includes("actual-model")')
    await checkLayout('analysis')
    await ask('Tell Codex to check the migration')
    await text('Review message')
    assert.equal(changes.length, 0)
    await click('Review message')
    await text('Send message')
    await checkLayout('review')
    await click('Send message')
    await ui.wait('!!document.querySelector(".g-composer")')
    assert.equal(changes[0].text, 'Check the migration on staging.')
    await click('Usage')
    await text('Office plan')
    await checkLayout('usage')
    await click('20%')
    await click('Back')
    await click('Delegate')
    await text('Automatic')
    await checkLayout('delegate')
    await click('Back')
    await click('Geni settings')
    await text('Phone access')
    assert.equal(await ui.evaluate('document.querySelector("[aria-label=\\"Geni settings\\"]").getAttribute("aria-pressed")'), 'true')
    await checkLayout('settings')
    assert.equal(await ui.evaluate("document.querySelectorAll('.g-modes button').length"), 2)
    await click('Geni settings')
    await click('Pause Geni')
    await text('Geni is paused')
    await checkLayout('paused')
    assert.deepEqual(await motion(), [])
    assert.equal(await ui.evaluate(`!!document.querySelector('.g-pause-mark') && !document.querySelector('.g-composer, .g-modes')`), true)
    await click('Continue in Togle')
    await ui.wait("document.querySelector('.g-panel').hidden")
    await click('Ask Geni')
    await text('Geni is paused')
    assert.equal(await ui.evaluate('document.querySelectorAll(\'.g-panel button[aria-label="Resume Geni"]\').length'), 1)
    await click('Activity')
    await text('ChatGPT · reply-test')
    await click('Back')
    await click('Resume Geni')
    await text('working')
    await fill('/')
    await text('/updates')
    await checkLayout('skills')
    await ask('/create My review')
    await text('Create a skill')
    await ui.fill('.g-page textarea', 'Get updates from {input}')
    await click('Save skill')
    await ask('/my-review Claude')
    await text('The two plans')
    assert.equal(changes.length, 1)
    await click('Meeting help')
    await text('Upcoming')
    await checkLayout('meeting-home')
    await click('Schedule meeting')
    await text('Schedule meeting')
    await ui.fill('.g-page input:not([type])', 'Release planning')
    await checkLayout('schedule')
    await click('Schedule meeting')
    await text('Agents & sessions')
    await ui.evaluate("document.querySelector('.g-page .g-row').click()")
    await text('selected')
    await ui.evaluate("document.querySelector('.g-session-row').click()")
    await click('Use 1 session')
    await text('Draft agenda')
    await click('All meetings')
    await text('1 linked session')
    await checkLayout('upcoming')
    await click('Prepare meeting')
    await text('Agents & sessions')
    await click('Message an agent')
    await ui.wait("!!document.querySelector('.g-panel textarea[aria-label=\"Message\"]')")
    await click('Back')
    assert.equal(changes.length, 1, 'opening a blank agent draft did not send it')
    await click('Draft agenda')
    await text('Decide whether')
    await checkLayout('prep')
    await click('Start meeting')
    await ui.wait('!!document.querySelector(".meeting-consent")')
    await click('Studio Display')
    await click('Suggest reply')
    await checkLayout('consent')
    await confirmNotes(ui)
    await ui.wait("!!document.querySelector('.live-call')")
    await ui.wait('document.querySelector(".g-live-tools")?.innerText.includes("Studio Display")')
    const turn = { id: 'one', speaker: 'them', text: 'Are we ready to ship?', at: Date.now() }
    await ui.emit('onTranscript', turn)
    await ui.wait("document.querySelector('.g-reply textarea')?.value.startsWith('We can ship')")
    await text('Listening for questions')
    await text('Private · reply-test')
    assert.equal(await ui.evaluate("document.querySelectorAll('.g-reply').length"), 1)
    assert.equal(await ui.evaluate("document.querySelectorAll('.g-composer').length"), 1)
    await checkLayout('live')
    ui.window.setContentSize(418, 468)
    await ui.paint()
    await ui.evaluate("document.querySelector('.g-scroll').scrollTo(0, 9999)")
    await checkLayout('small-live')
    assert.equal(await ui.evaluate("document.querySelector('.g-reply').getBoundingClientRect().bottom <= document.querySelector('.g-scroll').getBoundingClientRect().top + 1"), true)
    ui.window.setContentSize(1050, 836)
    await ui.paint()
    await ui.fill('.g-reply textarea', 'Let me check.')
    await ui.emit('onTranscript', { ...turn, id: 'two', text: 'When do we go live?', at: Date.now() })
    await text('Next suggestion')
    assert.equal(await ui.evaluate("document.querySelector('.g-reply textarea').value"), 'Let me check.')
    await click('Next suggestion')
    await click('Screenshot')
    await click('Full screen')
    await text('Suggested reply')
    await ui.wait("!!document.querySelector('.g-picture')")
    assert.equal(images.length, 0)
    await click('Attach to question')
    await ui.wait("!!document.querySelector('.g-attached')")
    await ask('What is on this display?')
    await ui.wait("!document.querySelector('.g-attached')")
    assert.equal(images.length, 0)
    await click('Record audio')
    await click('Everyone agreed · Record')
    await ui.wait("!!document.querySelector('[aria-label=\"Stop recording\"]')")
    await ui.wait("window.togleUITest.calls().some(c=>c.name==='meetingMedia'&&c.args[0].op==='append')")
    await click('Stop recording')
    await ui.wait("window.togleUITest.calls().some(c=>c.name==='meetingMedia'&&c.args[0].op==='stop')")
    assert.equal(setups.at(-1).screen, '2')
    assert.equal(setups.at(-1).replies, true)
    await click('Suggest reply')
    await ui.wait("document.querySelector('.g-live-tools button:last-child').getAttribute('aria-pressed') === 'false'")
    assert.equal(setups.at(-1).replies, false)
    assert.equal(setups.at(-1).screen, '2')
    await ui.click('.live-head button', 'Stop')
    await ui.wait("!document.querySelector('.live-call')")
    await text('Find next steps')
    assert.doesNotMatch(await ui.evaluate("document.querySelector('.g-panel').innerText"), /We can ship|Draft agenda|Check 15 min before|Start meeting/)
    await checkLayout('ended')
    await click('Check for gaps')
    await text('Decide whether')
    assert.match(calls.at(-1).user, /Review the migration before shipping/)
    assert.equal(calls.at(-1).history.length, 0)
    await ask('Which one is urgent?')
    await ui.wait("document.querySelectorAll('.g-thread .g-message:not(.mine) .g-body:not([role])').length === 2")
    assert.equal(calls.at(-1).history.length, 2)
    assert.ok(chunks.length && clips.length)
    await ask('Play this meeting recording')
    await text('Play meeting recording')
    await click('Play meeting recording')
    await text('Play on this computer')
    assert.equal((await ui.calls('meetingMedia')).some(([r]) => r.op === 'audio'), false)
    await click('Play on this computer')
    await ui.wait("document.querySelector('.g-panel audio')?.readyState >= 2")
    assert.equal(await ui.evaluate("document.querySelectorAll('.g-clip').length"), 1, 'one set of playback controls')
    await checkLayout('recording')
    await click('Close Geni')
    await ui.wait("!document.querySelector('.g-panel audio')")
    await click('Ask Geni')
    await click('Back')
    await ask('Delete this meeting recording')
    await text('Delete meeting recording')
    await click('Delete meeting recording')
    await text('Permanently delete this audio clip?')
    assert.equal(clips.length, 1)
    await click('Delete recording')
    await ui.wait("!document.querySelector('.meeting-detail .g-clip') && !!document.querySelector('.g-composer')")
    assert.equal(clips.length, 0)
    await click('Open prep')
    await text('Follow up')
    assert.doesNotMatch(await ui.evaluate("document.querySelector('.g-panel').innerText"), /Which one is urgent|We can ship|Draft agenda|Check 15 min before|Start meeting/)
    await ui.evaluate("window.togle.updateSettings({assist:{rememberCalls:false}})")
    await ui.emit('onHotkey', 'toggle-listening')
    await ui.wait('!!document.querySelector(".meeting-consent")')
    await confirmNotes(ui)
    await ui.wait("!!document.querySelector('.live-call')")
    await ui.emit('onTranscript', { ...turn, id: 'three', text: 'The new deadline is Friday.', at: Date.now() })
    await ui.wait("document.querySelector('.live-call').innerText.includes('Friday')")
    assert.doesNotMatch(await ui.evaluate("document.querySelector('.g-panel').innerText"), /Studio Display|We can ship|Decide whether/)
    await click('Add sessions')
    await text('Agents & sessions')
    await ui.evaluate("[...document.querySelectorAll('.g-session-row')].find(row => row.innerText.includes('Check the release notes')).click()")
    await click('Use selection')
    await text('Compare work')
    await click('Compare work')
    await text('We can ship')
    assert.match(calls.at(-1).user, /A new result appeared on the Mac/)
    assert.doesNotMatch(calls.at(-1).user, /The migration is ready|The two plans are ready/)
    assert.deepEqual(await ui.calls('giveCall'), [])
    assert.deepEqual(await ui.calls('setCallAgents'), [])
    await ui.click('.live-head button', 'Stop')
    await ui.wait("document.body.innerText.includes('Meeting history is off')")
    await text('View transcript')
    await checkLayout('temporary')
    assert.doesNotMatch(await ui.evaluate("document.querySelector('.meeting-detail').innerText"), /Recordings/)
    await click('Find next steps')
    await text('Decide whether')
    assert.match(calls.at(-1).user, /new deadline is Friday/)
    assert.match(calls.at(-1).user, /A new result appeared on the Mac/)
    assert.doesNotMatch(calls.at(-1).user, /Review the migration before shipping|When do we go live/)
    assert.equal(calls.at(-1).history.length, 0)
    await click('Manage agents')
    nativeTheme.themeSource = 'light'
    ui.window.setContentSize(405, 590)
    await ui.paint()
    await checkLayout('small')
    await click('Geni settings')
    await checkLayout('small-settings')
    await click('Geni settings')
    await ask('Review ongoing permission for the migration')
    await text('Review ongoing approval')
    await click('Review ongoing approval')
    await text('Review in session')
    await click('Review in session')
    await ui.wait('document.activeElement?.dataset.taskRequest === "r1"')
    assert.equal((await ui.calls('answerRunnerTask')).length, 0, 'a review gives no permission')
    await ui.evaluate("window.togleUITest.setTask('claude:s2',{history:{entries:[],queued:['Still pending']}})")
    await click('Ask Geni')
    await ui.evaluate("[...document.querySelectorAll('.g-panel button')].find(b=>b.getAttribute('aria-label') === 'Open session Rebuild the pricing page').click()")
    await ui.wait("!!document.querySelector('.task-reply textarea')")
    await ui.fill('.task-reply textarea', 'Already typed')
    await click('Ask Geni')
    await ask('Return my Claude queue to Chat')
    await text('Return held text to the composer')
    await click('Return held text to the composer')
    await text('Return queue to Chat')
    await click('Return queue to Chat')
    await ui.wait("document.querySelector('.task-reply textarea')?.value === 'Already typed\\n\\nStill pending'")
    assert.deepEqual(await ui.calls('takeBackRunnerQueue'), [['claude:s2']])
    assert.deepEqual(await ui.calls('sendToRunnerTask'), [])
    await click('Ask Geni')
    await click('Geni settings')
    await ui.evaluate("[...document.querySelectorAll('.g-panel .g-row b')].find(e => e.innerText === 'Geni workspaces').click()")
    await text('New workspace')
    await checkLayout('spaces')
    await click('New workspace')
    await ui.fill('.g-page input[placeholder="Work"]', 'Company projects')
    await click('Codex')
    await checkLayout('space-form')
    await click('Manage AI connections')
    await ui.wait('document.querySelector(".g-panel").hidden && !!document.querySelector(".ai-connection-list")')
    await click('Ask Geni')
    await text('Create workspace')
    assert.equal(await ui.evaluate('document.querySelector(\'.g-page input[placeholder="Work"]\').value'), 'Company projects')
    await click('Create workspace')
    await ui.wait('document.querySelector(".g-space-name")?.innerText.includes("Company projects")')
    await checkLayout('work')
    await ui.evaluate("document.querySelector('.g-space-name').click()")
    await text('Archive Company projects')
    await click('Archive Company projects')
    await click('Archive workspace')
    await ui.wait('!document.querySelector(".g-space-name")')
    await click('Geni settings')
    await ui.evaluate("[...document.querySelectorAll('.g-panel .g-row b')].find(e => e.innerText === 'Geni workspaces').click()")
    await text('Restore Company projects')
    await checkLayout('restore')
    await click('Restore Company projects')
    await ui.wait('document.querySelector(".g-space-name")?.innerText.includes("Company projects")')
    const extra = { id: 'claude-p-' + '1'.repeat(20), agent: 'claude', name: 'Home', directory: 'C:\\profiles\\home' }
    profiles.push(extra)
    workers.push({ ...workers[1], id: 'local/' + extra.id, runner: extra.id, name: 'Claude Code · Home',
      login: { state: 'verified', tag: '6'.repeat(32) } })
    const chooseRow = label => ui.evaluate("[...document.querySelectorAll('.g-panel .g-row b')].find(e => e.innerText === " + JSON.stringify(label) + ").click()")
    host.notice()
    await ui.evaluate("document.querySelector('.g-space-name').click()")
    await text('New workspace')
    await click('New workspace')
    await ui.fill('.g-page input[placeholder="Work"]', 'Personal')
    await click('Refresh')
    await text('Claude Code · Home')
    await click('Claude Code · Home')
    await click('Create workspace')
    await ui.wait('document.querySelector(".g-space-name")?.innerText.includes("Personal")')
    await ui.evaluate("document.querySelector('.g-space-name').click()")
    await chooseRow('Company projects')
    await ui.wait('document.querySelector(".g-space-name")?.innerText.includes("Company projects")')
    await click('Geni settings')
    await chooseRow('Agent profiles')
    await text('In Personal · Verified sign-in · 666666')
    await checkLayout('profiles')
    ai.identity = 'another-sign-in'
    host.notice()
    await text('Reconnect this workspace')
    await checkLayout('locked')
    await click('Geni settings')
    await text('Reconnect the AI account')
    assert.equal(await ui.evaluate('document.querySelector(".g-panel").innerText.includes("What Geni remembers")'), false)
    ai.identity = 'fixture'
    host.notice()
    await text('working')
    console.log('Geni desktop checks passed')
  } catch (error) {
    if (ui) {
      await ui.capture('geni-failure')
      console.error(await ui.evaluate('document.body.innerText.slice(-1100)'), ui.errors)
    }
    throw error
  } finally {
    ui?.window.destroy()
    await host.dispose()
    ipcMain.removeHandler('test:geni-call')
    ipcMain.removeHandler('test:geni')
    ipcMain.removeHandler('test:geni-media')
  }
}
