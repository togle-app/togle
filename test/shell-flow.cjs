// The window of the product design, with isolated accounts, silent audio and a fake IPC API: Tasks at home, a call
// written down from Meetings, its words and names as people speak, and after it, who spoke and its notes.
// No real account, microphone, downloads or model requests are used.
const { app, BrowserWindow, nativeImage } = require('electron')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { pathToFileURL } = require('node:url')
const rendererProduct = require('./ui-product.cjs')
// Hosted Intel Macs have no usable EGL display; these fixtures render in software, as the other window tests do.
app.disableHardwareAcceleration()

const project = path.resolve(__dirname, '..')
const artifacts = path.join(__dirname, '.work', 'shell')
const data = path.join(artifacts, 'data-' + process.pid)
// Empty: Windows reuses process ids, and an earlier run's profile would still hold what its windows kept.
fs.rmSync(data, { recursive: true, force: true })
fs.mkdirSync(data, { recursive: true })
app.setPath('userData', data)
process.env.TOGLE_TEST_USER_DATA = data
app.on('window-all-closed', () => {})
let checkpoint = 'startup'
const timeout = setTimeout(() => { console.error('Window checks timed out at ' + checkpoint); app.exit(1) }, 300000)

// An icon in its button, as a person sees it: the middle of the icon against the middle of the room inside the button (its border and padding taken off), the
// room on each side, in pixels: the same on every side, and a multiple of 4 px, which is whole device pixels at 100%, 125%, 150%, 175% and 200% alike.
const centred = async (ui, selector, what) => {
  const at = await ui.evaluate("(() => { const button = document.querySelector(" + JSON.stringify(selector) + "); const icon = button?.querySelector(':scope > svg'); if (!icon) return null; const b = button.getBoundingClientRect(), i = icon.getBoundingClientRect(), s = getComputedStyle(button); const left = b.left + parseFloat(s.borderLeftWidth) + parseFloat(s.paddingLeft), right = b.right - parseFloat(s.borderRightWidth) - parseFloat(s.paddingRight), top = b.top + parseFloat(s.borderTopWidth) + parseFloat(s.paddingTop), bottom = b.bottom - parseFloat(s.borderBottomWidth) - parseFloat(s.paddingBottom); return { room: [i.left - left, right - i.right, i.top - top, bottom - i.bottom] } })()")
  assert.ok(at, what + ' is an icon in its button, not a letter')
  assert.ok(at.room.every((side) => Math.abs(side - at.room[0]) < 0.01), what + ' is in the middle of its button, the same room on every side: ' + JSON.stringify(at.room))
  assert.equal(at.room[0] % 4, 0, what + ' has a multiple of 4 px round it: ' + JSON.stringify(at.room))
}

async function open(T, agent, scenario, width = 1024, height = 850, surface) {
  checkpoint = scenario + ' at ' + width + 'px'
  const settings = structuredClone(T.getSettings())
  // The plan is ChatGPT's, not signed in yet (the fixture's ChatGPT account is signed out).
  settings.provider = 'chatgpt'
  settings.dictation.accountId = ''
  settings.transcription.language = 'en'
  settings.activeAgentId = agent.id
  settings.transcription.me = settings.transcription.them = 'local'
  // Voices are remembered only when turned on.
  settings.assist.rememberVoices = scenario === 'ready'
  // The first minute is gone through once; only its own scenarios have not.
  settings.firstMinute = { done: !scenario.startsWith('first-minute') }
  const names = [...fs.readFileSync(path.join(project, 'src/shared/api.ts'), 'utf8').matchAll(/^  (\w+)\(/gm)].map(m => m[1])
  const richText = scenario === 'rich-text' ? require('./rich-text-fixtures.cjs').reply : scenario === 'meeting-notes' ? require('./rich-text-fixtures.cjs').notes : undefined
  // F8 Show: a frozen screen at twice the window's size, as on a screen scaled to 200%.
  const showPicture = scenario === 'show' ? { dataUrl: nativeImage.createFromBitmap(Buffer.alloc(width * 2 * height * 2 * 4, 0x60), { width: width * 2, height: height * 2 }).toDataURL(), width: width * 2, height: height * 2 } : undefined
  const fixture = JSON.stringify({ showPicture, settings, names, agents: [agent], scenario, readyAudio: !['speech', 'first-minute-new'].includes(scenario), richText })
  const preload = path.join(artifacts, 'preload-' + scenario + '-' + width + '.cjs')
  fs.writeFileSync(preload, 'const fixture=' + fixture + '\nrequire(' + JSON.stringify(path.join(__dirname, 'ui-fixture.cjs')) + ')(fixture)')
  const errors = []
  const window = new BrowserWindow({ show: false, width, height, webPreferences: { preload, sandbox: false, backgroundThrottling: false, offscreen: true } })
  window.webContents.on('console-message', (event) => { if (event.level === 'error') errors.push(event.message) })
  // A picture in the notes must never be fetched: every request for one is counted and refused.
  const remoteRequests = []
  if (richText) window.webContents.session.webRequest.onBeforeRequest({ urls: ['https://never-fetch.example.invalid/*'] }, (request, callback) => { remoteRequests.push(request.url); callback({ cancel: true }) })
  const evaluate = async code => {
    checkpoint = scenario + ': ' + code.slice(0, 180)
    try { return await window.webContents.executeJavaScript(code) }
    catch (error) { throw new Error(error.message + '\nWhile running: ' + code + '\n' + errors.join('\n')) }
  }
  const paint = async () => {
    // A hidden offscreen renderer can stop receiving animation frames on macOS: yield without waiting forever.
    await evaluate('new Promise(resolve=>{const timer=setTimeout(resolve,100);requestAnimationFrame(()=>requestAnimationFrame(()=>{clearTimeout(timer);resolve()}))})')
    await new Promise(resolve => setTimeout(resolve, 30))
  }
  const wait = async code => {
    for (let n = 0; n < 100; n++) {
      if (await evaluate(code)) return paint()
      await new Promise(resolve => setTimeout(resolve, 30))
    }
    const detail = await evaluate("({text:document.body.innerText.slice(0,2000),calls:window.togleUITest?.calls().slice(-10)})").catch(error => ({ error: error.message }))
    fs.writeFileSync(path.join(artifacts, 'failure.json'), JSON.stringify({ scenario, width, condition: code, errors, detail }, null, 2))
    try { fs.writeFileSync(path.join(artifacts, 'failure.png'), (await window.webContents.capturePage()).toPNG()) } catch {}
    throw new Error('Window did not reach: ' + code + '\n' + JSON.stringify({ scenario, width, errors, detail }, null, 2))
  }
  const click = async (selector, label) => {
    await evaluate("(()=>{const button=[...document.querySelectorAll(" + JSON.stringify(selector) + ")].find(e=>e.getClientRects().length&&(e.textContent.trim()===" + JSON.stringify(label) + "||e.getAttribute('aria-label')===" + JSON.stringify(label) + "));if(!button)throw new Error('Missing button: '+" + JSON.stringify(label) + ");button.click()})()")
    await paint()
  }
  const fill = async (selector, value) => {
    await evaluate("(()=>{const el=document.querySelector(" + JSON.stringify(selector) + ");const proto=el.tagName==='TEXTAREA'?HTMLTextAreaElement.prototype:HTMLInputElement.prototype;Object.getOwnPropertyDescriptor(proto,'value').set.call(el," + JSON.stringify(value) + ");el.dispatchEvent(new Event('input',{bubbles:true}))})()")
    await paint()
  }
  const capture = async name => {
    await paint()
    fs.writeFileSync(path.join(artifacts, name + '.png'), (await window.webContents.capturePage()).toPNG())
  }
  const calls = name => evaluate('window.togleUITest.calls().filter(call=>call.name===' + JSON.stringify(name) + ').map(call=>call.args)')
  const emit = (name, value) => evaluate('window.togleUITest.emit(' + JSON.stringify(name) + ',' + JSON.stringify(value) + ')')
  // Nothing is wider than the window: the page never scrolls sideways.
  const fitsWidth = async () => {
    const sizes = await evaluate('({page:document.documentElement.scrollWidth,window:innerWidth})')
    assert.ok(sizes.page <= sizes.window, 'nothing is cut off at the side: ' + JSON.stringify(sizes))
  }
  await window.loadFile(process.env.TOGLE_UI_RENDERER || path.join(project, 'out/renderer/index.html'), surface ? { query: { surface } } : undefined)
  await wait(surface ? "document.body.classList.contains('" + surface + "-surface')" : "!!document.querySelector('.workspace-nav')")
  return { window, errors, remoteRequests, evaluate, paint, wait, click, fill, capture, calls, emit, fitsWidth }
}

const LIVE = "document.querySelector('section[aria-label=\"Call being written down\"]')"
const confirmNotes = ui => ui.click('.meeting-consent button', 'Everyone agreed · Start notes')
async function writeDown(ui) {
  await ui.click('.meetings .meetings-top button', 'Write down now')
  await confirmNotes(ui)
}
const texts = (ui, selector) => ui.evaluate('[...document.querySelectorAll(' + JSON.stringify(selector) + ")].map(e=>e.textContent.trim().replace(/\\s+/g,' '))")
// A choice of Settings (a microphone, a language, where tasks open): its button opens Togle's own list, and a choice in
// the list is pressed by its words. The button is brought into view first: a list does not open from a button out of sight.
const choiceButton = label => "document.querySelector(" + JSON.stringify('[data-choice=' + JSON.stringify(label) + ']') + ")"
const shownChoice = label => "document.querySelector(" + JSON.stringify('[data-choice=' + JSON.stringify(label) + '] .choice-value') + ").textContent"
const openChoice = async (ui, label) => {
  await ui.evaluate("(()=>{const b=" + choiceButton(label) + ";b.scrollIntoView({block:'center'});b.click()})()")
  await ui.wait("!!document.querySelector('.menu-overlay')")
}
const closeChoice = async ui => {
  await ui.evaluate("window.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true,cancelable:true}))")
  await ui.wait("!document.querySelector('.menu-overlay')")
}
const pickChoice = async (ui, label, words) => {
  await openChoice(ui, label)
  await ui.click('.menu-overlay [role^=menuitem]', words)
  await ui.wait("!document.querySelector('.menu-overlay')")
}
// A real press and release in the middle of what the expression finds: click() sends no pointer down, and Togle's lists close on one.
const pressReal = async (ui, found) => {
  const at = await ui.evaluate("(()=>{const el=(" + found + ");el.scrollIntoView({block:'nearest'});const r=el.getBoundingClientRect();return {x:Math.round(r.left+r.width/2),y:Math.round(r.top+r.height/2)}})()")
  for (const type of ['mouseMove', 'mouseDown', 'mouseUp']) ui.window.webContents.sendInputEvent({ type, x: at.x, y: at.y, button: 'left', clickCount: 1 })
  await ui.paint()
}
const place = ui => ui.evaluate("document.querySelector('.workspace-nav button[aria-current=page]')?.getAttribute('aria-label')")

/** The window's places, home, and a call written down from start to its page afterwards. */
async function checkCall(T, agent) {
  const ui = await open(T, agent, 'ready')
  assert.deepEqual(await ui.evaluate("[...document.querySelectorAll('.workspace-nav button')].map(b=>b.getAttribute('aria-label'))"), ['Tasks', 'Agents', 'Inbox', 'Meetings', 'Settings'])
  assert.equal(await place(ui), 'Tasks', 'Tasks is home')
  assert.equal(await ui.evaluate("!!document.querySelector('.todo')"), true)
  await ui.capture('home')

  await ui.click('.workspace-nav button', 'Meetings')
  await ui.wait("document.querySelectorAll('.meetings .meeting-row').length===1")
  assert.ok((await texts(ui, '.meeting-row'))[0].includes('Acme renewal'))
  assert.equal(await ui.evaluate(LIVE), null, 'no call is written down until asked')
  // Agents can be connected before the call starts: the call has its key already.
  assert.deepEqual(await texts(ui, '.meetings .call-agents .lab'), ['Agents for the next call'])
  assert.deepEqual(await texts(ui, '.meetings .call-agents button'), ['Add'], 'no one is connected yet: nothing to send')
  await writeDown(ui)
  await ui.wait('!!' + LIVE)
  assert.deepEqual(await ui.calls('setListening'), [[true]])
  const order = await ui.evaluate("window.togleUITest.calls().map(call=>call.name).filter(name=>['clearTranscript','prepareCallMicrophone','setListening'].includes(name))")
  assert.deepEqual(order, ['clearTranscript', 'prepareCallMicrophone', 'setListening'], 'a new call each time; Togle Studio is asked before the audio opens')
  assert.equal(await ui.evaluate('window.togleUITest.settings().assist.auto'), false, 'nothing is suggested during a call unasked')
  assert.equal(await ui.evaluate("document.querySelector('.titlebar .brand').textContent.trim()"), rendererProduct.name, "the title bar keeps the window's name")
  assert.deepEqual(await texts(ui, '.titlebar .g-trigger'), ['Ask Geni'], 'one manager entry in the title bar')
  assert.ok(await ui.evaluate("!!document.querySelector('.workspace-nav button[aria-label=\"Meetings\"] .dot.live')"))
  assert.deepEqual(await texts(ui, '.live-sources > span'), ['You', 'Call'])
  await ui.click('.live-sources button', 'Pause my mic')
  await ui.wait("document.querySelector('.live-sources > span').dataset.state === 'paused'")
  assert.equal(await ui.evaluate("document.querySelectorAll('.live-sources > span')[1].dataset.state"), 'on')
  await ui.click('.live-sources button', 'Include my mic')
  await ui.wait("document.querySelector('.live-sources > span').dataset.state === 'on'")
  assert.deepEqual(await ui.evaluate("[...document.querySelectorAll('.live-head button')].map(b=>b.textContent.trim())"), ['Mark', 'Stop'])

  await ui.wait("!document.querySelector('.tell-others')")
  assert.deepEqual(await ui.calls('setToldOthers'), [[true]])

  // The words as people speak: who said them, a guessed name with a question mark, a voice not named yet.
  assert.equal(await ui.evaluate("document.querySelector('.live-lines').classList.contains('waiting')&&document.querySelector('.live-lines > .hint')?.textContent.startsWith('Listening')"), true, 'nothing said yet: one calm line in the middle of the card')
  const now = Date.now()
  await ui.emit('onTranscript', { id: 'l1', speaker: 'them', voiceId: 'voice:1', voiceName: 'Dario', voiceNamedBy: 'user', text: 'Can we ship the pricing page with two plans first?', at: now - 9000, end: now - 8000 })
  await ui.emit('onTranscript', { id: 'l2', speaker: 'them', voiceId: 'voice:2', voiceName: 'Marta', voiceNamedBy: 'suggested', text: 'Then the API timeline has to move to the end of the month.', at: now - 7000, end: now - 6000 })
  await ui.emit('onTranscript', { id: 'l3', speaker: 'them', voiceId: 'voice:4', text: 'I can take the staging logs.', at: now - 5000, end: now - 4000 })
  await ui.emit('onTranscript', { id: 'l4', speaker: 'me', text: 'Sounds good to me.', at: now - 3000, end: now - 2500 })
  await ui.wait("document.querySelectorAll('.live-line').length===4")
  assert.equal(await ui.evaluate("document.querySelector('.live-lines').classList.contains('waiting')"), false, 'the lines take the card once something is said')
  assert.deepEqual(await texts(ui, '.live-line .who'), ['Dario', 'Marta?', 'Voice 4', 'You'])
  // Like a chat: each line has an avatar, the first letter of who said it (a guess's question mark is not part of it) on that
  // voice's color; yours is Togle's, and the same voice is always the same color.
  assert.deepEqual(await ui.evaluate("[...document.querySelectorAll('.live-line')].map(line=>line.dataset.initial)"), ['D', 'M', 'V', 'Y'])
  assert.equal(await ui.evaluate("document.querySelector('.live-line.me').style.getPropertyValue('--avatar')"), 'var(--togle)', 'yours is Togle’s color')
  assert.ok(new Set(await ui.evaluate("[...document.querySelectorAll('.live-line.them')].map(line=>line.style.getPropertyValue('--avatar'))")).size >= 2, 'other voices have colors of their own')
  assert.equal(await ui.evaluate("getComputedStyle(document.querySelector('.live-line'),'::before').content"), '"D"', 'the avatar is drawn from the letter')
  assert.equal(await ui.evaluate("document.querySelectorAll('.live-line.continues').length"), 0, 'four voices in turn: each line has a head of its own')
  // The words are in a card of their own, and the rows are the call's turns (not the Chat view's own turn, which is another class).
  assert.equal(await ui.evaluate("[...document.querySelectorAll('.live-lines > .live-line')].every(line=>line.classList.contains('call-turn')&&!line.classList.contains('turn'))"), true)
  assert.equal(await ui.evaluate("getComputedStyle(document.querySelector('.live-lines')).borderTopWidth"), '1px', 'in a card')
  assert.deepEqual(await texts(ui, '.live-people .person-chip'), ['You', 'Dario', 'Marta?', 'Voice 4'])
  assert.deepEqual(await ui.evaluate("[...document.querySelectorAll('.live-people .person-chip')].map(c=>c.classList.contains('guess'))"), [false, false, true, false], 'only the guess looks like one')
  assert.deepEqual(await ui.evaluate("[...document.querySelectorAll('.live-people .person-chip')].map(c=>c.classList.contains('ok'))"), [true, true, false, false], 'confirmed ones are green, as the design has them')
  assert.equal(await ui.evaluate("document.querySelector('.live-clock').textContent.startsWith('Live · ')"), true, 'the time in a chip')
  assert.equal(await ui.evaluate("document.querySelectorAll('.live-meter .bars i').length"), 8, 'four bars for you and four for the call')

  // Mark flags the moment: the line just said is marked and stands out.
  await ui.click('.live-head button', 'Mark')
  await ui.wait("document.querySelector('.live-line:last-child .marked-tag')?.textContent==='Marked'")
  assert.equal(await ui.evaluate("document.querySelector('.live-line:last-child').classList.contains('marked')"), true)
  assert.equal(await ui.evaluate("[...document.querySelectorAll('.live-head button')][0].textContent.trim()"), 'Mark', 'Mark stays Mark')
  assert.equal((await ui.calls('markCall')).length, 1)

  // A caption while someone speaks (after the mark, so the mark stays where it was); the finished line replaces it, and
  // a late caption for it is not shown again.
  const later = (await ui.evaluate('Date.now()')) + 1000
  await ui.emit('onPartialTranscript', { segmentId: 'p1', speaker: 'them', voiceId: 'voice:1', voiceName: 'Dario', voiceNamedBy: 'user', text: 'And one more', at: later })
  await ui.wait("document.querySelector('.live-line.partial')?.textContent.includes('And one more')")
  await ui.emit('onTranscript', { id: 'l5', segmentId: 'p1', speaker: 'them', voiceId: 'voice:1', voiceName: 'Dario', voiceNamedBy: 'user', text: 'And one more thing.', at: later, end: later + 800 })
  await ui.emit('onPartialTranscript', { segmentId: 'p1', speaker: 'them', text: 'a late caption', at: later })
  await ui.wait("!document.querySelector('.live-line.partial')&&[...document.querySelectorAll('.live-line p')].some(p=>p.textContent==='And one more thing.')")
  assert.ok(!(await ui.evaluate('document.body.textContent.includes("a late caption")')))
  // The same voice again a few seconds later goes on from its last line: no avatar, name or time of its own (the time shows under the
  // pointer), and its words sit right under the last ones.
  await ui.emit('onTranscript', { id: 'l6', speaker: 'them', voiceId: 'voice:1', voiceName: 'Dario', voiceNamedBy: 'user', text: 'It can wait a week.', at: later + 5000, end: later + 5800 })
  await ui.wait("document.querySelector('.live-line:last-child')?.textContent.includes('It can wait a week.')")
  assert.deepEqual(await ui.evaluate("(()=>{const rows=[...document.querySelectorAll('.live-line')];const last=rows.at(-1),before=rows.at(-2);const box=e=>e.getBoundingClientRect();return [last.classList.contains('continues'),before.classList.contains('continues'),getComputedStyle(last.querySelector('.who')).display,getComputedStyle(last,'::before').height,getComputedStyle(last.querySelector('time')).opacity,box(last).top-box(before).bottom<4]})()"), [true, false, 'none', '0px', '0', true], 'a voice that goes on has no head of its own')

  // A name is given or confirmed with a click on the voice.
  await ui.click('.live-people .person-chip', 'Voice 4')
  await ui.wait("!!document.querySelector('.person-chip.naming input')")
  assert.equal(await ui.evaluate("document.querySelector('.person-chip.naming input').getAttribute('aria-label')"), 'Name for Voice 4')
  await ui.fill('.person-chip.naming input', 'Ivan')
  await ui.click('.person-chip.naming button', 'Save')
  await ui.wait("[...document.querySelectorAll('.live-line .who')].some(who=>who.textContent==='Ivan')")
  assert.deepEqual((await ui.calls('renameVoice')).map(args => args.slice(0, 2)), [['voice:4', 'Ivan']])
  await ui.click('.live-people .person-chip', 'Marta?')
  assert.equal(await ui.evaluate("document.querySelector('.person-chip.naming input').value"), 'Marta', 'the guess is there to confirm')
  await ui.click('.person-chip.naming button', 'Save')
  await ui.wait("[...document.querySelectorAll('.live-people .person-chip')].some(chip=>chip.textContent==='Marta')")
  await ui.capture('live-call')

  // Agents on the call: connect a running agent task, and Send what was said so far to the ticked ones.
  assert.deepEqual(await texts(ui, '.live-call .call-agents .lab'), [], 'sharing is opt-in while taking notes')
  await ui.click('.g-live-options > button','More meeting controls')
  await ui.click('.g-live-menu button','Share transcript with agents')
  assert.deepEqual(await texts(ui, '.live-call .call-agents .lab'), ['Agents'])
  assert.equal(await ui.evaluate("document.querySelectorAll('.meetings .call-agents').length"), 0, 'the list of calls is not behind the live call')
  await ui.evaluate("window.togleUITest.terminalTask({ key: 'claude:s9', runner: 'claude', title: 'Rebuild the pricing page', folder: 'C:\\\\work\\\\website', state: 'idle', screen: true }, '')")
  await ui.click('.call-agents button', 'Add')
  await ui.wait("document.querySelectorAll('.give-row').length>=1")
  assert.equal(await ui.evaluate("document.querySelector('.give-panel').getAttribute('aria-label')"), 'Add agents to this call')
  assert.equal(await ui.evaluate("!!document.querySelector('.give-words')"), false, 'connecting asks for no words')
  await ui.evaluate("[...document.querySelectorAll('.give-row')].find(r=>r.textContent.includes('Rebuild the pricing page')).querySelector('input').click()")
  await ui.click('.give-panel .primary', 'Done')
  await ui.wait("document.querySelectorAll('.agent-chip').length===1")
  const onCall = (await ui.calls('setCallAgents')).at(-1)
  assert.deepEqual(onCall[1], ['claude:s9'])
  assert.equal(await ui.evaluate("document.querySelector('.agent-chip .cut').textContent"), 'Claude Code · website')
  await centred(ui, '.agent-chip button', 'the cross of an agent on the call')
  assert.equal(await ui.evaluate("document.querySelector('.agent-chip input').checked"), true, 'connected, it is ticked: it gets what is said')
  await ui.capture('live-call-agents')
  await ui.click('.call-agents .primary', 'Send what was said')
  await ui.wait("!!document.querySelector('.call-agents-wrap .hint[role=status]')")
  assert.deepEqual((await ui.calls('giveCall')).map(args => args[0]), [{ call: onCall[0], tasks: ['claude:s9'], prompt: '' }], 'only the ticked ones, with no words of its own: it is the call that is sent')
  assert.equal(await ui.evaluate("document.querySelector('.call-agents-wrap .hint[role=status]').textContent"), 'Sent to Rebuild the pricing page (Claude Code).')
  // Ask: a question for the ticked agents, with where the call is saved so far. What they answer shows under the box, with a card if
  // they need an Allow to go on, and the question box is empty again.
  assert.equal(await ui.evaluate("document.querySelector('.call-ask input').placeholder"), 'Ask the agents about this call, or hold F9 and say it')
  assert.equal(await ui.evaluate("document.querySelector('.call-ask button').disabled"), true, 'nothing to ask yet')
  await ui.fill('.call-ask input', 'Did Dario agree to two plans?')
  await ui.click('.call-ask button', 'Ask')
  await ui.wait("!!document.querySelector('.call-answer')")
  assert.deepEqual((await ui.calls('giveCall')).at(-1)[0], { call: onCall[0], tasks: ['claude:s9'], prompt: 'Did Dario agree to two plans?' }, 'the question goes to the ticked agents, with no other words')
  assert.equal(await ui.evaluate("document.querySelector('.call-ask input').value"), '', 'the box is empty once it was asked')
  assert.equal(await ui.evaluate("document.querySelector('.call-answer-head b').textContent"), 'Claude Code · website')
  await centred(ui, '.call-answer-head .ghost', 'the cross of an answer')
  assert.equal(await ui.evaluate("document.querySelector('.call-answer-question').textContent"), 'You asked: Did Dario agree to two plans?')
  assert.equal(await ui.evaluate("document.querySelector('.call-answer .hint:not(.call-answer-question)').textContent"), 'Working on it…', 'until it has said something')
  await ui.evaluate("window.togleUITest.answerOnCall('claude:s9', 'Did Dario agree to two plans?', 'Yes. At 12:38 Dario asks to ship with two plans first, and nobody objects.')")
  await ui.wait("document.querySelector('.call-answer .task-agent')?.textContent.startsWith('Yes.')")
  assert.equal(await ui.evaluate("document.querySelector('.call-answer .state-chip').textContent"), 'Answered')
  await ui.capture('live-call-answer')
  // Approve a single file read from the call's request card.
  await ui.evaluate("window.togleUITest.askOutside('claude:s9', { id: 'q9', kind: 'command', command: 'cat notes/pricing.md', raw: 'cat notes/pricing.md', folder: 'C:\\\\work\\\\website', offersAlways: false })")
  await ui.wait("!!document.querySelector('.call-answer .task-request')")
  assert.equal(await ui.evaluate("document.querySelector('.call-answer .task-command').textContent"), 'cat notes/pricing.md')
  await ui.click('.call-answer .task-request button', 'Approve once')
  assert.deepEqual((await ui.calls('answerRunnerTask')).at(-1), ['claude:s9', 'q9', 'allow-once'])
  // A task that took no question: the reason, in words, and the question stays in the box.
  await ui.evaluate("window.togleUITest.giveFails('claude:s9', 'It is working')")
  await ui.fill('.call-ask input', 'And Marta?')
  await ui.click('.call-ask button', 'Ask')
  await ui.wait("!!document.querySelector('.call-agents-wrap .error[role=status]')")
  assert.equal(await ui.evaluate("document.querySelector('.call-agents-wrap .error[role=status]').textContent"), 'Rebuild the pricing page (Claude Code): It is working')
  assert.equal(await ui.evaluate("document.querySelector('.call-ask input').value"), 'And Marta?', 'the question stays when no agent took it')
  await ui.evaluate("window.togleUITest.giveFails('claude:s9', '')")
  await ui.fill('.call-ask input', '')
  // The answer is put away with its mark.
  await ui.click('.call-answer-head button', 'Dismiss this answer')
  await ui.wait("!document.querySelector('.call-answer')")
  await ui.evaluate("document.querySelector('.agent-chip input').click()")
  await ui.wait("document.querySelector('.call-agents .primary').disabled===true")
  // Which agents are ticked, and the question typed, stay when another place is shown and the call again.
  await ui.fill('.call-ask input', 'What did Marta say about the deadline?')
  await ui.click('.workspace-nav button', 'Tasks')
  await ui.wait("!!document.querySelector('.tasks')")
  await ui.click('.workspace-nav button', 'Meetings')
  await ui.wait('!!' + LIVE)
  await ui.click('.g-live-options > button','More meeting controls')
  await ui.click('.g-live-menu button','Share transcript with agents')
  assert.equal(await ui.evaluate("document.querySelector('.agent-chip input').checked"), false, 'the agent left unticked is still unticked')
  assert.equal(await ui.evaluate("document.querySelector('.call-ask input').value"), 'What did Marta say about the deadline?', 'and the question is still in its box')
  await ui.fill('.call-ask input', '')
  await ui.evaluate("document.querySelector('.agent-chip input').click()")
  await ui.click('.agent-chip button', 'Take Rebuild the pricing page off the call')
  await ui.wait("document.querySelectorAll('.agent-chip').length===0")
  assert.deepEqual((await ui.calls('setCallAgents')).at(-1)[1], [], 'taken off the call')
  assert.equal(await ui.evaluate("!!document.querySelector('.call-agents .primary')"), false, 'no one is on the call: nothing to send')

  // A new agent on the fly: the panel that adds agents also starts one, with the person's words, and it stays on the call.
  await ui.evaluate("window.togleUITest.agentsFound(true)")
  await ui.click('.call-agents button', 'Add')
  await ui.wait("document.querySelectorAll('.give-row').length>=2")
  const addButton = "document.querySelector('.give-panel .primary')"
  assert.equal(await ui.evaluate(addButton + ".textContent"), 'Done', 'adding a running task is what it was')
  const newRow = "[...document.querySelectorAll('.give-row')].find(r=>r.textContent.includes('New task'))"
  await ui.evaluate(newRow + ".querySelector('input').click()")
  await ui.wait("!!document.querySelector('.give-new')")
  assert.deepEqual(await texts(ui, '.give-new button'), ['Claude Code', 'website'], 'the agent and the folder, as the task box has them')
  assert.equal(await ui.evaluate(addButton + ".textContent"), 'Start and add')
  assert.equal(await ui.evaluate(addButton + ".disabled"), true, 'a new task needs words')
  await ui.fill('.give-words', 'Keep the action items')
  assert.equal(await ui.evaluate(addButton + ".disabled"), false)
  // The words stay when the panel is closed and opened again.
  await ui.click('.give-panel button', 'Cancel')
  await ui.wait("!document.querySelector('.give-panel')")
  await ui.click('.call-agents button', 'Add')
  await ui.wait("document.querySelectorAll('.give-row').length>=2")
  await ui.evaluate(newRow + ".querySelector('input').click()")
  await ui.wait("!!document.querySelector('.give-words')")
  assert.equal(await ui.evaluate("document.querySelector('.give-words').value"), 'Keep the action items', 'what was typed for it is kept')
  // One that cannot start says why, and the panel stays with its words.
  await ui.evaluate("window.togleUITest.giveFails('claude:', 'Claude Code is not signed in.')")
  await ui.click('.give-panel .primary', 'Start and add')
  await ui.wait("!!document.querySelector('.give-panel .error')")
  assert.ok((await ui.evaluate("document.querySelector('.give-panel .error').textContent")).includes('Claude Code is not signed in.'))
  assert.equal(await ui.evaluate("document.querySelector('.give-words').value"), 'Keep the action items', 'nothing is lost')
  await ui.evaluate("window.togleUITest.giveFails('claude:', '')")
  await ui.click('.give-panel .primary', 'Start and add')
  await ui.wait("!document.querySelector('.give-panel')")
  await ui.wait("document.querySelectorAll('.agent-chip').length===1")
  assert.deepEqual((await ui.calls('giveCall')).at(-1)[0], { call: onCall[0], tasks: [], prompt: 'Keep the action items', connect: true, start: { runner: 'claude', folder: 'C:\\work\\website' } }, 'started with the person’s words, and kept on the call')
  assert.equal(await ui.evaluate("document.querySelectorAll('.call-agents .primary').length"), 1, 'it is on the call: Send is there again')
  // Opened once more, the words are empty: they went into the task.
  await ui.click('.call-agents button', 'Add')
  await ui.wait("document.querySelectorAll('.give-row').length>=2")
  await ui.evaluate(newRow + ".querySelector('input').click()")
  await ui.wait("!!document.querySelector('.give-words')")
  assert.equal(await ui.evaluate("document.querySelector('.give-words').value"), '', 'what was typed went into the task')
  await ui.click('.give-panel button', 'Cancel')
  await ui.wait("!document.querySelector('.give-panel')")
  // Taken off the call again, for what follows.
  await ui.click('.agent-chip button', 'Take this agent off the call')
  await ui.wait("document.querySelectorAll('.agent-chip').length===0")

  // From another place, Meetings in the rail (with the call's dot) leads back to the call.
  await ui.click('.workspace-nav button', 'Tasks')
  await ui.wait("!!document.querySelector('.todo')")
  await ui.click('.workspace-nav button', 'Meetings')
  await ui.wait('!!' + LIVE)
  assert.equal(await place(ui), 'Meetings')

  // Narrow: everything still fits, the places become icons.
  for (const [width, height] of [[640, 760], [420, 760]]) {
    ui.window.setSize(width, height)
    await ui.paint()
    await ui.fitsWidth()
    assert.equal(await ui.evaluate("(()=>{const [mark,stop]=[...document.querySelectorAll('.live-head button')].map(b=>b.getBoundingClientRect());return Math.abs(mark.top-stop.top)<2})()"), true, 'Mark and Stop stay side by side at ' + width)
    await ui.capture('live-call-' + width)
  }
  ui.window.setSize(1024, 850)
  await ui.paint()

  // Stop: the call's own page opens, with its notes and its transcript.
  await ui.click('.live-head button', 'Stop')
  await ui.wait("!!document.querySelector('.meeting-detail .call-detail-tabs')")
  assert.deepEqual(await ui.calls('setListening'), [[true], [false]])
  assert.equal(await ui.evaluate(LIVE), null)
  assert.equal(await ui.evaluate("!!document.querySelector('.workspace-nav .dot.live')"), false, 'the dot goes with the call')
  assert.deepEqual(await ui.evaluate("[...document.querySelectorAll('.meeting-detail [role=tab]')].map(tab=>tab.textContent)"), ['Notes', 'Transcript'])
  await ui.click('.meeting-detail [role=tab]', 'Transcript')
  await ui.wait("[...document.querySelectorAll('.meeting-detail .history-transcript-line')].some(line=>line.textContent.includes('staging logs'))")
  // The saved transcript draws the turns as the live call did: an avatar, who and when, the words; a voice that goes on has no head of
  // its own, and the moment that was marked stands out.
  assert.deepEqual(await ui.evaluate("[...document.querySelectorAll('.meeting-detail .history-transcript-line')].map(line=>[line.dataset.initial,line.classList.contains('call-turn'),line.classList.contains('continues'),line.classList.contains('marked')])"),
    [['D', true, false, false], ['M', true, false, false], ['I', true, false, false], ['Y', true, false, true], ['D', true, false, false], ['D', true, true, false]])
  assert.equal(await ui.evaluate("getComputedStyle(document.querySelector('.meeting-detail .history-transcript-line'),'::before').content"), '"D"', 'the avatar is drawn from the letter')
  assert.equal(await ui.evaluate("document.querySelector('.meeting-detail .history-transcript-line.marked .marked-tag')?.textContent"), 'Marked')
  assert.equal(await ui.evaluate("!!document.querySelector('.meeting-detail .transcript')&&getComputedStyle(document.querySelector('.meeting-detail .transcript')).borderTopWidth"), '1px', 'in a card')
  await ui.capture('after-call')
  await ui.click('.workspace-nav button', 'Meetings')
  await ui.wait("document.querySelectorAll('.meetings .meeting-row').length===2")
  assert.deepEqual(ui.errors, [])
  ui.window.destroy()

  // A fallback call notice opens confirmation and the call can then be ended from the strip.
  const unseen = await open(T, agent, 'ready', 640)
  await unseen.emit('onHotkey', 'start-call-unseen')
  await confirmNotes(unseen)
  await unseen.wait('!!' + LIVE)
  await unseen.emit('onHotkey', 'start-call-unseen')
  await unseen.wait(LIVE)
  assert.deepEqual(await unseen.calls('setListening'), [[true]], 'repeated Start leaves the meeting running')
  await unseen.emit('onHotkey', 'stop-call')
  await unseen.wait('!' + LIVE)
  assert.deepEqual(await unseen.calls('setListening'), [[true], [false]])
  assert.deepEqual(unseen.errors, [])
  unseen.window.destroy()
  console.log('Window and call: Tasks at home, write down now, the line to tell the others, names and guesses, Mark, captions, naming a voice, the way back from another place, narrow sizes, Stop to the call page, and the call app notice passed.')
}

/** The first call says two things plainly, once. */
async function checkDesktopMeetings(T, agent) {
  const ui = await open(T, agent, 'ready')
  const id = 'a'.repeat(32)
  const event = (mic, ended, revision) => ui.evaluate('window.togleUITest.emit("onMeetingCapture",' + JSON.stringify({ id, app: 'teams', mic, ended, revision }) + ')')
  await ui.evaluate('window.togleUITest.emit("onDetectedMeeting",' + JSON.stringify(id) + ')')
  await ui.wait("!!document.querySelector('.meeting-consent')")
  assert.deepEqual(await ui.calls('setListening'), [], 'detection asks before opening audio')
  await ui.emit('onMeetingDeparted', id)
  await ui.wait("!document.querySelector('.meeting-consent')")
  assert.deepEqual(await ui.calls('setListening'), [])
  await ui.emit('onDetectedMeeting', id)
  await confirmNotes(ui)
  await ui.wait("document.querySelector('.live-sources')?.textContent.includes('Muted in Teams')")
  assert.deepEqual(await ui.calls('setListening'), [[true]])
  await event('open', false, 2)
  await ui.wait("document.querySelector('.live-sources .live-meter')?.dataset.state === 'on'")
  await event('unknown', false, 3)
  await ui.wait("document.querySelector('.live-sources')?.textContent.includes('call controls unavailable')")
  assert.equal(await ui.evaluate("document.querySelectorAll('.live-meter')[1].dataset.state"), 'on')
  await event('unknown', true, 4)
  await ui.wait("!!document.querySelector('.meeting-detail .call-detail-tabs')")
  assert.deepEqual(await ui.calls('setListening'), [[true], [false]])
  assert.deepEqual(ui.errors, [])
  ui.window.destroy()
}

async function checkMeetingConsent(T, agent) {
  const ui = await open(T, agent, 'ready', 420)
  await ui.click('.workspace-nav button', 'Meetings')
  await ui.click('.meetings .meetings-top button', 'Write down now')
  await ui.wait("!!document.querySelector('.meeting-consent')")
  const message = await ui.evaluate("document.querySelector('.meeting-consent').textContent")
  assert.match(message, /The audio stays on my computer/)
  assert.match(message, /The transcript may go to my connected AI service/)
  assert.deepEqual(await ui.calls('prepareCallMicrophone'), [])
  await ui.fitsWidth()
  await ui.capture('meeting-consent')
  await ui.click('.meeting-consent button', 'Cancel')
  assert.deepEqual(await ui.calls('setListening'), [])
  await writeDown(ui)
  await ui.wait('!!' + LIVE)
  await ui.click('.live-head button', 'Stop')
  await ui.wait("!!document.querySelector('.meeting-detail')")
  await ui.click('.workspace-nav button', 'Meetings')
  await ui.click('.meetings .meetings-top button', 'Write down now')
  await ui.wait("!!document.querySelector('.meeting-consent')")
  assert.deepEqual(await ui.calls('setListening'), [[true], [false]], 'agreement is requested for every call')
  assert.deepEqual(ui.errors, [])
  ui.window.destroy()
}

async function checkMeetingReview(T, agent) {
  const ui = await open(T, agent, 'meeting-review', 1440, 850)
  const openReview = () => ui.click('.meeting-row', 'Open call: Testing Strategy and Environment Cleanup')
  const selectedTab = "document.querySelector('.meeting-detail [role=tab][aria-selected=true]')?.textContent"
  await ui.click('.workspace-nav button', 'Meetings')
  await openReview()
  await ui.wait("!!document.querySelector('.meeting-people .confirm-person')")
  assert.deepEqual(await texts(ui, '.notes-section button.md-time'), ['4:48', '5:10–6:03', '1:57–2:54', '4:26', '3:34–4:13', '4:46'])
  const actions = await texts(ui, '.notes-section[data-kind=todo] li')
  assert.equal(actions.length, 2)
  for (const action of actions) {
    assert.match(action, /^You/)
    assert.doesNotMatch(action, /speaker labeled|identity tentative|\[|\]/)
  }
  assert.ok(await ui.evaluate("(()=>{const grid=document.querySelector('.notes-sections'),cards=grid.children,a=cards[0].getBoundingClientRect(),b=cards[1].getBoundingClientRect();return a.top===b.top&&Math.abs(b.right-grid.getBoundingClientRect().right)<1})()"))
  await ui.capture('meeting-review-notes')
  await ui.click('.confirm-person', 'Confirm your name as Luka')
  await ui.wait("[...document.querySelectorAll('.meeting-people .person-chip.ok')].some(e=>e.textContent==='Luka (you)')")
  assert.deepEqual(await ui.calls('renameCallSpeaker'), [['history-' + agent.id, 'me', 'Luka']])

  for (const [time, line] of [['5:10–6:03', 103], ['4:26', 88], ['4:48', 96]]) {
    await ui.click('.notes-section .md-time', time)
    await ui.wait(selectedTab + "==='Transcript'")
    await ui.wait("document.activeElement.matches('.call-turn.cited')")
    assert.equal(await ui.evaluate("document.querySelector('.call-turn.cited p').textContent"), 'Review item ' + line)
    await ui.click('.meeting-detail [role=tab]', 'Notes')
  }
  await ui.click('.meeting-people .person-chip', 'Luka (you)')
  await ui.fill('.meeting-people input', 'Luca')
  await ui.click('.meeting-people button', 'Save')
  await ui.wait("[...document.querySelectorAll('.meeting-people .person-chip.ok')].some(e=>e.textContent==='Luca (you)')")
  await ui.click('.meeting-back', 'Back to meetings')
  await ui.wait("document.activeElement.matches('.meeting-row')")
  await ui.fill('.history-search', 'Review item 103')
  await ui.wait("!!document.querySelector('[aria-label=\"Search results\"] .meeting-row')")
  await openReview()
  await ui.wait(selectedTab + "==='Transcript'")
  assert.deepEqual(await texts(ui, '.call-turn:nth-child(-n+2) .who'), ['Luca', 'Dennis'])
  assert.deepEqual(await texts(ui, '.confirm-person'), [])
  await ui.click('.meeting-detail [role=tab]', 'Notes')
  ui.window.setSize(420, 800)
  await ui.paint()
  await ui.fitsWidth()
  await ui.capture('meeting-review-narrow')
  await ui.click('.meeting-back', 'Back to meetings')
  assert.equal(await ui.evaluate("document.querySelector('.history-search').value"), 'Review item 103')
  assert.deepEqual(ui.errors, [])
  ui.window.destroy()
  console.log('Meeting review: own name confirmation and correction, timestamp ranges and groups, focused transcript passages, and return to filtered meetings passed.')
}

async function checkMeetingAccountAndRemoval(T, agent) {
  const ui = await open(T, agent, 'meeting-account', 980, 760)
  const title = 'Angell <> Luka Monthly 1:1'
  await ui.click('.workspace-nav button', 'Meetings')
  await ui.click('.meeting-row', 'Open call: ' + title)
  await ui.wait("document.querySelector('.notes-recovery')?.textContent.includes('Update notes with ChatGPT')")
  assert.deepEqual(await texts(ui, '.meeting-people .person-chip.ok'), ['Luka (you)', 'Angell'])
  assert.ok(await ui.evaluate("document.querySelector('.notes-text').textContent.includes('Previous notes')"))
  assert.deepEqual(await ui.calls('generateCallNotes'), [])
  await ui.capture('meeting-notes-account-recovery')
  await ui.click('.notes-recovery button', 'Update notes with ChatGPT')
  await ui.wait("!document.querySelector('.notes-recovery') && document.querySelector('.notes-text')?.textContent.includes('report is due Tuesday')")
  assert.deepEqual(await ui.calls('generateCallNotes'), [['history-' + agent.id, 'detailed', 'account-error', 'chatgpt-default']])

  await ui.click('.meeting-remove', 'Remove ' + title)
  await ui.wait("document.activeElement?.textContent==='Keep meeting'")
  await ui.click('.call-confirm button', 'Keep meeting')
  assert.deepEqual(await ui.calls('deleteCallSession'), [])
  await ui.click('.meeting-back', 'Back to meetings')
  await ui.click('.meeting-remove', 'Remove Spare meeting')
  await ui.click('.call-confirm button', 'Remove meeting')
  await ui.wait("document.querySelectorAll('.meeting-row').length===2")
  await ui.fill('.history-search', 'Monthly')
  await ui.wait("document.querySelector('[aria-label=\"Search results\"] .meeting-remove')?.textContent==='Remove'")
  await ui.click('.meeting-remove', 'Remove ' + title)
  assert.ok(await ui.evaluate("document.querySelector('.call-confirm').textContent.includes('Angell <> Luka Monthly 1:1')"))
  await ui.click('.call-confirm button', 'Remove meeting')
  await ui.wait("document.querySelector('[aria-label=\"Search results\"]')?.textContent.includes('Nothing said')")
  await ui.fill('.history-search', '')
  await ui.wait("document.querySelectorAll('.meeting-row').length===1")
  await ui.click('.meeting-row', 'Open call: Project planning')
  ui.window.setSize(420, 760)
  await ui.paint()
  await ui.fitsWidth()
  await ui.click('.meeting-remove', 'Remove Project planning')
  await ui.click('.call-confirm button', 'Remove meeting')
  await ui.wait("document.querySelector('.history-empty')?.textContent.includes('No calls yet')")
  assert.deepEqual(await ui.calls('deleteCallSession'), [['spare'], ['history-' + agent.id], ['other']])
  assert.deepEqual(ui.errors, [])
  ui.window.destroy()
  console.log('Notes account recovery with both confirmed speakers and removal from a meeting, the list and search results passed.')
}

async function checkHandoffBeforeNames(T, agent) {
  const ui = await open(T, agent, 'confirm-names')
  await ui.evaluate("window.togleUITest.terminalTask({key:'codex:followup',title:'Prepare the release',state:'idle',screen:true}, '')")
  await ui.click('.workspace-nav button', 'Meetings')
  await ui.click('.meeting-row', 'Open call: Sprint review')
  await ui.click('.meeting-detail button', 'View notes now')
  await ui.click('.meeting-detail button', 'Give to an agent')
  await ui.wait("[...document.querySelectorAll('.give-row')].some(row=>row.textContent.includes('Prepare the release'))")
  await ui.evaluate("[...document.querySelectorAll('.give-row')].find(row=>row.textContent.includes('Prepare the release')).querySelector('input').click()")
  await ui.fill('.give-words', 'Draft the follow-up')
  await ui.click('.give-panel .primary', 'Give to 1')
  await ui.wait("!document.querySelector('.give-panel')")
  assert.deepEqual((await ui.calls('giveCall')).at(-1)[0].tasks, ['codex:followup'])
  assert.deepEqual(await ui.calls('confirmAnswer'), [])
  await ui.click('.meeting-detail button', 'Confirm speaker names')
  await ui.wait("document.querySelector('.confirm-names')?.textContent.includes('2 of 3 to confirm')")
  assert.deepEqual(ui.errors, [])
  ui.window.destroy()
}

/** After a call: who spoke, and the Meetings screen with search, a call's page and giving it to an agent. */
async function checkMeetings(T, agent) {
  const ui = await open(T, agent, 'confirm-names')
  await ui.click('.workspace-nav button', 'Meetings')
  await ui.wait("document.querySelectorAll('.meetings .meeting-row').length===3")
  const rowText = title => "(([...document.querySelectorAll('.meeting-row')].find(row=>row.textContent.includes(" + JSON.stringify(title) + ")))||{textContent:''}).textContent"
  assert.ok((await ui.evaluate(rowText('Sprint review'))).includes('2 names to confirm'), 'a row says what is left to do')
  assert.ok((await ui.evaluate(rowText('Design check'))).includes('1 name to confirm'))
  assert.ok((await ui.evaluate(rowText('Acme renewal'))).includes('done'))
  await ui.capture('meetings')
  await ui.fill('[aria-label="Search what was said"]', 'staging logs')
  await ui.wait("document.querySelectorAll('[aria-label=\"Search results\"] .meeting-row').length===1")
  assert.ok((await ui.evaluate("document.querySelector('[aria-label=\"Search results\"]').textContent")).includes('I can take the staging logs.'), 'search shows the line with the words')
  await ui.fill('[aria-label="Search what was said"]', 'zebra')
  await ui.wait("document.querySelector('[aria-label=\"Search results\"]').textContent.includes('Nothing said in your recent calls')")
  // What is searched stays when another place is shown and Meetings again.
  await ui.click('.workspace-nav button', 'Tasks')
  await ui.wait("!!document.querySelector('.todo')")
  await ui.click('.workspace-nav button', 'Meetings')
  await ui.wait("!!document.querySelector('[aria-label=\"Search results\"]')")
  assert.equal(await ui.evaluate("document.querySelector('[aria-label=\"Search what was said\"]').value"), 'zebra', 'the words searched are still in the box')
  assert.ok((await ui.evaluate("document.querySelector('[aria-label=\"Search results\"]').textContent")).includes('Nothing said in your recent calls'), 'and what they found')
  await ui.fill('[aria-label="Search what was said"]', '')
  await ui.wait("document.querySelectorAll('.meeting-row').length===3")

  await ui.click('.meeting-row', 'Open call: Sprint review')
  await ui.wait("!!document.querySelector('.meeting-detail .confirm-names')")
  const panel = "document.querySelector('.confirm-names').textContent"
  assert.ok((await ui.evaluate(panel)).includes('Who spoke?2 of 3 to confirm'), 'how many of the three people in the call are left')
  assert.deepEqual(await texts(ui, '.confirm-names .person-chip.ok'), ['You'], 'who is confirmed already')
  assert.deepEqual(await ui.evaluate("[...document.querySelectorAll('.confirm-voice')].map(v=>v.classList.contains('guess'))"), [true, false], 'a guess is amber, as everything that waits for you')
  assert.ok((await ui.evaluate(panel)).includes('Dario said “Marta” just before.'))
  assert.ok((await ui.evaluate(panel)).includes('Closes after your last answer. The sound is deleted then, or tomorrow at the latest.'))
  await ui.click('.meeting-detail button', 'View notes now')
  await ui.click('.meeting-detail [role=tab]', 'Transcript')
  await ui.wait("!!document.querySelector('.meeting-detail [role=tabpanel]')")
  await ui.click('.meeting-detail button', 'Give to an agent')
  await ui.wait("document.querySelector('.call-record-actions .primary')?.getAttribute('aria-expanded')==='true'")
  assert.deepEqual(await ui.calls('confirmAnswer'), [])
  await ui.click('.meeting-detail button', 'Confirm speaker names')
  await ui.wait("!!document.querySelector('.confirm-names')")
  await ui.capture('confirm-names')
  await ui.click('.confirm-names button', 'Play Marta?')
  await ui.wait("window.togleUITest.calls().some(call=>call.name==='confirmSound'&&call.args[1]==='v0')")
  await ui.click('.confirm-names button', 'Yes')
  await ui.wait("document.querySelector('.confirm-names').textContent.includes('1 of 3 to confirm')")
  await ui.click('.confirm-names button', 'Name')
  await ui.fill('.confirm-names input[aria-label="Name for Voice 2"]', 'Ivan')
  await ui.click('.confirm-names button', 'Save')
  await ui.wait("!document.querySelector('.confirm-names')")
  assert.deepEqual((await ui.calls('confirmAnswer')).map(args => args.slice(1)), [['voice:1', 'Marta'], ['voice:2', 'Ivan']], 'the last answer closes it')
  assert.deepEqual(await ui.evaluate("[...document.querySelectorAll('.meeting-detail [role=tab]')].map(tab=>tab.textContent)"), ['Notes', 'Transcript'])
  // The call that is open, and its tab, stay when another place is shown and Meetings again; Meetings pressed while it shows goes to the list.
  await ui.click('.meeting-detail [role=tab]', 'Transcript')
  await ui.wait("document.querySelector('.meeting-detail [role=tab][aria-selected=true]')?.textContent==='Transcript'")
  await ui.click('.workspace-nav button', 'Tasks')
  await ui.wait("!!document.querySelector('.todo')")
  await ui.click('.workspace-nav button', 'Meetings')
  await ui.wait("!!document.querySelector('.meeting-detail .call-detail-tabs')")
  assert.equal(await ui.evaluate("document.querySelector('.meeting-detail [role=tab][aria-selected=true]')?.textContent"), 'Transcript', 'on the tab it was left on')
  assert.ok((await ui.evaluate("document.querySelector('.meeting-detail .call-detail-head h2').textContent")).includes('Sprint review'), 'the same call')
  await ui.click('.meeting-detail [role=tab]', 'Notes')
  assert.equal(await ui.evaluate("!!document.querySelector('.meeting-detail .call-detail-head .hint')"), false, 'the page opens on its name and its buttons, as the design has it')
  assert.deepEqual(await texts(ui, '.meeting-detail .call-record-actions > *'), ['Share', 'Give to an agent'], 'Share, then Give to an agent, as the design has them')
  // Its name, its buttons and its tabs are one part that stays on top while the page scrolls under it (a long page is made here by room under the notes).
  await ui.evaluate("document.querySelector('.meeting-detail .call-detail-content').style.minHeight='2600px'")
  await ui.evaluate("document.querySelector('.shell-content').scrollTop=700")
  await ui.paint()
  const stuck = await ui.evaluate("(()=>{const scroller=document.querySelector('.shell-content'),c=scroller.getBoundingClientRect(),t=document.querySelector('.call-detail-top').getBoundingClientRect(),h=document.querySelector('.call-detail-head h2').getBoundingClientRect(),tabs=document.querySelector('.call-detail-tabs').getBoundingClientRect(),notes=document.querySelector('.call-detail-content').getBoundingClientRect();return {scrolled:Math.round(scroller.scrollTop),top:Math.round(t.top-c.top),left:Math.round(t.left-c.left),nameTop:Math.round(h.top-c.top),tabsBottom:Math.round(tabs.bottom-c.top),topPartBottom:Math.round(t.bottom-c.top),notesTop:Math.round(notes.top-c.top)}})()")
  assert.ok(stuck.scrolled >= 600, 'the page scrolled: ' + JSON.stringify(stuck))
  assert.ok(stuck.top === 0 && stuck.left === 0, 'its top part stays at the top of the page, over the page\'s own room: ' + JSON.stringify(stuck))
  assert.ok(stuck.nameTop >= 10 && stuck.tabsBottom <= stuck.topPartBottom && stuck.notesTop < 0, 'the name and the tabs are in view and the notes went up under them: ' + JSON.stringify(stuck))
  await ui.capture('meeting-sticky')
  const scroll = "document.querySelector('.shell-content').scrollTop"
  await ui.click('.meeting-detail [role=tab]', 'Transcript')
  await ui.wait("!document.getElementById('meeting-panel-transcript').hidden")
  assert.equal(await ui.evaluate(scroll), 0, 'a new transcript starts at the top')
  await ui.evaluate("document.getElementById('meeting-panel-transcript').style.minHeight='2600px';" + scroll + '=430')
  await ui.paint()
  await ui.click('.meeting-detail [role=tab]', 'Notes')
  await ui.wait("!document.getElementById('meeting-panel-notes').hidden")
  assert.equal(await ui.evaluate(scroll), 700, 'the original scroll position in Notes returns')
  await ui.evaluate("document.getElementById('meeting-tab-notes').dispatchEvent(new KeyboardEvent('keydown',{key:'ArrowRight',bubbles:true}))")
  await ui.wait("!document.getElementById('meeting-panel-transcript').hidden")
  assert.equal(await ui.evaluate(scroll), 430, 'the transcript keeps its own scroll position')
  assert.equal(await ui.evaluate("document.activeElement.id"), 'meeting-tab-transcript')
  await ui.click('.meeting-detail [role=tab]', 'Notes')
  await ui.wait("!document.getElementById('meeting-panel-notes').hidden")
  await ui.evaluate("for (const panel of document.querySelectorAll('.meeting-detail .call-detail-content')) panel.style.minHeight='';" + scroll + '=0')
  await ui.paint()
  // Its name is renamed with a click on it; a right click on it renames or deletes it.
  await ui.click('.meeting-detail .call-detail-head h2', 'Sprint review')
  await ui.wait("!!document.querySelector('.meeting-detail .rename-title')")
  await ui.fill('.meeting-detail .rename-title', 'Sprint review, week 46')
  await ui.evaluate("document.querySelector('.meeting-detail .rename-title').dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',bubbles:true}))")
  await ui.wait("document.querySelector('.meeting-detail .call-detail-head h2')?.textContent==='Sprint review, week 46'")
  assert.deepEqual((await ui.calls('renameCallSession')).map(args => args[1]), ['Sprint review, week 46'])
  await ui.evaluate("document.querySelector('.meeting-detail .call-detail-head h2').dispatchEvent(new MouseEvent('contextmenu',{clientX:200,clientY:80,bubbles:true,cancelable:true}))")
  await ui.wait("!!document.querySelector('.call-menu')")
  assert.deepEqual(await texts(ui, '.call-menu button'), ['Rename', 'Delete call'])
  await ui.evaluate("document.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true}))")
  await ui.wait("!document.querySelector('.call-menu')")
  // Give to an agent lists the agent tasks on this computer to tick (any number), and a new task, with what to do with the call.
  await ui.evaluate("window.togleUITest.terminalTask({ key: 'claude:s9', runner: 'claude', title: 'Rebuild the pricing page', folder: 'C:\\\\work\\\\website', state: 'idle', screen: true, updatedAt: Date.now() + 5000 }, '')")
  await ui.evaluate("window.togleUITest.terminalTask({ key: 'hermes:h1', runner: 'hermes', title: 'Write the release notes', folder: 'C:\\\\work\\\\notes', state: 'working', screen: true }, '')")
  await ui.evaluate("window.togleUITest.terminalTask({ key: 'claude:t1', runner: 'claude', title: 'Check refunds', folder: 'C:\\\\work\\\\website', state: 'working', mine: false, terminal: false }, '')")
  await ui.click('.meeting-detail .call-record-actions button', 'Give to an agent')
  await ui.wait("document.querySelectorAll('.give-row').length===4")
  assert.equal(await ui.evaluate("document.querySelector('.give-panel').getAttribute('aria-label')"), 'Give this call to')
  const rowOf = title => "[...document.querySelectorAll('.give-row')].find(r=>r.textContent.includes(" + JSON.stringify(title) + "))"
  assert.equal(await ui.evaluate(rowOf('Rebuild the pricing page') + ".querySelector('small').textContent"), 'Claude Code · website · idle', 'a task that is idle can take the call')
  assert.equal(await ui.evaluate(rowOf('Write the release notes') + ".querySelector('small').textContent"), 'Hermes · notes · working', 'a running conversation receives handoffs through its chat')
  assert.equal(await ui.evaluate(rowOf('Write the release notes') + ".querySelector('input').disabled"), false)
  assert.equal(await ui.evaluate(rowOf('Check refunds') + ".querySelector('small').textContent"), 'Claude Code · Open it in Tasks first', 'a task Togle does not run is not written to')
  assert.equal(await ui.evaluate("document.querySelector('.give-panel .primary').disabled"), true, 'nothing is ticked: nothing to give')
  assert.equal(await ui.evaluate("document.querySelector('.give-field .primary')===document.querySelector('.give-panel .primary')&&!!document.querySelector('.give-field .give-words')"), true, 'the words and the button that gives the call share one box, as the design draws it')
  await ui.evaluate(rowOf('Rebuild the pricing page') + ".querySelector('input').click()")
  await ui.wait("document.querySelector('.give-panel .primary').textContent==='Give to 1'")
  await ui.fill('.give-words', 'Draft the follow-up email')
  await ui.capture('give-call-list')
  await ui.click('.give-panel .primary', 'Give to 1')
  await ui.wait("!document.querySelector('.give-panel')")
  assert.deepEqual((await ui.calls('giveCall')).map(args => args[0]), [{ call: 'confirm-call', tasks: ['claude:s9'], prompt: 'Draft the follow-up email', connect: true }], 'the running task is given the call, and stays on it')
  assert.equal(await ui.evaluate("document.querySelector('.meeting-detail .hint[role=status]').textContent"), 'Sent to Rebuild the pricing page (Claude Code).')
  // Opened again, the agents already on the call are ticked; a new task needs words, an agent and a folder.
  await ui.click('.meeting-detail .call-record-actions button', 'Give to an agent')
  await ui.wait("document.querySelectorAll('.give-row').length===4")
  assert.equal(await ui.evaluate(rowOf('Rebuild the pricing page') + ".querySelector('input').checked"), true, 'on the call already: ticked')
  await ui.evaluate("[...document.querySelectorAll('.give-row')].find(r=>r.textContent.includes('New task')).querySelector('input').click()")
  await ui.wait("!!document.querySelector('.give-new')")
  assert.deepEqual(await texts(ui, '.give-new button'), ['Claude Code', 'website'], 'the agent and the folder, as the task box has them')
  assert.equal(await ui.evaluate("document.querySelector('.give-panel .primary').disabled"), true, 'a new task needs words')
  await ui.fill('.give-words', 'Write the notes up for the team')
  await ui.wait("document.querySelector('.give-panel .primary').textContent==='Give to 2'")
  await ui.click('.give-panel .primary', 'Give to 2')
  await ui.wait("!document.querySelector('.give-panel')")
  assert.deepEqual((await ui.calls('giveCall')).at(-1)[0], { call: 'confirm-call', tasks: ['claude:s9'], prompt: 'Write the notes up for the team', connect: true, start: { runner: 'claude', folder: 'C:\\work\\website' } })
  assert.ok((await ui.evaluate("document.querySelector('.meeting-detail .hint[role=status]').textContent")).startsWith('Sent to Rebuild the pricing page (Claude Code), '), 'both were given it')
  // A task that cannot take it says why, and the list stays open.
  await ui.evaluate("window.togleUITest.giveFails('claude:s9', 'It is open in another window.')")
  await ui.click('.meeting-detail .call-record-actions button', 'Give to an agent')
  await ui.wait("document.querySelectorAll('.give-row').length===4")
  await ui.fill('.give-words', 'Try again')
  // The agents on the call are ticked, but not the one the call started that is gone from the list: only the task that is there is given it, and it cannot take it.
  await ui.click('.give-panel .primary', 'Give to 1')
  await ui.wait("!!document.querySelector('.give-panel .error')")
  assert.ok((await ui.evaluate("document.querySelector('.give-panel .error').textContent")).includes('Rebuild the pricing page (Claude Code): It is open in another window.'), 'it says which task could not take it, and why')
  await ui.click('.give-panel button', 'Cancel')
  await ui.wait("!document.querySelector('.give-panel')")
  // With real presses (click() sends no pointer down, and the list closes on one): a press elsewhere closes the list and keeps
  // what was typed, and a press on the button that opened it closes it for good, not closed by the press and opened by the click.
  const press = async (found) => {
    const at = await ui.evaluate("(()=>{const r=(" + found + ").getBoundingClientRect();return {x:Math.round(r.left+r.width/2),y:Math.round(r.top+r.height/2)}})()")
    for (const type of ['mouseMove', 'mouseDown', 'mouseUp']) ui.window.webContents.sendInputEvent({ type, x: at.x, y: at.y, button: 'left', clickCount: 1 })
  }
  const giveButton = "[...document.querySelectorAll('.meeting-detail .call-record-actions button')].find(b=>b.textContent.trim()==='Give to an agent')"
  await press(giveButton)
  await ui.wait("!!document.querySelector('.give-panel')")
  await ui.fill('.give-words', 'Kept while the list is closed')
  await press("document.querySelector('.titlebar .brand')")
  await ui.wait("!document.querySelector('.give-panel')")
  await press(giveButton)
  await ui.wait("document.querySelector('.give-words')?.value==='Kept while the list is closed'")
  await press(giveButton)
  await ui.wait("!document.querySelector('.give-panel')")
  await new Promise(resolve => setTimeout(resolve, 300))
  assert.equal(await ui.evaluate("!!document.querySelector('.give-panel')"), false, 'its own button closes the list, and it stays closed')
  // A saved conversation beyond the first ten can be found by its project, and a retry only goes to the recipient that failed.
  await ui.evaluate("for(let i=0;i<12;i++) window.togleUITest.terminalTask({key:'codex:archive'+i,runner:'codex',title:'Earlier report '+i,folder:'C:/work/archive-'+i,mine:false,terminal:false,state:'idle',updatedAt:100+i},'')")
  await ui.click('.meeting-detail .call-record-actions button', 'Give to an agent')
  await ui.fill('.give-panel input[type=search]', 'archive-11')
  await ui.wait("document.querySelectorAll('.give-row').length===2")
  await ui.evaluate(rowOf('Earlier report 11') + ".querySelector('input').click()")
  await ui.click('.give-field .primary', 'Give to 2')
  await ui.wait("document.querySelector('.give-field .primary')?.textContent==='Give to 1'")
  assert.deepEqual((await ui.calls('giveCall')).at(-1)[0].tasks, ['claude:s9', 'codex:archive11'])
  await ui.evaluate("window.togleUITest.giveFails('claude:s9','')")
  await ui.click('.give-field .primary', 'Give to 1')
  await ui.wait("!document.querySelector('.give-panel')")
  assert.deepEqual((await ui.calls('giveCall')).at(-1)[0].tasks, ['claude:s9'])
  await ui.click('.workspace-nav button', 'Meetings')
  // A right click on a call in the list: rename it, or delete it after asking.
  await ui.evaluate("[...document.querySelectorAll('.meeting-row')].find(row=>row.textContent.includes('Acme renewal')).dispatchEvent(new MouseEvent('contextmenu',{clientX:300,clientY:160,bubbles:true,cancelable:true}))")
  await ui.wait("!!document.querySelector('.call-menu')")
  await ui.click('.call-menu button', 'Delete call')
  await ui.wait("!!document.querySelector('.meetings .notice.ask')")
  assert.ok((await ui.evaluate("document.querySelector('.meetings .notice.ask').textContent")).includes('This can’t be undone.'))
  // It is asked over the page, where the menu was: the page under it does not move, and the first button keeps the call.
  assert.equal(await ui.evaluate("getComputedStyle(document.querySelector('.meetings .notice.ask')).position"), 'fixed')
  assert.equal(await ui.evaluate("document.activeElement?.textContent"), 'Keep meeting')
  await ui.click('.meetings .notice.ask button', 'Keep meeting')
  // A real press elsewhere keeps the call too.
  await ui.evaluate("[...document.querySelectorAll('.meeting-row')].find(row=>row.textContent.includes('Acme renewal')).dispatchEvent(new MouseEvent('contextmenu',{clientX:300,clientY:160,bubbles:true,cancelable:true}))")
  await ui.wait("!!document.querySelector('.call-menu')")
  await ui.click('.call-menu button', 'Delete call')
  await ui.wait("!!document.querySelector('.meetings .notice.ask')")
  await press("document.querySelector('.titlebar .brand')")
  await ui.wait("!document.querySelector('.meetings .notice.ask')")
  assert.deepEqual(await ui.calls('deleteCallSession'), [], 'nothing is deleted unless asked twice')
  await ui.click('.meeting-row', 'Open call: Design check')
  await ui.wait("!!document.querySelector('.confirm-names')")
  assert.equal(await ui.evaluate("[...document.querySelectorAll('.confirm-names button')].some(b=>b.textContent.startsWith('Skip'))"), false, 'it closes after the last answer, or by itself the next day')

  // Leave speaker review even with unanswered names, then open a different saved call.
  await ui.click('.meeting-back', 'Back to meetings')
  await ui.click('.meeting-row', 'Open call: Acme renewal')
  await ui.wait("!!document.querySelector('.meeting-notes .notes-text')")
  assert.equal(await ui.evaluate("!!document.querySelector('.notes-by')"), false, 'notes from before it was kept say nothing about what wrote them')
  await ui.wait("document.querySelectorAll('.meeting-suggestions .todo-row').length===2")
  await ui.click('.meeting-suggestions button', 'Add')
  await ui.click('.meeting-suggestions button', 'Dismiss')
  await ui.wait("!document.querySelector('.meeting-suggestions')")
  assert.deepEqual((await ui.calls('reviewMeetingTodo')).map(args => args[2]), ['add', 'dismiss'])

  // While a call is written down, Meetings is the call, and its list waits behind it.
  await ui.click('.workspace-nav button', 'Meetings')
  await writeDown(ui)
  await ui.wait('!!' + LIVE)
  const listeningBeforeBack = await ui.calls('setListening')
  await ui.click('.meeting-back', 'Back to meetings')
  await ui.wait("!!document.querySelector('.meetings-top')")
  await ui.click('.meetings-top button', 'Return to live meeting')
  await ui.wait('!!' + LIVE)
  assert.deepEqual(await ui.calls('setListening'), listeningBeforeBack)
  await ui.click('.workspace-nav button', 'Tasks')
  await ui.click('.workspace-nav button', 'Meetings')
  await ui.wait('!!' + LIVE)
  await ui.click('.live-head button', 'Stop')
  for (const width of [640, 420]) {
    ui.window.setSize(width, 800)
    await ui.paint()
    await ui.fitsWidth()
    await ui.capture('call-page-' + width)
  }
  assert.deepEqual(ui.errors, [])
  ui.window.destroy()
  console.log('Meetings: rows with what is left, search, who spoke with a guess, a name, the call page and giving it to an agent, and a call written down from there passed.')
}

/** No coding agent on this computer: Agents names the ones Togle knows, with the line that installs each, to copy. */
async function checkNoAgents(T, agent) {
  const ui = await open(T, agent, 'settings', 1024)
  await ui.click('.workspace-nav button', 'Agents')
  await ui.wait("document.querySelectorAll('.no-agents-row').length===3")
  assert.deepEqual(await texts(ui, '.no-agents-name strong'), ['Claude Code', 'Codex', 'Hermes'])
  const windows = process.platform === 'win32'
  assert.deepEqual(await texts(ui, '.no-agents-line code'), windows
    ? ['irm https://claude.ai/install.ps1 | iex', 'powershell -ExecutionPolicy ByPass -c "irm https://chatgpt.com/codex/install.ps1 | iex"', 'iex (irm https://hermes-agent.nousresearch.com/install.ps1)']
    : ['curl -fsSL https://claude.ai/install.sh | bash', 'curl -fsSL https://chatgpt.com/codex/install.sh | sh', 'curl -fsSL https://hermes-agent.nousresearch.com/install.sh | bash'], 'the line for this system')
  assert.match(await ui.evaluate("document.querySelector('.no-agents p').textContent"), /New task to install an agent and sign in/)
  assert.equal(await ui.evaluate("document.querySelector('.tasks-head-actions .primary').disabled"), false, 'New task offers guided setup before an agent is installed')
  // The computer's own clipboard is left alone: the page's is a stand-in here.
  await ui.evaluate("Object.defineProperty(navigator.clipboard,'writeText',{value:async text=>{window.__copied=text}})")
  await ui.evaluate("[...document.querySelectorAll('.no-agents-row')][1].querySelector('button.small').click()")
  await ui.wait("[...document.querySelectorAll('.no-agents-row')][1].querySelector('button.small').textContent==='Copied'")
  assert.equal(await ui.evaluate('window.__copied'), windows ? 'powershell -ExecutionPolicy ByPass -c "irm https://chatgpt.com/codex/install.ps1 | iex"' : 'curl -fsSL https://chatgpt.com/codex/install.sh | sh')
  await ui.evaluate("[...document.querySelectorAll('.no-agents-row')][2].querySelector('button.link').click()")
  assert.deepEqual(await ui.calls('openExternal'), [['https://github.com/NousResearch/hermes-agent']])
  for (const width of [1024, 420]) {
    ui.window.setSize(width, 800)
    await ui.paint()
    await ui.fitsWidth()
  }
  await ui.capture('agents-none')
  assert.deepEqual(ui.errors, [])
  ui.window.destroy()
  console.log('Agents with none installed: the three Togle knows, the line that installs each on this system, Copy and their pages passed.')
}

/** What can go wrong at the start of a call: no speech recognition yet, a microphone not allowed, a start that fails. */
async function checkProblems(T, agent) {
  // Without speech recognition on this computer, Write down now leads to where it is set up.
  const setup = await open(T, agent, 'speech', 640)
  await setup.click('.workspace-nav button', 'Meetings')
  await setup.click('.meetings .meetings-top button', 'Write down now')
  await setup.wait("document.activeElement?.id==='settings-speech'")
  assert.ok((await setup.evaluate("document.querySelector('#settings-speech').textContent")).includes('Install'), 'with the way to get it')
  assert.equal(await place(setup), 'Settings')
  assert.deepEqual(await setup.calls('setListening'), [])
  assert.deepEqual(setup.errors, [])
  setup.window.destroy()

  // Real silent streams with a microphone that is not allowed: the call goes on with the call's sound, and says so.
  const installAudio = ui => ui.evaluate(`(async()=>{
    const engine=new AudioContext();await engine.resume();
    const source=engine.createMediaStreamDestination();
    const audio={micAllowed:false,callAllowed:true,micCalls:0,callCalls:0,streams:[],engine};
    const make=()=>{const stream=source.stream.clone();audio.streams.push(stream);return stream};
    Object.defineProperty(navigator.mediaDevices,'getUserMedia',{configurable:true,value:async options=>{
      if(options?.audio?.deviceId?.exact==='fixture-monitor'){audio.callCalls++;if(!audio.callAllowed)throw new Error('Call audio disconnected');return make()}
      audio.micCalls++;if(!audio.micAllowed)throw new Error('Microphone permission denied');return make()
    }});
    Object.defineProperty(navigator.mediaDevices,'getDisplayMedia',{configurable:true,value:async()=>{audio.callCalls++;if(!audio.callAllowed)throw new Error('Call audio disconnected');return make()}});
    Object.defineProperty(navigator.mediaDevices,'enumerateDevices',{configurable:true,value:async()=>/Linux/.test(navigator.userAgent)?[{deviceId:'fixture-monitor',kind:'audioinput',label:'Monitor of Fixture speakers'}]:[]});
    window.audioFixture=audio;
  })()`)
  const audio = await open(T, agent, 'audio', 640)
  await installAudio(audio)
  await audio.click('.workspace-nav button', 'Meetings')
  await writeDown(audio)
  await audio.wait("!!document.querySelector('.live-problem')")
  assert.ok((await audio.evaluate("document.querySelector('.live-problem').textContent")).includes("Togle can't hear your microphone. It still hears the call."))
  assert.deepEqual(await audio.evaluate("[...document.querySelectorAll('.live-sources > span')].map(s=>s.dataset.state)"), ['off', 'on'])
  await audio.capture('microphone-not-allowed')
  await audio.evaluate('window.audioFixture.micAllowed=true')
  await audio.click('.live-problem button', 'Reconnect audio')
  await audio.wait("!document.querySelector('.live-problem')&&document.querySelector('.live-sources > span').dataset.state==='on'")
  assert.equal(await audio.evaluate('window.audioFixture.callCalls'), 1, "the call's sound was not opened again")
  assert.deepEqual(await audio.calls('setListening'), [[true]], 'the call went on')
  await audio.click('.live-head button', 'Stop')
  assert.ok(await audio.evaluate("window.audioFixture.streams.every(s=>s.getTracks().every(t=>t.readyState==='ended'))"), 'every device is let go')
  assert.deepEqual(audio.errors, [])
  await audio.evaluate('window.audioFixture.engine.close()')
  audio.window.destroy()

  // A start that fails says why, lets the devices go, and the next start works.
  const failed = await open(T, agent, 'start-failure', 640)
  await installAudio(failed)
  await failed.evaluate('window.audioFixture.micAllowed=true')
  await failed.click('.workspace-nav button', 'Meetings')
  await writeDown(failed)
  await failed.wait("[...document.querySelectorAll('.notice')].some(e=>e.textContent.includes('Call service could not start'))")
  assert.equal(await failed.evaluate(LIVE), null)
  assert.ok(await failed.evaluate("window.audioFixture.streams.every(s=>s.getTracks().every(t=>t.readyState==='ended'))"))
  await writeDown(failed)
  await failed.wait('!!' + LIVE)
  await failed.click('.live-head button', 'Stop')
  assert.deepEqual((await failed.calls('setListening')).map(args => args[0]), [true, false, true, false])
  assert.deepEqual(failed.errors, [])
  await failed.evaluate('window.audioFixture.engine.close()')
  failed.window.destroy()
  console.log('Problems: no speech recognition yet, a microphone not allowed and reconnected, and a start that fails passed.')
}

/** A noisy room: after the call, what the microphone picked up, and both ways to stop it. */
async function checkNoisyCall(T, agent) {
  for (const width of [640, 1024]) {
    const ui = await open(T, agent, 'noisy-call', width)
    await ui.click('.workspace-nav button', 'Meetings')
    await writeDown(ui)
    await ui.wait('!!' + LIVE)
    assert.equal(await ui.evaluate("!!document.querySelector('.studio-mention')"), false, 'nothing about Togle Studio during a call')
    await ui.click('.live-head button', 'Stop')
    // One line on the call's page, with one button, as the design has it.
    await ui.wait("!!document.querySelector('.meeting-detail .studio-mention')")
    assert.equal(await ui.evaluate("document.querySelector('.studio-mention > span').textContent"), 'Your microphone picked up room noise for 3 of 10 minutes.')
    assert.equal(await ui.evaluate("document.querySelector('.studio-mention button').textContent"), 'See Studio')
    assert.equal(await ui.evaluate("document.querySelectorAll('.studio-mention button').length"), 1)
    assert.equal((await ui.calls('noiseMeasured'))[0][0].sample, undefined, 'the audio stays in the window: main gets levels only')
    await ui.fitsWidth()
    await ui.capture('noisy-call-' + width)
    await ui.click('.studio-mention button', 'See Studio')
    assert.deepEqual(await ui.calls('openMicrophonePage'), [['after-call']], 'not installed: its page, tagged with where it came from')
    // Another call's page does not say it.
    await ui.click('.workspace-nav button', 'Meetings')
    await ui.click('.meeting-row', 'Open call: Acme renewal')
    await ui.wait("!!document.querySelector('.meeting-detail .call-detail-tabs')")
    assert.equal(await ui.evaluate("!!document.querySelector('.studio-mention')"), false)
    assert.deepEqual(ui.errors, [])
    ui.window.destroy()
  }
  console.log('Noisy room: one line on the call page after the call, with one link, passed.')
}

/** F8 Show's overlay: drag over a part, draw on it, Save; the picture is that part at the screen's own size. Esc leaves it. */
async function checkShow(T, agent) {
  const ui = await open(T, agent, 'show', 800, 600, 'show')
  await ui.wait("document.querySelector('.show-shot')?.complete===true")
  const selected = "document.querySelector('.show-tools [aria-pressed=true]').textContent"
  assert.equal(await ui.evaluate(selected), 'Crop')
  assert.equal(await ui.evaluate("document.querySelector('#show-voice-hint').innerText.trim()"), 'Speak while you draw.')
  const pointer = (type, x, y) => ui.evaluate(`document.querySelector('.show').dispatchEvent(new PointerEvent(${JSON.stringify(type)},{clientX:${x},clientY:${y},button:0,pointerId:1,bubbles:true}))`)
  await pointer('pointerdown', 50, 50)
  await pointer('pointerup', 52, 52)
  assert.equal(await ui.evaluate(selected), 'Crop', 'a click leaves Crop ready')
  await pointer('pointerdown', 100, 100)
  await pointer('pointermove', 300, 250)
  await pointer('pointerup', 300, 250)
  await ui.wait("!!document.querySelector('.show-part')")
  assert.deepEqual(await ui.evaluate("(()=>{const s=document.querySelector('.show-part').style;return [s.left,s.top,s.width,s.height]})()"), ['100px', '100px', '200px', '150px'])
  assert.equal(await ui.evaluate(selected), 'Arrow')
  await pointer('pointerdown', 120, 135)
  await pointer('pointerup', 240, 135)
  assert.equal(await ui.evaluate("document.querySelector('.show-ink path')?.getAttribute('stroke')"), '#e03131', 'the first annotation after cropping is a red arrow')
  await ui.click('.show-tools button', 'Circle')
  await pointer('pointerdown', 125, 110)
  await pointer('pointerup', 155, 124)
  assert.equal(await ui.evaluate("document.querySelector('.show-ink ellipse')?.getAttribute('rx')"), '15')
  await ui.click('.show-tools button', 'Draw')
  // Drawn on while talking: a bent line stays as drawn, a loop round something is a box, a straight stroke an arrow.
  const stroke = async points => { await pointer('pointerdown', ...points[0]); for (const point of points.slice(1)) await pointer('pointermove', ...point); await pointer('pointerup', ...points.at(-1)) }
  await stroke([[150, 150], [200, 200], [250, 180]])
  assert.equal(await ui.evaluate("document.querySelectorAll('.show-ink polyline').length"), 1)
  await stroke([[160, 160], [240, 158], [242, 210], [162, 212], [158, 166]])
  assert.deepEqual(await ui.evaluate("(()=>{const r=document.querySelector('.show-ink rect');return r&&[r.getAttribute('x'),r.getAttribute('y'),r.getAttribute('width'),r.getAttribute('height')]})()"), ['158', '158', '84', '54'])
  await stroke([[120, 240], [160, 220], [200, 200]])
  assert.equal(await ui.evaluate("document.querySelectorAll('.show-ink path').length"), 2, 'a freehand straight line also becomes an arrow')
  // A click on the part, then words typed there.
  await pointer('pointerdown', 210, 235)
  await pointer('pointerup', 210, 235)
  for (const key of 'too small') await ui.evaluate(`window.dispatchEvent(new KeyboardEvent('keydown',{key:${JSON.stringify(key)},bubbles:true}))`)
  assert.equal(await ui.evaluate("document.querySelector('.show-typing')?.textContent"), 'too small')
  assert.equal(await ui.evaluate("getComputedStyle(document.querySelector('.show-part')).borderTopStyle"), 'dashed', 'the part in a dashed frame')
  await ui.capture('show')
  const scale = await ui.evaluate('1600/innerWidth')
  await ui.evaluate("window.togleUITest.emit('onShowFinish');window.togleUITest.emit('onShowFinish')")
  await ui.wait("window.togleUITest.calls().some(call=>call.name==='showDone')")
  assert.equal((await ui.calls('showDone')).length, 1)
  const [done] = (await ui.calls('showDone'))[0]
  assert.deepEqual(done.head, [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a], 'a PNG')
  assert.deepEqual([done.width, done.height], [Math.round(200 * scale), Math.round(150 * scale)], "the part chosen, at the screen's own size")
  const saved = nativeImage.createFromBuffer(Buffer.from(done.png, 'base64'))
  assert.deepEqual([...saved.crop({ x: Math.round(80 * scale), y: Math.round(35 * scale), width: 1, height: 1 }).toBitmap()], [49, 49, 224, 255], 'the saved PNG contains the same red arrow as the overlay')
  assert.deepEqual(ui.errors, [])
  ui.window.destroy()

  // A click is not a part: Save then takes the whole screen. Esc leaves it.
  const again = await open(T, agent, 'show', 800, 600, 'show')
  await again.wait("document.querySelector('.show-shot')?.complete===true")
  await again.evaluate("document.querySelector('.show').dispatchEvent(new PointerEvent('pointerdown',{clientX:50,clientY:50,button:0,pointerId:1,bubbles:true}))")
  await again.evaluate("document.querySelector('.show').dispatchEvent(new PointerEvent('pointerup',{clientX:52,clientY:51,button:0,pointerId:1,bubbles:true}))")
  assert.equal(await again.evaluate("!!document.querySelector('.show-part')"), false)
  await again.evaluate("window.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true}))")
  assert.equal((await again.calls('showCancel')).length, 1)
  assert.equal((await again.calls('showDone')).length, 0)
  await again.evaluate("window.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',bubbles:true}))")
  await again.wait("window.togleUITest.calls().some(call=>call.name==='showDone')")
  const [whole] = (await again.calls('showDone'))[0]
  assert.deepEqual([whole.width, whole.height], [1600, 1200], 'the whole screen')
  assert.deepEqual(again.errors, [])
  again.window.destroy()
  console.log('Show: a part dragged out and drawn on, saved at the screen\'s own size; a click takes the whole screen; Esc leaves it passed.')
}

async function checkFirstMinute(T, agent) {
  const fresh = await open(T, agent, 'first-minute-new', 640)
  await fresh.click('.first-minute button', 'New task')
  await fresh.wait("!!document.querySelector('.todo')")
  assert.deepEqual(await fresh.calls('openTaskBox'), [[{}]])
  for (const action of ['installLocalSpeech', 'signInAccount', 'addTodo']) assert.deepEqual(await fresh.calls(action), [])
  assert.deepEqual(fresh.errors, [])
  fresh.window.destroy()

  const found = await open(T, agent, 'first-minute-found', 1024)
  await found.wait("document.querySelector('.first-minute')?.textContent.includes('Review the pull request')")
  await found.click('.first-minute button', 'Open task')
  await found.wait("document.querySelector('.task-title h2')?.textContent.includes('Review the pull request')")
  assert.equal(await found.evaluate('window.togleUITest.settings().firstMinute.done'), true)
  assert.deepEqual(await found.calls('addTodo'), [])
  assert.deepEqual(found.errors, [])
  found.window.destroy()
}

/** Settings on one screen: Keys, Voice, Meetings, Agents, Accounts, Appearance, Updates; the plan or a key instead; Togle Studio. */
async function checkSettings(T, agent) {
  const ui = await open(T, agent, 'settings', 1024)
  await ui.click('.workspace-nav button', 'Settings')
  await ui.wait("!!document.querySelector('#settings-accounts .ai-plan')")
  // Column by column, as they are read and reached with Tab: Keys, Meetings and Accounts in the first, Voice and Agents in the second.
  assert.deepEqual(await texts(ui, '.settings-one section h3'), ['Keys', 'Meetings', 'Accounts', 'Voice', 'Agents', 'Appearance', 'Updates'])
  assert.deepEqual(await texts(ui, '#settings-keys .shortcut-what'), ['Talk', 'Show', 'Task'])
  assert.deepEqual(await texts(ui, '#settings-keys button.keys'), ['F9', 'F8', 'F10'])
  const names = await texts(ui, '#settings-voice .setting > .name')
  assert.deepEqual(names.slice(0, 4), ['Microphone', 'Language', 'Names and terms', 'Clean up what I say'])
  assert.equal(await ui.evaluate(shownChoice('Microphone')), 'System default', 'the system default')
  // A choice is a button with a small arrow, not a field of the system's: it opens Togle's own list, on the choice in use.
  assert.equal(await ui.evaluate("document.querySelectorAll('.settings select').length"), 0, 'no list of the system\'s in Settings')
  assert.equal(await ui.evaluate(shownChoice('Language')), 'English')
  await openChoice(ui, 'Language')
  assert.equal((await texts(ui, '.menu-overlay [role=menuitemradio]'))[0], 'Detected')
  assert.equal(await ui.evaluate("document.activeElement?.textContent.trim()"), 'English', 'the list opens on the language in use')
  assert.deepEqual(await texts(ui, '.menu-overlay [aria-checked=true]'), ['English'], 'and it alone is ticked')
  // A letter goes to the next language that starts with it.
  await ui.evaluate("document.activeElement.dispatchEvent(new KeyboardEvent('keydown',{key:'g',bubbles:true,cancelable:true}))")
  assert.equal(await ui.evaluate("document.activeElement?.textContent.trim()"), 'German')
  await closeChoice(ui)
  // With real presses: the button pressed again closes its list for good (not closed by the press and opened by the click),
  // and a press on the row's name opens nothing, because the row is not the button's label.
  await pressReal(ui, choiceButton('Language'))
  await ui.wait("!!document.querySelector('.menu-overlay')")
  await pressReal(ui, choiceButton('Language'))
  await ui.wait("!document.querySelector('.menu-overlay')")
  await new Promise(resolve => setTimeout(resolve, 300))
  assert.equal(await ui.evaluate("!!document.querySelector('.menu-overlay')"), false, 'the button pressed again closes the list, and it stays closed')
  await pressReal(ui, "[...document.querySelectorAll('#settings-voice .setting .name')].find(n=>n.textContent==='Language')")
  await new Promise(resolve => setTimeout(resolve, 300))
  assert.equal(await ui.evaluate("!!document.querySelector('.menu-overlay')"), false, 'a press on the name of the row opens nothing')
  assert.equal(await ui.evaluate(shownChoice('Language')), 'English', 'and nothing was chosen by any of this')
  const devHomes = rendererProduct === require('../scripts/channels.cjs').channels.dev
  assert.deepEqual(await texts(ui, '.settings .card-note, .settings .setting > .note'), devHomes
    ? ['Dev uses separate sign-ins. Switch to see the sessions you already use in your terminal.'] : [],
    'only Dev explains its terminal profile switch')
  if (devHomes) {
    await ui.click('#settings-agents .setting button','Use terminal profiles')
    await ui.wait("document.querySelector('#settings-agents .setting .note')?.innerText.includes('Restart Togle Dev')")
    await ui.click('#settings-agents .setting button','Undo')
    await ui.wait("document.querySelector('#settings-agents .setting .note')?.innerText.includes('Dev uses separate sign-ins')")
  }
  if (process.platform === 'win32') assert.deepEqual(await texts(ui, '#settings-meetings .setting > .name'), ['Zoom, Meet, Teams, Other calls', 'Remembered voices'], 'the call apps the design names, together while Togle does the same in each')
  assert.equal(await ui.evaluate("document.querySelector('#settings-meetings .setting:last-of-type .choice')?.textContent"), 'None')
  assert.ok(await ui.evaluate("(()=>{const s=document.querySelector('.sets');return s.scrollHeight<=innerHeight})()"), 'the groups fit on one screen')
  await ui.capture('settings')

  // Names and terms open where they are, and close again.
  const valueOf = (group, name) => "[...document.querySelectorAll('" + group + " .setting')].find(r=>r.querySelector('.name')?.textContent===" + JSON.stringify(name) + ").querySelector('.choice')"
  await ui.evaluate(valueOf('#settings-voice', 'Names and terms') + '.click()')
  await ui.wait("!!document.querySelector('#settings-voice .vocabulary-editor')")
  assert.equal(await ui.evaluate("getComputedStyle(document.querySelector('#settings-voice .setting-detail:has(.vocabulary-editor)')).borderWidth"), '1px', 'Names and terms has a border on all four sides')
  await ui.click('#settings-voice button', 'Done')
  // Remembered voices: nobody until it is turned on.
  await ui.evaluate(valueOf('#settings-meetings', 'Remembered voices') + '.click()')
  await ui.wait("!!document.querySelector('.remembered-people [role=switch]')")
  assert.equal(await ui.evaluate("getComputedStyle(document.querySelector('.remembered-people')).borderWidth"), '1px', 'Remembered voices has a border on all four sides')
  assert.equal(await ui.evaluate("document.querySelector('.remembered-people [role=switch]').checked"), false)
  await ui.evaluate("document.querySelector('.remembered-people [role=switch]').click()")
  await ui.wait('window.togleUITest.settings().assist.rememberVoices===true')
  if (process.platform === 'win32') {
    await pickChoice(ui, 'When a call starts in Zoom, Meet, Teams, Other calls', 'Never')
    await ui.wait("window.togleUITest.settings().meetings.apps.zoom==='never'")
  }

  // The AI plan: one sign-in, or a key from another service instead.
  assert.equal(await ui.evaluate("document.querySelector('.ai-plan .control button')?.textContent"), 'Sign in with ChatGPT')
  assert.ok((await ui.evaluate("document.querySelector('.ai-plan-other').textContent")).includes('No ChatGPT plan? Use a key from Claude, Gemini, Grok, Kimi or any other.'))
  await ui.click('.ai-plan-other button', 'Use a key')
  await ui.wait("!!document.querySelector('form.ai-key-form')")
  await openChoice(ui, 'Service')
  assert.deepEqual(await texts(ui, '.menu-overlay [role=menuitemradio]'), ['Claude', 'Gemini', 'Grok', 'Kimi', 'Another service'])
  await closeChoice(ui)
  assert.equal(await ui.evaluate("!!document.querySelector('form.ai-key-form')"), true, 'Escape closed the list of services, not the dialog under it')
  assert.equal(await ui.evaluate(shownChoice('Service')), 'Claude', 'Claude first: there is no Claude sign-in, so a key from Anthropic is how Claude is used')
  await ui.fill('.ai-key-form input[aria-label=Key]', 'fictional-claude-key')
  await ui.click('.ai-key-form button', 'Use this key')
  await ui.wait("document.querySelector('.ai-plan .control button')?.textContent==='Claude · key'")
  const [added] = (await ui.calls('addApiConnection')).map(args => args[0])
  assert.deepEqual({ ...added, key: added.key ? 'given' : 'none' }, { kind: 'anthropic', label: 'Claude', baseUrl: '', model: '', key: 'given' }, "Anthropic's own API: no address to give")
  const ai = await ui.evaluate('window.togleUITest.settings().ai')
  assert.deepEqual(Object.values(ai.tasks).map(task => task.model), ['claude-haiku-5-5', 'claude-haiku-5-5', 'claude-haiku-5-5', 'claude-haiku-5-5'], 'every job uses one model of the service, the quick and cheap one: Haiku for Claude')
  assert.equal(await ui.evaluate('window.togleUITest.settings().provider'), 'compat')
  await ui.capture('settings-key')
  // Another service's key replaces it: Gemini, at its own OpenAI-compatible address.
  await ui.evaluate("document.querySelector('.ai-plan').scrollIntoView({ block: 'center' })")
  await ui.paint()
  await ui.click('.ai-plan .control button', 'Manage the AI key')
  await ui.click('.menu-item, [role=menuitem]', 'Use a different key')
  await ui.wait("!!document.querySelector('form.ai-key-form')")
  await pickChoice(ui, 'Service', 'Gemini')
  await ui.fill('.ai-key-form input[aria-label=Key]', 'fictional-gemini-key')
  await ui.click('.ai-key-form button', 'Use this key')
  await ui.wait("document.querySelector('.ai-plan .control button')?.textContent==='Gemini · key'")
  const keys = (await ui.calls('addApiConnection')).map(args => args[0])
  assert.deepEqual({ ...keys.at(-1), key: keys.at(-1).key ? 'given' : 'none' }, { kind: 'compatible', label: 'Gemini', baseUrl: 'https://generativelanguage.googleapis.com/v1beta/openai', model: '', key: 'given' })
  assert.equal((await ui.calls('removeApiConnection')).length, 1, 'the Claude key it replaced is forgotten')
  // Signing in with ChatGPT makes the plan the AI again. (A menu opens only on a button in sight.)
  await ui.evaluate("document.querySelector('.ai-plan').scrollIntoView({ block: 'center' })")
  await ui.paint()
  await ui.click('.ai-plan .control button', 'Manage the AI key')
  await ui.click('.menu-item, [role=menuitem]', 'Sign in with ChatGPT instead')
  await ui.wait("document.querySelector('.ai-plan .control button')?.textContent.startsWith('ChatGPT · signed in')")
  assert.equal(await ui.evaluate('window.togleUITest.settings().ai'), null)
  assert.equal(await ui.evaluate('window.togleUITest.settings().provider'), 'chatgpt')

  // Adding AI connections for Geni must leave the user's default alone.
  await ui.click('.ai-connections button', 'Manage AI connections')
  const manage = async label => {
    await ui.evaluate("document.querySelector('.ai-connection-list').scrollIntoView({ block: 'center' })")
    await ui.paint()
    await ui.click('.ai-connection-list button', 'Manage ' + label)
  }
  const action = label => ui.click('.menu-item, [role=menuitem]', label)
  await ui.click('.ai-connection-list button', 'Add ChatGPT')
  await ui.fill('.ai-profile-form input', 'Company')
  await ui.click('.ai-profile-form button', 'Continue to ChatGPT')
  await ui.wait("document.querySelector('.ai-connection-list')?.textContent.includes('Company')")
  assert.equal(await ui.evaluate("document.querySelector('.ai-plan .control button')?.textContent"), 'ChatGPT · signed in')
  await ui.click('.ai-connection-list button', 'Add API key')
  await ui.fill('.ai-key-form input[aria-label="Connection name"]', 'Personal API')
  await ui.fill('.ai-key-form input[aria-label=Key]', 'fictional-second-key')
  await ui.click('.ai-key-form button', 'Add key')
  await ui.wait("document.querySelector('.ai-connection-list')?.textContent.includes('claude-haiku-5-5')")
  assert.equal(await ui.evaluate("document.querySelector('.ai-plan .control button')?.textContent"), 'ChatGPT · signed in')
  await manage('Company')
  await action('Use as default')
  await ui.wait("document.querySelector('.ai-plan .control button')?.textContent==='Company · signed in'")
  await ui.capture('settings-accounts')
  const previousSize = ui.window.getContentSize()
  ui.window.setContentSize(410, 680)
  await ui.wait('window.innerWidth < 450')
  await ui.evaluate("document.querySelector('.ai-connection-list').scrollIntoView({block:'center'})")
  await ui.paint()
  await ui.capture('settings-accounts-small')
  assert.equal(await ui.evaluate("Array.from(document.querySelectorAll('.ai-connection, .ai-connection-list')).every(e=>e.scrollWidth<=e.clientWidth+1)"), true)
  ui.window.setContentSize(...previousSize)
  await ui.wait('window.innerWidth > 900')
  await manage('Personal API')
  await action('Use as default')
  await ui.wait("document.querySelector('.ai-plan .control button')?.textContent==='Personal API · key'")
  await manage('ChatGPT')
  await action('Use as default')
  await ui.wait("document.querySelector('.ai-plan .control button')?.textContent==='ChatGPT · signed in'")
  await manage('Company')
  await action('Sign out')
  await ui.wait("document.querySelector('.ai-connection-list')?.textContent.includes('Signed out')")
  await manage('Company')
  await action('Remove')
  await ui.click('.ai-remove button', 'Remove connection')
  await ui.wait("!document.querySelector('.ai-connection-list')?.textContent.includes('Company')")
  await ui.click('.ai-connections > button', 'Manage AI connections')

  // Togle Studio: where it stands and the one thing to do, and one switch for mentioning it.
  assert.equal(await ui.evaluate("!!document.querySelector('.studio-row .setting-value')"), false, 'not installed: only its one button')
  await ui.click('.studio-row button', 'See Togle Studio')
  assert.deepEqual(await ui.calls('openMicrophonePage'), [['settings']])
  // When Studio is installed, Open Studio starts it and reports a launch error on its row.
  const opened = (await ui.calls('showMicrophone')).length
  await ui.evaluate("window.togleUITest.microphone({ installed: true, running: false })")
  await ui.wait("document.querySelector('.studio-row .setting-value')?.textContent==='Installed · not running'")
  const cannot = "Togle couldn't start Togle Studio. Open it from your apps, then try again."
  await ui.evaluate(`window.togleUITest.failNextShowMicrophone(${JSON.stringify(cannot)})`)
  await ui.click('.studio-row button', 'Open Studio')
  await ui.wait("!!document.querySelector('.studio-row + .error')")
  assert.equal(await ui.evaluate("document.querySelector('.studio-row + .error').textContent"), cannot, 'the reason, without the name of the call it came through')
  assert.equal(await ui.evaluate("document.querySelector('.studio-row + .error').getAttribute('role')"), 'alert')
  assert.equal(await ui.evaluate("document.querySelector('.studio-row button').textContent"), 'Open Studio', 'the button is back')
  await ui.click('.studio-row button', 'Open Studio')
  await ui.wait("!document.querySelector('.studio-row + .error')")
  assert.equal((await ui.calls('showMicrophone')).length - opened, 2, 'Open asked twice; the second one worked and the line went')
  // Gone again (the program was removed): only its one button.
  await ui.evaluate("window.togleUITest.microphone({ installed: false, running: false })")
  await ui.wait("!document.querySelector('.studio-row .setting-value')")
  const mention ="[...document.querySelectorAll('#settings-accounts .setting')].find(row=>row.querySelector('.name')?.textContent==='Mention Togle Studio').querySelector('[role=switch]')"
  assert.equal(await ui.evaluate(mention + '.checked'), true)
  await ui.evaluate(mention + '.click()')
  await ui.wait('window.togleUITest.settings().microphone.suggestions===false')

  // Agents: Add another agent is a list to pick from (nobody types a command), and the agents added can be edited and removed.
  const agentNames = "[...document.querySelectorAll('#settings-agents .agent-label')].map(name=>name.textContent)"
  const agentControls = name => "[...document.querySelectorAll('#settings-agents .agent-row')].find(row=>row.querySelector('.agent-label')?.textContent===" + JSON.stringify(name) + ").querySelector('.control').innerText.replace(/\\s+/g,' ').trim()"
  await ui.evaluate("document.querySelector('#settings-agents').scrollIntoView({ block: 'center' })")
  assert.deepEqual(await texts(ui, '#settings-agents .add-row button'), ['Add another agent'])
  await ui.click('#settings-agents button', 'Add another agent')
  await ui.wait("!!document.querySelector('form.add-agent.pick .agent-choice')")
  // The list as the design draws it: the agents found here, then more from the registry, each a mark, a name, a line about it and Add.
  assert.deepEqual(await texts(ui, 'form.add-agent.pick .tasks-label'), ['Add another agent', 'Found on this computer', 'More agents'])
  assert.deepEqual(await texts(ui, 'form.add-agent.pick .agent-choice b'), ['Gemini CLI', 'Aider', 'goose', 'OpenCode', 'Mistral Vibe'])
  assert.deepEqual(await texts(ui, 'form.add-agent.pick .agent-choice .cut'), ["Google's official CLI for Gemini", 'AI pair programming in your terminal', 'A local, extensible, open source AI agent', 'The open source coding agent', "Mistral's coding agent"])
  assert.equal(await ui.evaluate("document.querySelectorAll('form.add-agent.pick .agent-choice .av').length"), 5, 'each has its mark')
  assert.deepEqual(await ui.evaluate("[...document.querySelectorAll('form.add-agent.pick input')].map(input=>input.type+':'+input.getAttribute('aria-label'))"), ['search:Search agents'], 'one field to type in: a search')
  assert.equal(await ui.evaluate("document.activeElement?.getAttribute('aria-label')"), 'Search agents', 'the keys are in it when the list opens')
  assert.ok((await ui.evaluate("document.querySelector('form.add-agent.pick').textContent")).includes('These start with npx or uvx, which fetch the agent the first time.'), 'what the more agents need')
  assert.equal(await ui.evaluate("document.querySelector('form.add-agent.pick button[aria-label=\"Add Mistral Vibe\"]').disabled"), true, 'one that needs uvx, here without it, cannot be added')
  assert.ok((await ui.evaluate("document.querySelector('form.add-agent.pick button[aria-label=\"Add Mistral Vibe\"]').title")).includes('uv'), 'and says what it needs')
  const rowEnds = "(()=>{const edges=(selector)=>[...document.querySelectorAll('form.add-agent.pick '+selector)].map(e=>Math.round(e.getBoundingClientRect().right));return {rows:edges('.agent-choice'),buttons:edges('.agent-choice > button')}})()"
  const ends = await ui.evaluate(rowEnds)
  assert.equal(new Set(ends.rows).size, 1, 'the rows of both lists end at the same place: ' + JSON.stringify(ends))
  assert.equal(new Set(ends.buttons).size, 1, 'and so do their buttons: ' + JSON.stringify(ends))
  await ui.capture('settings-add-agent')
  // Search: words that all appear in an agent's name or in the line about it, in any order. A list with no match leaves, and its heading with it.
  const searchBox = 'form.add-agent.pick input[aria-label="Search agents"]'
  const submit = "document.querySelector('form.add-agent.pick').requestSubmit()"
  await ui.fill(searchBox, 'google')
  assert.deepEqual(await texts(ui, 'form.add-agent.pick .agent-choice b'), ['Gemini CLI'], 'the line about an agent is searched as well as its name')
  assert.deepEqual(await texts(ui, 'form.add-agent.pick .tasks-label'), ['Add another agent', 'Found on this computer'])
  await ui.fill(searchBox, 'SOURCE open')
  assert.deepEqual(await texts(ui, 'form.add-agent.pick .agent-choice b'), ['goose', 'OpenCode'], 'any order, any case')
  assert.deepEqual(await texts(ui, 'form.add-agent.pick .tasks-label'), ['Add another agent', 'More agents'])
  await ui.fill(searchBox, 'zzzz')
  assert.equal(await ui.evaluate("document.querySelectorAll('form.add-agent.pick .agent-choice').length"), 0)
  assert.ok((await ui.evaluate("document.querySelector('form.add-agent.pick').textContent")).includes('No agent matches “zzzz”.'), 'and it says when nothing does')
  assert.equal(await ui.evaluate("[...document.querySelectorAll('form.add-agent.pick button')].some(button=>button.textContent==='Add by command…')"), true, 'the way to add by command is still there')
  // Enter adds the one agent the search has narrowed the list to, unless it cannot be added here (Mistral Vibe needs uvx).
  const addsBefore = (await ui.calls('addCodingAgent')).length
  await ui.fill(searchBox, 'mistral')
  await ui.evaluate(submit)
  await ui.paint()
  assert.equal((await ui.calls('addCodingAgent')).length, addsBefore, 'Enter adds nothing that cannot be added')
  await ui.fill(searchBox, '')
  assert.equal(await ui.evaluate("document.querySelectorAll('form.add-agent.pick .agent-choice').length"), 5, 'an empty search is the whole list')
  // One found here: Togle gives its command, and how it runs follows from it. The dialog stays, and the agent leaves its list.
  await ui.click('form.add-agent.pick button', 'Add Gemini CLI')
  await ui.wait("(" + agentNames + ").includes('Gemini CLI')")
  assert.deepEqual(await ui.calls('addCodingAgent'), [['Gemini CLI', 'gemini --acp']], 'a name and the command Togle knows for it')
  assert.match(await ui.evaluate(agentControls('Gemini CLI')), /^Edit\s*Remove$/)
  assert.deepEqual(await texts(ui, 'form.add-agent.pick .agent-choice b'), ['Aider', 'goose', 'OpenCode', 'Mistral Vibe'], 'the one added is not offered again')
  // The keys went back to the search when the agent left the list, and the search is empty again: typing narrows the list at once.
  assert.equal(await ui.evaluate("document.activeElement?.getAttribute('aria-label')"), 'Search agents', 'the keys are in the search again')
  assert.equal(await ui.evaluate("document.querySelector('form.add-agent.pick input[aria-label=\"Search agents\"]').value"), '', 'and what was searched is gone')
  await ui.fill(searchBox, 'pair programming')
  await ui.evaluate(submit)
  await ui.wait("(" + agentNames + ").includes('Aider')")
  assert.deepEqual((await ui.calls('addCodingAgent')).at(-1), ['Aider', 'aider'])
  assert.match(await ui.evaluate(agentControls('Aider')), /^Edit\s*Remove$/)
  // One of the more agents: the command that fetches it through npx.
  await ui.click('form.add-agent.pick button', 'Add OpenCode')
  await ui.wait("(" + agentNames + ").includes('OpenCode')")
  assert.deepEqual((await ui.calls('addCodingAgent')).at(-1), ['OpenCode', 'npx -y opencode-ai@1.0.0 acp'])
  assert.match(await ui.evaluate(agentControls('OpenCode')), /^Edit\s*Remove$/)
  assert.deepEqual(await texts(ui, 'form.add-agent.pick .agent-choice b'), ['goose', 'Mistral Vibe'])
  await ui.click('form.add-agent.pick button', 'Close')
  await ui.wait("!document.querySelector('form.add-agent')")
  // Each added agent has Edit and Remove. Removing is as before.
  assert.deepEqual(await texts(ui, '#settings-agents .agent-row .quiet-action'), ['Edit', 'Remove', 'Edit', 'Remove', 'Edit', 'Remove'])
  for (const [name, id] of [['OpenCode', 'acp-opencode'], ['Aider', 'term-aider'], ['Gemini CLI', 'acp-gemini-cli']]) {
    await ui.click('#settings-agents button', 'Remove ' + name)
    await ui.wait("!(" + agentNames + ").includes(" + JSON.stringify(name) + ")")
    assert.deepEqual((await ui.calls('removeCodingAgent')).at(-1), [id])
  }
  // Removed, they are offered again. The list as it was when it was closed shows at once while the list is asked for again (slow here),
  // and the fresh one replaces it.
  await ui.evaluate("window.togleUITest.slow('agentCatalog', 1500)")
  await ui.click('#settings-agents button', 'Add another agent')
  assert.ok((await ui.evaluate("document.querySelectorAll('form.add-agent.pick .agent-choice').length")) > 0, 'the last list is there at once, not "Looking for agents…"')
  await ui.wait("document.querySelectorAll('form.add-agent.pick .agent-choice').length===5")
  await ui.evaluate("window.togleUITest.slow('agentCatalog', 0)")
  assert.deepEqual(await texts(ui, 'form.add-agent.pick .agent-choice b'), ['Gemini CLI', 'Aider', 'goose', 'OpenCode', 'Mistral Vibe'])
  // Something not listed: a name and a command, under a link. The form says how its words get to it, and how an ACP one is told.
  await ui.click('form.add-agent.pick button', 'Add by command…')
  await ui.wait("!!document.querySelector('form.add-agent:not(.pick) input[aria-label=Command]')")
  assert.equal(await ui.evaluate("document.querySelector('form.add-agent .tasks-label').textContent"), 'Add an agent by its command')
  assert.deepEqual(await texts(ui, 'form.add-agent label.field .field-name'), ['Name', 'Command'])
  const note = await ui.evaluate("document.querySelector('form.add-agent').textContent")
  assert.ok(note.includes('Togle runs it in a terminal of its own, where you see it and answer it. {task} stands for the task\'s words.'), 'how its words get to it')
  assert.ok(note.includes('A command for ACP, such as gemini --acp, is talked to directly'), 'and when it is not a terminal')
  await ui.fill('form.add-agent input[aria-label="Agent name"]', 'Aider')
  await ui.fill('form.add-agent input[aria-label=Command]', 'aider --message {task}')
  await ui.capture('settings-add-terminal-agent')
  await ui.click('form.add-agent button', 'Add')
  await ui.wait("(" + agentNames + ").includes('Aider') && !document.querySelector('form.add-agent')")
  assert.deepEqual((await ui.calls('addCodingAgent')).at(-1), ['Aider', 'aider --message {task}'])
  assert.match(await ui.evaluate(agentControls('Aider')), /^Edit\s*Remove$/)
  // Edit: its command, and only that. The name stays, Save waits for a change, and a command that would run it the other way is refused.
  await ui.click('#settings-agents button', 'Edit Aider')
  await ui.wait("!!document.querySelector('form.edit-agent')")
  assert.equal(await ui.evaluate("document.querySelector('form.edit-agent .tasks-label').textContent"), 'Edit Aider')
  assert.equal(await ui.evaluate("document.querySelector('form.edit-agent .field-fixed').textContent"), 'Aider', 'the name is shown, and is not a field')
  assert.equal(await ui.evaluate("document.querySelector('form.edit-agent input[aria-label=Command]').value"), 'aider --message {task}', 'its command as it is now')
  assert.equal(await ui.evaluate("[...document.querySelectorAll('form.edit-agent button')].find(button=>button.textContent==='Save').disabled"), true, 'nothing changed: nothing to save')
  await ui.capture('settings-edit-agent')
  await ui.fill('form.edit-agent input[aria-label=Command]', 'aider --acp')
  await ui.click('form.edit-agent button', 'Save')
  await ui.wait("!!document.querySelector('form.edit-agent .error')")
  assert.match(await ui.evaluate("document.querySelector('form.edit-agent .error').textContent"), /Remove it and add it again with that command/, 'the reason, as the main process gives it')
  assert.equal(await ui.evaluate("document.querySelector('form.edit-agent .error').getAttribute('role')"), 'alert')
  assert.equal(await ui.evaluate("!!document.querySelector('form.edit-agent')"), true, 'the form stays, with what was typed')
  await ui.fill('form.edit-agent input[aria-label=Command]', 'aider --yes --message {task}')
  await ui.click('form.edit-agent button', 'Save')
  await ui.wait("!document.querySelector('form.edit-agent')")
  assert.deepEqual(await ui.calls('editCodingAgent'), [['term-aider', 'aider --acp'], ['term-aider', 'aider --yes --message {task}']])
  await ui.click('#settings-agents button', 'Edit Aider')
  await ui.wait("document.querySelector('form.edit-agent input[aria-label=Command]')?.value==='aider --yes --message {task}'")
  await ui.click('form.edit-agent button', 'Cancel')
  await ui.wait("!document.querySelector('form.edit-agent')")
  assert.equal((await ui.calls('editCodingAgent')).length, 2, 'Cancel changes nothing')
  await ui.click('#settings-agents button', 'Remove Aider')
  await ui.wait("!(" + agentNames + ").includes('Aider')")
  // The registry's real length, a few dozen: its list scrolls in its own box, the dialog keeps its size, its buttons can be reached, and
  // the rows end where the short list's do. In a narrow window nothing is wider than the window.
  await ui.evaluate("window.togleUITest.catalogMany(true)")
  const windowSize = ui.window.getSize()
  for (const [width, height] of [windowSize, [420, 800]]) {
    ui.window.setSize(width, height)
    await ui.paint()
    await ui.click('#settings-agents button', 'Add another agent')
    await ui.wait("document.querySelectorAll('form.add-agent.pick .agent-choice').length>20")
    const long = await ui.evaluate("(()=>{const list=[...document.querySelectorAll('form.add-agent.pick .agent-choices')].at(-1),close=[...document.querySelectorAll('form.add-agent.pick button')].find(b=>b.textContent==='Close').getBoundingClientRect();return {scrolls:list.scrollHeight>list.clientHeight,listHeight:Math.round(list.clientHeight),windowHeight:innerHeight,closeBottom:Math.round(close.bottom),ends:" + rowEnds + "}})()")
    assert.equal(long.scrolls, true, 'a long list scrolls in its own box: ' + JSON.stringify(long))
    assert.ok(long.listHeight <= 17 * 16, 'and it has a height of its own: ' + JSON.stringify(long))
    assert.ok(long.closeBottom <= long.windowHeight, 'Close can be reached without scrolling the dialog: ' + JSON.stringify(long))
    assert.equal(new Set(long.ends.rows).size, 1, 'the rows of both lists end at the same place, scrolling or not: ' + JSON.stringify(long.ends))
    assert.equal(new Set(long.ends.buttons).size, 1, 'and so do their buttons: ' + JSON.stringify(long.ends))
    await ui.fitsWidth()
    await ui.capture('settings-add-agent-many-' + width)
    await ui.evaluate("document.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true,cancelable:true}))")
    await ui.wait("!document.querySelector('form.add-agent')")
  }
  ui.window.setSize(windowSize[0], windowSize[1])
  await ui.paint()
  await ui.evaluate("window.togleUITest.catalogMany(false)")
  // Offline, the registry of more agents is not there: what is found here is listed, and the link to a command stays.
  await ui.evaluate("window.togleUITest.catalogOffline(true)")
  await ui.click('#settings-agents button', 'Add another agent')
  await ui.wait("document.querySelectorAll('form.add-agent.pick .agent-choice').length===2")
  assert.deepEqual(await texts(ui, 'form.add-agent.pick .agent-choice b'), ['Gemini CLI', 'Aider'])
  assert.ok((await ui.evaluate("document.querySelector('form.add-agent.pick').textContent")).includes('The list of more agents could not be loaded.'), 'it says so')
  assert.equal(await ui.evaluate("[...document.querySelectorAll('form.add-agent.pick button')].some(button=>button.textContent==='Add by command…')"), true)
  await ui.capture('settings-add-agent-offline')
  // A dialog takes its Escape from the page's document, not from the window (that one is for Togle's lists).
  await ui.evaluate("document.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true,cancelable:true}))")
  await ui.wait("!document.querySelector('form.add-agent')")
  await ui.evaluate("window.togleUITest.catalogOffline(false)")
  for (const width of [640, 420]) {
    ui.window.setSize(width, 800)
    await ui.paint()
    await ui.fitsWidth()
    await ui.capture('settings-' + width)
  }
  assert.deepEqual(ui.errors, [])
  ui.window.destroy()
  console.log('Settings: Keys, Voice, Meetings, Agents and Accounts on one screen, names and terms, remembered voices, a call app, the ChatGPT sign-in and a Gemini key instead, Togle Studio and its mentions, and narrow sizes passed.')
}

/** Meeting notes in Markdown: what it can hold, links that open outside, code to copy, and nothing that loads or runs. */
// A call's notes in cards: the lead, then a card for each section with its kind, the times in them as chips, and who took each item
// first under To do; a column more as the window has room, and nothing out of the window at 420.
async function checkProBeta(T, agent) {
  const ui = await open(T, agent, 'pro-beta')
  await ui.click('.shell-settings', 'Settings')
  const accounts = '#settings-accounts'
  const signIn = async email => {
    await ui.click(`${accounts} button`, 'Sign in to your Togle account')
    await ui.fill('form input[type="email"]', email)
    await ui.click('form button', 'Email me a code')
    await ui.fill('form input[aria-label="Code from the email"]', '123456')
    await ui.click('form button', 'Sign in')
  }
  await signIn('approved@example.test')
  await ui.wait("document.querySelector('#settings-accounts')?.innerText.includes('Beta access')")
  assert.deepEqual(await ui.calls('togleProBetaAccess'), [['approved@example.test']])
  assert.deepEqual(await ui.calls('proWaitlist'), [])
  await ui.click(`${accounts} button`, 'Togle account')
  await ui.click('[role="menuitem"]', 'Sign out')
  await signIn('other@example.test')
  await ui.wait("document.querySelector('#settings-accounts')?.innerText.includes('Join waitlist')")
  assert.deepEqual(await ui.calls('proWaitlist'), [['other@example.test', 'status']])
  ui.window.destroy()
}

async function checkNotesCards(T, agent) {
  for (const [width, columns] of [[420, 1], [1024, 2], [1600, 3]]) {
    const ui = await open(T, agent, 'meeting-notes', width)
    await ui.click('.workspace-nav button', 'Meetings')
    await ui.click('.meeting-row', 'Open call: Acme renewal')
    await ui.wait("document.querySelectorAll('.notes-section').length===4")
    assert.equal(await ui.evaluate("document.querySelector('.notes-lead').textContent"), 'The team agreed on two plans and on who sends what.', 'the lead, with no title over it (the page has the call’s name)')
    assert.deepEqual(await ui.evaluate("[...document.querySelectorAll('.notes-section')].map(s=>[s.dataset.kind,s.querySelector('.notes-heading').textContent])"), [['marked', 'Marked'], ['decided', 'Decided'], ['todo', 'To do'], ['open', 'Open questions']])
    assert.equal(await ui.evaluate("document.querySelectorAll('.notes-section .md-time').length"), 6, 'every time they cite is a chip')
    assert.deepEqual(await ui.evaluate("[...document.querySelectorAll('.notes-section .md-time')].map(t=>t.textContent)"), ['2:14', '12:38', '18:40', '21:05', '22:11', '9:30'])
    assert.deepEqual(await ui.evaluate("[...document.querySelectorAll('.notes-section[data-kind=todo] li > strong:first-child')].map(s=>s.textContent)"), ['You', 'Marta'], 'who took each item, first')
    assert.equal(await ui.evaluate("document.querySelector('.notes-section[data-kind=todo] li').textContent.includes('Send the pricing table to Marta by Friday.')"), true, 'and what they took')
    assert.equal(await ui.evaluate("[...document.querySelectorAll('.notes-section')].every(s=>getComputedStyle(s).marginBottom==='0px')"), true, 'no space under a card but the grid’s')
    const tops = await ui.evaluate("[...document.querySelectorAll('.notes-section')].map(s=>Math.round(s.getBoundingClientRect().top))")
    assert.equal(new Set(tops.slice(0, 3)).size === 1 ? 3 : new Set(tops.slice(0, 2)).size === 1 ? 2 : 1, columns, 'columns by the room the notes have')
    await ui.fitsWidth()
    if (width === 1024) await ui.capture('notes-cards')
    // The text of the notes is what is shared and exported, as it was written.
    assert.deepEqual(ui.errors, [])
    ui.window.destroy()
  }
  console.log('Notes in cards: the lead, a card for each section by kind, the times as chips, who took each item first, one to three columns, and nothing out of the window passed.')
}

async function checkRichText(T, agent) {
  const samples = require('./rich-text-fixtures.cjs')
  for (const width of [420, 960]) {
    const ui = await open(T, agent, 'rich-text', width)
    await ui.click('.workspace-nav button', 'Meetings')
    await ui.click('.meeting-row', 'Open call: Acme renewal')
    const md = "document.querySelector('.meeting-detail .call-detail-content .md')"
    const all = selector => '[...' + md + '.querySelectorAll(' + JSON.stringify(selector) + ')]'
    await ui.wait('!!' + md + "?.querySelector('table')")
    assert.equal(await ui.evaluate("document.querySelector('.meeting-detail .notes-heading').textContent"), 'Release review')
    assert.equal(await ui.evaluate(md + ".querySelector('ol').start"), 3)
    assert.deepEqual(await ui.evaluate(all('input[type=checkbox]') + '.map(box=>({checked:box.checked,disabled:box.disabled}))'), [{ checked: true, disabled: true }, { checked: false, disabled: true }])
    assert.equal(await ui.evaluate(all('blockquote') + '.length'), 1)
    assert.equal(await ui.evaluate(all('img,script') + '.length'), 0)
    assert.equal(await ui.evaluate(all('a') + ".some(a=>/javascript:|file:/.test(a.getAttribute('href')))"), false)
    assert.ok(await ui.evaluate(md + ".textContent.includes('Café · 你好 · 한국어')"))
    assert.ok(await ui.evaluate(md + ".textContent.includes('items[0]')&&" + md + ".textContent.includes('[99]')"))
    await ui.evaluate(all('a') + ".find(a=>a.textContent==='SOH-123: OAuth callback').click()")
    assert.equal((await ui.calls('openExternal')).at(-1)[0], 'https://example.com/browse/SOH-123?view=detail&from=meeting')
    await ui.evaluate(all('a') + ".find(a=>a.getAttribute('href').startsWith('mailto:')).click()")
    assert.equal((await ui.calls('openExternal')).at(-1)[0], 'mailto:team@example.com')
    await ui.evaluate("Object.defineProperty(navigator,'clipboard',{configurable:true,value:{writeText:async text=>{window.__richCopied=text}}})")
    await ui.click('.meeting-detail .code-block button', 'Copy')
    assert.equal(await ui.evaluate('window.__richCopied'), samples.code)
    assert.equal(await ui.evaluate(md + ".querySelector('pre code').textContent"), samples.code)
    assert.ok(await ui.evaluate("[...document.querySelectorAll('.meeting-detail .md,.meeting-detail .md-table,.meeting-detail .code-block')].every(el=>el.getBoundingClientRect().right<=innerWidth-6)"), 'the notes fit the window')
    await ui.fitsWidth()
    await ui.capture('rich-notes-' + width)
    assert.deepEqual(ui.remoteRequests, [], 'notes never load a picture from the web')
    assert.equal(await ui.evaluate('window.__richTextAttack'), undefined)
    assert.deepEqual(ui.errors, [])
    ui.window.destroy()
  }
  console.log('Notes in Markdown: headings, lists, tasks, quotes, a table, links that open outside, exact code copy, and nothing loaded or run at 420 and 960 px passed.')
}

app.whenReady().then(async () => {
  try {
    const T = await import(pathToFileURL(path.join(__dirname, '.build/togle.mjs')).href)
    const store = new T.AgentStore(async () => '')
    await store.load()
    const agent = store.list()[0]
    if (process.argv.includes('--geni') || process.argv.includes('--geni-setup')) {
      await require('./geni-start.cjs')({ T, agent, open })
      if (process.argv.includes('--geni')) await require('./geni-ui.cjs')({ T, agent, open, confirmNotes })
      clearTimeout(timeout)
      app.exit(0)
      return
    }
    await checkDesktopMeetings(T, agent)
    await checkMeetingAccountAndRemoval(T, agent)
    await checkMeetingReview(T, agent)
    await checkCall(T, agent)
    await checkMeetingConsent(T, agent)
    await checkHandoffBeforeNames(T, agent)
    await checkMeetings(T, agent)
    await checkProblems(T, agent)
    await checkNoisyCall(T, agent)
    await checkNotesCards(T, agent)
    await checkRichText(T, agent)
    await checkSettings(T, agent)
    await checkProBeta(T, agent)
    await checkNoAgents(T, agent)
    await checkFirstMinute(T, agent)
    await checkShow(T, agent)
    clearTimeout(timeout)
    app.exit(0)
  } catch (error) {
    console.error(error.stack)
    app.exit(1)
  }
})
