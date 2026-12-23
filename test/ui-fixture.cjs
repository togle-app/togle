// Isolated, deterministic renderer fixtures. No real credentials, devices, model requests, or exports.
const { contextBridge, webUtils } = require('electron')
const { createHash } = require('node:crypto')

module.exports = function install(fixture) {
  const callbacks = new Map()
  const calls = []
  const clone = value => JSON.parse(JSON.stringify(value))
  const record = (name, args) => calls.push({ name, args })
  const merge = (value, patch) => {
    for (const [key, next] of Object.entries(patch)) value[key] = next && typeof next === 'object' && !Array.isArray(next) ? merge({ ...value[key] }, next) : next
    return value
  }
  const empty = () => ({ facts: [], answers: [], skills: [], updates: [], forget: [] })
  const count = lessons => Object.values(lessons).reduce((sum, list) => sum + list.length, 0)
  let sequence = 0, currentKey = 'current-call', currentInfo
  const transcript = clone(fixture.transcript ?? [])
  let rejectAuto = false, rejectSettings = false, rejectStart = fixture.scenario === 'start-failure'
  let holdClear = false, releaseClear
  let finishSharedRecord = () => {}
  let setReachLink = () => {}
  let releasePhoneAccess = () => {}
  let confirmQueuedReply = () => {}
  let setRemoteTask = () => {}
  let finishCodexLogin = () => {}
  const localSetup = fixture.localSignedOut ? [
    { runner:'claude', name:'Claude Code', installed:true, login:{state:'signed-out'} }
  ] : fixture.localCodex ? [{ runner:'codex', name:'Codex', installed:true, login:{state:'observed',tag:'a'.repeat(32)} }] : []
  let confirmSwitch = false
  let finishLocalSignIn = () => {}
  let releaseRemoteReply = () => {}
  let releaseEarlierHistory = () => {}
  let holdTerminalResponse = () => {}
  let releaseTerminalResponse = () => {}
  let finishFolderCreation = () => {}
  let loseStartReply = () => {}
  let setStartHostOnline = () => {}
  let remoteFolderApproved = false
  let codexWriterBusy = fixture.remoteCodexLogin === 'history-busy'
  let recordRemoteReply = () => {}
  const apiConnections = []
  const emit = (name, value) => {
    if (name === 'onTranscript') transcript.push(clone(value))
    for (const callback of callbacks.get(name) || []) callback(value)
  }
  const api = Object.fromEntries(fixture.names.map(name => [name, name.startsWith('on') ? callback => {
    const listeners = callbacks.get(name) || new Set(); listeners.add(callback); callbacks.set(name, listeners)
    return () => listeners.delete(callback)
  } : async (...args) => { record(name, args); return [] }]))
  // The plan sign-ins: ChatGPT's only. Togle has no Claude sign-in (a Claude API key is a connection, below).
  const subscriptions = [
    { id: 'chatgpt-default', provider: 'chatgpt', label: 'ChatGPT', shared: true, signedIn: fixture.scenario === 'model-settings', email: fixture.scenario === 'model-settings' ? 'personal@example.test' : undefined }
  ]
  let togleEmail, onWaitlist = false
  const proBeta = fixture.scenario === 'pro-beta'
  api.togleAccountState = async () => ({ available: true, ...(proBeta && { beta: true }), ...(togleEmail && { user: { id: togleEmail, email: togleEmail } }) })
  api.togleProBetaAccess = async user => {
    record('togleProBetaAccess', [user])
    return user === 'approved@example.test'
  }
  api.togleAccountSendCode = async email => { record('togleAccountSendCode', [email]) }
  api.togleAccountSignIn = async (email, code) => {
    if (code !== '123456') throw new Error('Invalid code')
    togleEmail = email; emit('onTogleAccountChanged'); return { email }
  }
  api.togleAccountSignOut = async () => { togleEmail = undefined; emit('onTogleAccountChanged') }
  api.proWaitlist = async (user, action) => {
    record('proWaitlist', [user, action])
    if (!togleEmail || user !== togleEmail) throw new Error('Sign in first.')
    if (action !== 'status') onWaitlist = action === 'join'
    return onWaitlist
  }
  api.subscriptionAccounts = async () => clone(subscriptions)
  api.addSubscriptionAccount = async label => {
    const account = { id: 'extra-' + ++sequence, label, provider: 'chatgpt', signedIn: false }
    subscriptions.push(account)
    emit('onAccountsChanged')
    return clone(account)
  }
  api.removeSubscriptionAccount = async id => {
    const index = subscriptions.findIndex(item => item.id === id)
    if (index >= 0) subscriptions.splice(index, 1)
    emit('onAccountsChanged')
  }
  api.signInAccount = async id => { record('signInAccount', [id]); const profile = subscriptions.find(item => item.id === id); profile.signedIn = true; profile.email ||= 'connected@example.test'; emit('onAccountsChanged') }
  api.signOutAccount = async id => { record('signOutAccount', [id]); const profile = subscriptions.find(item => item.id === id); profile.signedIn = false; emit('onAccountsChanged') }
  api.apiConnections = async () => clone(apiConnections)
  api.addApiConnection = async input => { record('addApiConnection', [input]); const connection = { id: 'connection:fixture-' + ++sequence, kind: input.kind, label: input.label, baseUrl: input.baseUrl, model: input.model, hasKey: !!input.key, revision: 1 }; apiConnections.push(connection); emit('onApiConnectionsChanged'); return clone(connection) }
  api.setApiConnectionModel = async (id, revision, model) => {
    const connection = apiConnections.find(item => item.id === id && item.revision === revision)
    connection.model = model
    ++connection.revision
    emit('onApiConnectionsChanged')
    return clone(connection)
  }
  api.removeApiConnection = async id => { record('removeApiConnection', [id]); apiConnections.splice(apiConnections.findIndex(connection => connection.id === id), 1); emit('onApiConnectionsChanged') }
  api.dictationStatus = async () => ({ phase: 'idle' })
  api.toggleDictation = async () => { record('toggleDictation', []); emit('onDictation', {phase:'recording'}) }
  // Togle Studio, the separate app: not installed, unless the scenario has it (installed, running, off; or signed
  // out of it, waiting in its own window for that).
  const signedOut = fixture.scenario === 'togle-microphone-signed-out'
  let microphone = fixture.scenario === 'togle-microphone' || signedOut
    ? { installed: true, running: true, state: { phase: 'off', device: 'Togle Microphone', input: 'USB Headset', systemDefault: false, personalized: true, engine: 'deepfilter', bufferMs: 128, setup: 'ready', ...(signedOut ? { account: 'signed-out' } : {}), version: '0.1.0' } }
    : { installed: false, running: false }
  const microphoneChanged = () => emit('onMicrophone', clone(microphone))
  const microphoneOn = on => ({ ...microphone, state: { ...microphone.state, phase: on ? 'on' : 'off', systemDefault: on } })
  api.microphoneStatus = async () => clone(microphone)
  api.prepareCallMicrophone = async () => {
    record('prepareCallMicrophone', [])
    if (microphone.running && microphone.state.phase === 'off' && microphone.state.account !== 'signed-out' && fixture.settings.microphone?.autoStart !== false) { microphone = { ...microphoneOn(true), forCall: true }; microphoneChanged() }
    return clone(microphone)
  }
  api.turnOnMicrophone = async () => { record('turnOnMicrophone', []); if (!microphone.installed) throw new Error("Togle Studio isn't installed."); microphone = microphoneOn(true); microphoneChanged(); return clone(microphone) }
  // Opening it can fail, as it does when the program is gone: the message comes back the way a main-process error does.
  let showFails = ''
  api.showMicrophone = async page => {
    record('showMicrophone', [page])
    if (showFails) { const failure = showFails; showFails = ''; throw new Error("Error invoking remote method 'microphone:show': Error: " + failure) }
  }
  api.openMicrophonePage = async from => { record('openMicrophonePage', [from]) }
  api.noiseMeasured = async report => { record('noiseMeasured', [report]); return fixture.scenario === 'noisy-call' && fixture.settings.microphone?.suggestions !== false }
  const histories = new Map()
  let rejectHistory = false, rejectNotes = false
  const historyOf = id => histories.get(id) || { enabled: false, entries: [] }
  api.dictationHistory = async id => clone(historyOf(id))
  api.keepDictationHistory = async (id, enabled) => { record('keepDictationHistory', [id, enabled]); const history = { ...historyOf(id), enabled }; histories.set(id, history); return clone(history) }
  const vocabularies = new Map()
  let rejectVocabulary = false
  api.dictationVocabulary = async id => clone(vocabularies.get(id) || { words: [], snippets: [] })
  api.editDictationVocabulary = async (id, edit) => {
    record('editDictationVocabulary', [id, edit])
    if (rejectVocabulary) { rejectVocabulary = false; throw new Error('Vocabulary could not be saved') }
    const value = clone(vocabularies.get(id) || { words: [], snippets: [] })
    value.words = value.words.filter(item => item.id !== edit.id); value.snippets = value.snippets.filter(item => item.id !== edit.id)
    if (edit.kind === 'word') value.words.push({ id: edit.id || 'word-' + ++sequence, word: edit.word, heardAs: edit.heardAs })
    if (edit.kind === 'snippet') value.snippets.push({ id: edit.id || 'snippet-' + ++sequence, phrase: edit.phrase, text: edit.text })
    vocabularies.set(id, value); return clone(value)
  }
  api.voiceStatus = async () => ({ state: 'ready' })
  let remembered = []
  api.rememberedVoices = async () => clone(remembered)
  api.forgetVoice = async id => { record('forgetVoice', [id]); remembered = remembered.filter(person => person.id !== id); emit('onRememberedVoicesChanged') }
  api.renameVoice = async (id, name, identity) => {
    record('renameVoice', [id, name, identity])
    let person
    if (fixture.settings.assist.rememberVoices === true) {
      person = remembered.find(person => person.id === identity)
      if (!person) { person = { id: 'person-' + ++sequence, name, createdAt: Date.now(), updatedAt: Date.now() }; remembered.push(person) }
    }
    for (const line of transcript) if (line.voiceId === id) { line.voiceName = person?.name ?? name; line.voiceNamedBy = 'user'; line.voiceIdentityId = person?.id }
    emit('onTranscriptUpdated', clone(transcript.filter(line => line.voiceId === id)))
    emit('onRememberedVoicesChanged')
    return person ? { state: 'remembered', person: clone(person) } : { state: 'off' }
  }
  const combine = (lines, from, into) => {
    const target = lines.find(line => line.voiceId === into)
    if (!target) throw new Error('Choose a speaker.')
    for (const line of lines) if (line.voiceId === from) { line.voiceId = into; line.voiceName = target.voiceName; line.voiceNamedBy = target.voiceNamedBy }
  }
  api.mergeVoices = async (from, into) => {
    record('mergeVoices', [from, into]); combine(transcript, from, into)
    emit('onTranscriptUpdated', clone(transcript.filter(line => line.voiceId === into)))
  }
  let local = { dev: false, installed: fixture.readyAudio ? ['parakeet'] : [], offer: { gpu: false, engine: 1000000, models: [{ id: 'parakeet', label: 'Parakeet', bytes: 669000000, recommended: true }, { id: 'whisper-turbo', label: 'Whisper large-v3-turbo', bytes: 574000000, recommended: false }, { id: 'whisper-small', label: 'Whisper small', bytes: 190000000, recommended: true }, { id: 'whisper-base', label: 'Whisper base', bytes: 148000000, recommended: false }] } }
  let sessions = fixture.sessions || fixture.agents.map(agent => ({
    version: 1, id: 'history-' + agent.id, agentId: agent.id, agentName: agent.name, startedAt: Date.UTC(2026, 9, 28, 10), endedAt: Date.UTC(2026, 9, 28, 10, 30), status: 'ended', updatedAt: 1000,
    title: agent.name === 'Support' ? 'Webhook support call' : 'Acme renewal', brief: agent.name === 'Support' ? 'Webhook support call' : 'Acme renewal', group: false, frameSession: 'frames-' + agent.id,
    summary: agent.name === 'Support' ? 'Deduplicate webhook events by event ID.' : 'Send the SOC2 report by Tuesday.',
    transcript: [{ id: 'old-them', speaker: 'them', text: 'When is the report due?', at: 1000, end: 2000 }, { id: 'old-me', speaker: 'me', text: 'I will send the report by Tuesday.', at: 3000, end: 4000 }],
    suggestions: [{ id: 'old-reply', kind: 'suggest', question: 'When is the report due?', text: 'Tuesday.', at: 2000 }],
    notes: '', callAnswers: [], learning: { state: 'not-reviewed', pending: empty(), changes: [] }
  }))
  // Notes in Markdown with all it can hold: links that open outside, and a picture and a script that must never load or run.
  if (fixture.richText) Object.assign(sessions[0], { summary: fixture.richText, minutes: { state: 'ready', template: 'concise', revision: 'rich-notes', edited: false } })
  if (fixture.scenario === 'meeting-account') {
    subscriptions[0].signedIn = true
    const call = sessions[0]
    for (const [id, title] of [['other', 'Project planning'], ['spare', 'Spare meeting']]) sessions.push({ ...clone(call), id, title })
    Object.assign(call, { title: 'Angell <> Luka Monthly 1:1', accountId: 'claude-default',
      summary: '## Key points\n- Previous notes. [2:35]\n\n## Open questions\n- Speaker identities are unconfirmed.',
      minutes: { template: 'detailed', revision: 'account-error', state: 'error', error: 'This subscription account is unavailable. Choose an account in the agent’s settings.' },
      transcript: call.transcript.map(line => ({ ...line, voiceId: line.speaker === 'me' ? 'me' : 'voice:1', voiceName: line.speaker === 'me' ? 'Luka' : 'Angell', voiceNamedBy: 'user' })) })
  }
  if (fixture.scenario === 'meeting-review') {
    const call = sessions[0]
    call.title = 'Testing Strategy and Environment Cleanup'
    call.summary = [
      '## Decided', '- Merge the PR. [4:48]', '- Remove the environment. [5:10–6:03]', '',
      '## To do', '- You (speaker labeled “Luka?”, identity tentative): Review the tickets. [1:57–2:54, 4:26]',
      '- You (speaker labeled “Luka?”, identity tentative): Retry merging. [3:34–4:13, 4:46]'
    ].join('\n')
    call.minutes = { state: 'ready', template: 'concise', revision: 'review', edited: false, by: 'chatgpt' }
    call.transcript = Array.from({ length: 140 }, (_, i) => ({
      id: 'review-' + i, text: 'Review item ' + i, at: call.startedAt + i * 3000, end: call.startedAt + i * 3000 + 1900,
      speaker: i % 2 ? 'them' : 'me', voiceId: i % 2 ? 'voice:2' : i ? 'me' : undefined,
      voiceName: i % 2 ? 'Dennis' : 'Luka', voiceNamedBy: i % 2 ? 'user' : 'suggested'
    }))
  }
  // Two calls with voices to confirm after them: one to answer, one to skip.
  if (fixture.scenario === 'confirm-names') {
    const base = sessions[0], line = (id, voiceId, text, at, name, by) => ({ id, speaker: 'them', voiceId, text, at, end: at + 4000, ...(name ? { voiceName: name, voiceNamedBy: by } : {}) })
    const until = Date.now() + 6 * 3600_000
    sessions.unshift(
      { ...clone(base), id: 'confirm-call', title: 'Sprint review', startedAt: Date.now() - 7200_000, endedAt: Date.now() - 3600_000, transcript: [line('c1', 'voice:1', 'Then the API timeline has to move to the end of the month.', 1000), line('c2', 'voice:2', 'I can take the staging logs.', 9000)],
        confirm: { until, voices: [
          { id: 'voice:1', guess: 'Marta', reason: 'Dario said “Marta” just before.', said: 'Then the API timeline has to move to the end of the month.', clip: 'v0', seconds: 5 },
          { id: 'voice:2', said: 'I can take the staging logs.', clip: 'v1', seconds: 4 }] } },
      { ...clone(base), id: 'confirm-skip', title: 'Design check', startedAt: Date.now() - 9000_000, endedAt: Date.now() - 8000_000, transcript: [line('s1', 'voice:1', 'The new header looks right to me.', 1000)],
        confirm: { until, voices: [{ id: 'voice:1', said: 'The new header looks right to me.', clip: 'v0', seconds: 4 }] } })
  }
  if (fixture.scenario === 'large-history') {
    sessions.push(...Array.from({ length: 120 }, (_, index) => ({ ...sessions[0], id: 'older-' + index, title: 'Older call ' + index, transcript: [], suggestions: [] })))
  }
  const summary = session => {
    const { transcript, suggestions, notes, callAnswers, learning, ...info } = session
    return { ...info, lines: transcript.length, replies: suggestions.length, learningState: learning.state, pendingLessons: count(learning.pending), learned: learning.changes.length }
  }
  // What the person did during the call besides listening: told the others, and the moments they marked.
  let flags = { toldOthers: 0, marks: [] }
  const current = () => ({ session: currentInfo, key: currentKey, transcript: clone(transcript), toldOthers: flags.toldOthers, marks: [...flags.marks] })
  api.setToldOthers = told => { record('setToldOthers', [told]); flags = { ...flags, toldOthers: told ? flags.toldOthers || Date.now() : 0 }; emit('onCallFlags', clone(flags)) }
  api.markCall = async () => { record('markCall', []); flags = { ...flags, marks: [...flags.marks, Date.now()] }; emit('onCallFlags', clone(flags)); return [...flags.marks] }
  const capture = () => {
    if (!currentInfo || fixture.settings.assist.rememberCalls === false) return
    const previous = sessions.find(session => session.id === currentKey)
    const value = { version: 1, ...currentInfo, marks: [...flags.marks], title: previous?.customTitle ? previous.title : currentInfo.meeting?.title || previous?.title || 'Untitled call', frameSession: currentKey, updatedAt: Date.now(), brief: '', group: false, transcript: clone(transcript), suggestions: [], notes: '', callAnswers: [], summary: previous?.summary || '', learning: previous?.learning || { state: 'not-reviewed', pending: empty(), changes: [] } }
    sessions = [...sessions.filter(session => session.id !== currentKey), value]
    emit('onCallSessions', { id: currentKey })
  }
  const needSession = id => { const session = sessions.find(session => session.id === id); if (!session) throw new Error('No such call.'); return session }
  const needAgent = id => { const agent = fixture.agents.find(agent => agent.id === id); if (!agent) throw new Error('No such agent.'); return agent }
  api.platform = fixture.platform ?? process.platform
  api.listHotkeys = async () => [{ id: 'dictate', keys: 'F9', defaultKeys: 'F9', label: 'Talk', ok: true }, { id: 'show', keys: 'F8', defaultKeys: 'F8', label: 'Show', ok: true }, { id: 'task', keys: 'F10', defaultKeys: 'F10', label: 'Task', ok: true }]
  api.getSettings = async () => clone(fixture.settings)
  let nextHomes = false
  api.devAgentHomes = async next => {
    record('devAgentHomes', next === undefined ? [] : [next])
    if (typeof next === 'boolean') nextHomes = next
    return {terminal:false,next:nextHomes}
  }
  let update = { phase: 'none', channel: 'stable', current: '0.1.0', canInstallOnQuit: true, ...fixture.update }
  api.updateStatus = async () => clone(update)
  api.checkForUpdates = async () => {
    record('checkForUpdates', [])
    update = { ...update, phase: 'ready', version: update.channel === 'beta' ? '0.1.0-beta.16' : '0.1.1' }
    emit('onUpdate', update)
    return clone(update)
  }
  api.installUpdate = async () => { record('installUpdate', []); return 'cancelled' }
  api.authStatus = async () => ({ signedIn: false })
  api.sttStatus = async () => {
    // No sign-in hears speech: calls are heard by this PC's models (or a speech API, which these flows don't pick).
    const t = fixture.settings.transcription
    const ready = local.installed.length > 0
    // As the app says it: speech recognition missing from this computer isn't a service that "needs" a key.
    return { state: ready ? 'ready' : 'missing', transcriptionLanguage: t.language }
  }
  api.localSpeech = async () => clone(local)
  api.listModels = async sourceId => {
    record('listModels', [sourceId])
    const connection = apiConnections.find(connection => connection.id === sourceId)
    // Anthropic lists its models, the newest first; the others here list one.
    if (connection?.kind === 'anthropic') return ['claude-opus-5-5', 'claude-sonnet-5-5', 'claude-haiku-5-5'].map(id => ({ id, label: id, reasoningLevels: ['low', 'medium', 'high'] }))
    if (connection) return [{ id: connection.model || 'local-fixture', label: connection.model || 'Local fixture' }]
    if (fixture.scenario !== 'model-settings') return [{ id: 'haiku', label: 'Haiku', reasoningLevels: ['low', 'medium', 'high'] }]
    if (sourceId?.startsWith('chatgpt') || subscriptions.find(account => account.id === sourceId)?.provider === 'chatgpt') return [{ id: 'gpt-6-luna', label: 'GPT Luna', reasoningLevels: ['low', 'medium'] }, { id: 'gpt-6.1-sol', label: 'GPT Sol', reasoningLevels: ['low', 'medium', 'high'] }]
    return [{ id: 'opus', label: 'Claude Opus', reasoningLevels: ['low', 'medium', 'high'] }, { id: 'sonnet', label: 'Claude Sonnet', reasoningLevels: ['low', 'medium', 'high'] }, { id: 'haiku', label: 'Claude Haiku', reasoningLevels: ['low', 'medium', 'high'] }]
  }
  api.currentCall = async () => current()
  api.followMeeting = async request => typeof request === 'string' ? { id: request, app: 'teams', mic: 'muted', ended: false, revision: 1 } : null
  api.pauseCallInput = async (speaker, paused, manual) => { record('pauseCallInput', manual ? [speaker, paused, true] : [speaker, paused]) }
  api.clearTranscript = async () => {
    record('clearTranscript', []); if (holdClear) await new Promise(resolve => { releaseClear = resolve })
    flags = { toldOthers: 0, marks: [] }; currentInfo = undefined; currentKey = 'current-call-' + ++sequence; transcript.splice(0); return current()
  }
  api.callSessions = async () => { record('callSessions', []); return clone(sessions.map(summary)) }
  api.callSession = async id => { record('callSession', [id]); return clone(sessions.find(session => session.id === id) || null) }
  api.generateCallNotes = async (id, template, revision, sourceId) => {
    record('generateCallNotes', sourceId ? [id, template, revision, sourceId] : [id, template, revision]); const session = needSession(id)
    if (session.minutes?.revision !== revision) throw new Error('These notes changed')
    if (rejectNotes) { rejectNotes = false; throw new Error('Notes could not be generated') }
    session.summary = '## Decisions\nThe report is due Tuesday. [0:03]\n\n## Action items\nSend the report. Owner not assigned. [0:03]'
    session.minutes = { state: 'ready', template, revision: 'minutes-' + ++sequence, sourceId: sourceId ?? session.minutes?.sourceId, edited: false, by: 'chatgpt' }
    emit('onCallSessions', { id }); return clone(session)
  }
  api.saveCallNotes = async (id, revision, text) => {
    record('saveCallNotes', [id, revision, text]); const session = needSession(id)
    if (session.minutes?.revision !== revision) throw new Error('These notes changed')
    if (rejectNotes) { rejectNotes = false; throw new Error('Notes could not be saved') }
    session.summary = text; session.minutes = { ...session.minutes, state: 'ready', template: session.minutes?.template || 'concise', revision: 'minutes-' + ++sequence, edited: true }
    emit('onCallSessions', { id }); return clone(session)
  }
  api.savePersonalCallNotes = async (id, before, text) => {
    record('savePersonalCallNotes', [id, before, text]); const session = needSession(id)
    if ((session.personalNotes || '') !== before) throw new Error('Your notes changed')
    session.personalNotes = text; emit('onCallSessions', { id }); return clone(session)
  }
  api.confirmSound = async (id, clip) => { record('confirmSound', [id, clip]); return new Float32Array(1600) }
  api.renameCallSpeaker = async (id, voiceId, name) => {
    record('renameCallSpeaker', [id, voiceId, name])
    const session = needSession(id)
    const lines = session.transcript.filter(line => (line.voiceId ?? (line.speaker === 'me' ? 'me' : undefined)) === voiceId)
    if (!lines.length) throw new Error('No such speaker.')
    for (const line of lines) Object.assign(line, { voiceId, voiceName: name, voiceNamedBy: 'user' })
    emit('onCallSessions', { id })
    return clone(session)
  }
  api.confirmAnswer = async (id, voiceId, name) => {
    record('confirmAnswer', [id, voiceId, name]); const session = needSession(id), value = (name || '').trim()
    session.confirm.voices = session.confirm.voices.map(voice => voice.id === voiceId ? { ...voice, answered: value } : voice)
    if (value) for (const line of session.transcript) if (line.voiceId === voiceId) { line.voiceName = value; line.voiceNamedBy = 'user' }
    if (session.confirm.voices.every(voice => voice.answered !== undefined)) session.confirm.closed = Date.now()
    emit('onCallSessions', { id }); return clone(session)
  }
  api.searchCalls = async query => {
    record('searchCalls', [query])
    const words = String(query).toLowerCase().split(/\s+/).filter(Boolean)
    const has = text => words.every(word => text.toLowerCase().includes(word))
    return clone(sessions.filter(session => has(session.title) || has(session.summary) || session.transcript.some(line => has(line.text))).map(session => ({ id: session.id, title: session.title, startedAt: session.startedAt, lines: session.transcript.filter(line => has(line.text)).slice(0, 3).map(line => ({ at: line.at, who: line.voiceName || 'Them', text: line.text })) })))
  }
  // Agents on a call, in memory: the tasks connected to each call, and what giving a call to agents answered.
  const callAgentLists = new Map()
  api.callAgents = async call => { record('callAgents', [call]); return clone(callAgentLists.get(call) ?? { keys: [], sent: {} }) }
  api.setCallAgents = async (call, keys) => { record('setCallAgents', [call, keys]); const next = { keys: [...new Set(keys)], sent: {} }; callAgentLists.set(call, next); emit('onCallAgents', { id: call, agents: next }); return clone(next) }
  api.giveCall = async request => {
    record('giveCall', [request])
    const results = request.tasks.map(key => (fixture.giveFails?.[key] ? { key, ok: false, problem: fixture.giveFails[key] } : { key, ok: true }))
    // A new task that cannot start is a failure under "<agent>:", as main reports it (giveFails('claude:', why) makes one).
    if (request.start) {
      const startKey = request.start.runner + ':'
      results.push(fixture.giveFails?.[startKey] ? { key: startKey, ok: false, problem: fixture.giveFails[startKey] } : { key: request.start.runner + ':newcall', ok: true, title: request.prompt.slice(0, 40) })
    }
    const list = callAgentLists.get(request.call) ?? { keys: [], sent: {} }
    if (request.connect) list.keys = [...new Set([...list.keys, ...results.filter(result => result.ok).map(result => result.key)])]
    for (const result of results) if (result.ok && list.keys.includes(result.key)) list.sent[result.key] = Date.now()
    callAgentLists.set(request.call, list)
    return clone(results)
  }
  api.confirmFinish = async id => { record('confirmFinish', [id]); const session = needSession(id); session.confirm.closed = Date.now(); emit('onCallSessions', { id }); return clone(session) }
  api.mergeCallSpeakers = async (id, from, into) => {
    record('mergeCallSpeakers', [id, from, into]); const session = needSession(id); combine(session.transcript, from, into)
    if (id === currentKey) { combine(transcript, from, into); emit('onTranscriptUpdated', clone(transcript.filter(line => line.voiceId === into))) }
    emit('onCallSessions', { id }); return clone(session)
  }
  api.renameCallSession = async (id, title) => { record('renameCallSession', [id, title]); const session = needSession(id); session.title = title; emit('onCallSessions', { id }); return clone(session) }
  api.deleteCallSession = async id => {
    record('deleteCallSession', [id]); if (needSession(id).status === 'live') throw new Error('End the call first.')
    sessions = sessions.filter(session => session.id !== id)
    if (id === currentKey) { await api.clearTranscript(); emit('onCallReset', current()) }
    emit('onCallSessions', { id })
  }
  api.exportCallSession = async id => { record('exportCallSession', [id]); return 'C:\\exports\\call.md' }
  api.updateSettings = async patch => {
    record('updateSettings', patch)
    if (rejectSettings) { rejectSettings = false; throw new Error('Settings could not be saved') }
    if (rejectAuto && patch.assist?.auto !== undefined) { rejectAuto = false; throw new Error('Settings could not be saved') }
    if (patch.subscriptionAccountId) { const selected = subscriptions.find(item => item.id === patch.subscriptionAccountId); if (selected) patch = { ...patch, provider: selected.provider } }
    fixture.settings = merge(clone(fixture.settings), patch); if ('ai' in patch) fixture.settings.ai = clone(patch.ai); emit('onSettingsChanged', clone(fixture.settings))
    if (patch.transcription || patch.subscriptionAccountId || patch.provider) emit('onSttStatus', await api.sttStatus())
    return clone(fixture.settings)
  }
  api.setListening = async (active, meetingId, quick) => {
    record('setListening', meetingId ? [active, meetingId] : [active]); if (active && rejectStart) { rejectStart = false; throw new Error('Call service could not start') }
    if (active) { currentInfo = { id: currentKey, agentId: fixture.settings.activeAgentId, agentName: needAgent(fixture.settings.activeAgentId).name, startedAt: currentInfo?.startedAt ?? Date.now(), status: 'live', meeting: currentInfo?.meeting }; capture() }
    else if (currentInfo) { currentInfo = { ...currentInfo, status: 'ended', endedAt: Date.now() }; capture() }
    if (fixture.scenario === 'geni' && currentInfo) await require('electron').ipcRenderer.invoke('test:geni-call', active, meetingId, current(), fixture.settings.assist.rememberCalls !== false, quick)
    return clone(currentInfo || null)
  }
  api.installLocalSpeech = async models => { record('installLocalSpeech', models); local = { ...local, installed: models }; emit('onLocalSpeech', clone(local)); emit('onSttStatus', { state: 'ready' }); return clone(local) }
  // The coding agents' tasks (the Tasks screen), in memory so that a test can answer, stop and start them.
  const hour = 3600000
  // When something in a task's conversation was said: so many seconds ago, as an agent's record keeps it.
  const ago = seconds => Date.now() - seconds * 1000
  // (`terminals` is further down: Take over writes into it when it is called, long after both exist.)
  const task = (key, props) => ({ key, runner: key.split(':')[0], id: key.split(':')[1], folder: 'C:\\work\\site', state: 'idle', updatedAt: Date.now(), mine: false, line: '', pending: [], commandsRunning: false, log: [], ...props })
  const runnerTasks = fixture.scenario === 'first-minute-found' ? [task('codex:first', { title: 'Review the pull request' })] : !['tasks', 'geni'].includes(fixture.scenario) ? [] : [
    task('codex:t1', { title: 'Add the status column', folder: 'C:\\work\\api-server', state: 'waiting', updatedAt: Date.now() - 60000, mine: true, line: 'Wants to run npm run migrate',
      pending: [{ id: 'r1', kind: 'command', command: 'npm run migrate', raw: 'npm run migrate', folder: 'C:\\work\\api-server', offersAlways: true, always: 'Always allow commands that start with npm run' }],
      log: [{ id: 1, at: ago(180), kind: 'you', text: 'Add a status column to the orders table.' }, { id: 2, at: ago(172), kind: 'agent', text: 'I will add the column and a migration.' }, { id: 3, at: ago(160), kind: 'command', text: 'git status', status: 'finished' }, { id: 4, at: ago(140), kind: 'files', text: 'Changed 2 files: src/db/orders.ts, migrations/004.sql', paths: ['src/db/orders.ts', 'migrations/004.sql'] }] }),
    task('claude:s5', { title: 'Clean the build folder', folder: 'C:\\work\\website', state: 'waiting', updatedAt: Date.now() - 120000, mine: true, line: 'Wants to run rm -rf build',
      pending: [{ id: 'r2', kind: 'command', command: 'rm -rf build', raw: 'rm -rf build', folder: 'C:\\work\\website', offersAlways: true, always: 'Always allow this command in website', danger: 'It deletes files or folders for good.' }],
      log: [{ id: 5, at: ago(130), kind: 'you', text: 'Clean up the build folder.' }, { id: 6, at: ago(124), kind: 'command', text: 'rm -rf build', status: 'running' }] }),
    task('claude:s2', { title: 'Rebuild the pricing page', folder: 'C:\\work\\website', state: 'working', mine: true, line: 'Running npm test',
      log: [{ id: 7, at: ago(48), kind: 'you', text: 'Rebuild the pricing page with two plans.' }, { id: 8, at: ago(41), kind: 'agent', text: '**Two plans** it is. I will start with the table.' }, { id: 9, at: ago(12), kind: 'command', text: 'npm test', status: 'running' }] }),
    task('claude:s4', { title: 'Write the release notes', folder: 'C:\\work\\notes', state: 'working', pid: 4242, line: 'Working in its own window' }),
    // A task Togle does not run, with its conversation as its agent keeps it: the last turns, and the turns before (`older`).
    task('claude:s3', { title: 'Fix the login redirect', folder: 'C:\\work\\website', updatedAt: Date.now() - 5 * hour, history: {
      older: [{ id: 21, at: ago(5 * 3600 + 1200), kind: 'you', text: 'Where does the login redirect go wrong?' }, { id: 22, at: ago(5 * 3600 + 1180), kind: 'agent', text: 'It drops the `next` parameter.' }],
      entries: [{ id: 23, at: ago(5 * 3600 + 600), kind: 'you', text: 'Fix it, and keep the tests green.' }, { id: 24, at: ago(5 * 3600 + 592), kind: 'agent', text: 'I will change `redirect.ts`.' }, { id: 25, at: ago(5 * 3600 + 570), kind: 'command', text: 'npm test', status: 'failed' }, { id: 26, at: ago(5 * 3600 + 530), kind: 'files', text: 'Changed 1 file: src/redirect.ts', paths: ['src/redirect.ts'], more: 'f26' }, { id: 27, at: ago(5 * 3600 + 500), kind: 'command', text: 'npm test', status: 'finished' }, { id: 28, at: ago(5 * 3600 + 466), kind: 'agent', text: 'Fixed: the redirect keeps `next`. Tests pass.' }],
      details: { 'f26#0': '@@ -10,4 +10,4 @@\n export function redirect(query) {\n-  const next = undefined\n+  const next = query.next\n   return next ?? \'/\'\n }' }
    } }),
    task('codex:t9', { title: 'Port the settings screen', folder: 'C:\\work\\mobile-app', updatedAt: Date.now() - 72 * hour })
  ]
  const runnerView = ({ log, history, progress, ...view }) => view
  if (fixture.yolo) runnerTasks[0].yolo = { enabled: false, version: 'local-mode' }
  const runnerFind = key => { const found = runnerTasks.find(item => item.key === key); if (!found) throw new Error('That task is gone.'); return found }
  const runnerRank = item => item.state === 'waiting' ? 0 : item.state === 'working' ? 1 : 2
  const runnerChanged = () => emit('onRunnersChanged')
  const setLocalCodex = state => {
    const agent = localSetup.find(item => item.runner === 'codex')
    agent.login = state === 'unknown' || state === 'signed-out' ? { state } : { state:'observed', tag:state.repeat(32) }
    delete agent.signingIn
    delete agent.signInFailed
    for (const task of runnerTasks) if (task.runner === 'codex' && task.origin) {
      task.accountChanged = task.origin !== agent.login.tag
      if (!task.accountChanged && task.signedOut) {
        task.state = 'idle'
        delete task.signedOut
      }
    }
    runnerChanged()
  }
  api.cancelCodexSignIn = async runner => {
    record('cancelCodexSignIn', [runner])
    delete localSetup.find(agent => agent.runner === runner).signingIn
    runnerChanged()
  }
  api.continueCodexSession = async (key, expected) => {
    record('continueCodexSession', [key, expected])
    if (!confirmSwitch) return false
    const task = runnerFind(key)
    if (!task.accountChanged || localSetup.find(item => item.runner === task.runner)?.login.tag !== expected) throw new Error('The account changed.')
    Object.assign(task, { mine:true, origin:expected, accountChanged:false, signedOut:false, state:'idle', screen:true })
    runnerChanged()
    return true
  }
  // The task the window has on screen: one that finished is not new once seen, as main has it (titles.ts).
  let onScreen = null
  api.taskOnScreen = key => {
    record('taskOnScreen', [key])
    onScreen = key
    const found = key && runnerTasks.find(item => item.key === key)
    if (found?.fresh) { found.fresh = false; runnerChanged() }
  }
  // The person's own arrangement of the list, in memory, changed as main changes it (task-groups.ts, in short).
  let groups = clone(fixture.groups ?? { made: [], names: {}, placed: {}, folded: [] })
  groups.earlierFolded ??= clone(groups.folded)
  api.taskGroups = async () => clone(groups)
  api.changeTaskGroups = async change => {
    record('changeTaskGroups', [change])
    const next = clone(groups)
    const made = key => next.made.some(group => 'made:' + group.id === key)
    if (change.kind === 'session-visibility') {
      next.visibility ??= {}
      if (change.visibility === 'active') delete next.visibility[change.task]
      else next.visibility[change.task] = change.visibility
    }
    else if (change.kind === 'make' && change.name.trim() && !next.made.some(group => group.id === change.id)) next.made.push({ id: change.id, name: change.name.trim() })
    else if (change.kind === 'rename' && change.group.startsWith('made:')) { const group = next.made.find(item => 'made:' + item.id === change.group); if (group && change.name.trim()) group.name = change.name.trim() }
    else if (change.kind === 'rename') { if (change.name.trim()) next.names[change.group] = change.name.trim(); else delete next.names[change.group] }
    else if (change.kind === 'remove' && made(change.group)) { next.made = next.made.filter(group => 'made:' + group.id !== change.group); for (const [task, at] of Object.entries(next.placed)) if (at.group === change.group) delete next.placed[task]; for (const key of ['folded', 'earlierFolded']) next[key] = next[key].filter(at => at.group !== change.group) }
    else if (change.kind === 'place' && change.group !== 'scheduled' && (!change.group.startsWith('made:') || made(change.group))) next.placed[change.task] = change.subject ? { group: change.group, subject: change.subject } : { group: change.group }
    else if (change.kind === 'put-back') delete next.placed[change.task]
    else if (change.kind === 'fold-subject') {
      const key = change.earlier ? 'earlierFolded' : 'folded'
      next[key] = next[key].filter(at => !(at.group === change.group && at.subject.toLowerCase() === change.subject.toLowerCase()))
      if (change.folded) next[key].push({ group: change.group, subject: change.subject })
    }
    groups = next
    return clone(groups)
  }
  // Agents added in Settings, in memory: any that speaks ACP, by name and command.
  const addedAgents = []
  // Agents Togle finds by itself that were taken off its lists (Remove): listed as removed, so that they can be added back.
  const removedKnown = new Set()
  const defaultNames = new Map()
  // (`fixture.agentsFound`: a scenario that has none by default, given them: a call with an agent to start for it.)
  const knownAgents = () => (['tasks', 'geni', 'confirm-names'].includes(fixture.scenario) || fixture.agentsFound ? [{ runner: 'claude', name: 'Claude Code', installed: true, version: '2.1.322' }, { runner: 'codex', name: 'Codex', installed: true, version: '0.166.0' }, { runner: 'hermes', name: 'Hermes', installed: !!fixture.hermesMeters }] : []).map(agent => removedKnown.has(agent.runner) ? { runner: agent.runner, name: agent.name, installed: false, removed: true } : agent)
  api.renameAgentProfile = async (runner, name) => {
    record('renameAgentProfile', [runner, name])
    if (runner === 'codex' || runner === 'claude') {
      defaultNames.set(runner, name)
      return
    }
    const selected = addedAgents.find(row => row.runner === runner && row.profile)
    if (!selected) throw new Error('Wrong profile')
    selected.name = selected.name.split(' · ')[0] + ' · ' + name
    selected.profile = name
  }
  api.installAgent = async runner => {
    record('installAgent', [runner])
    if (!fixture.emptyLocal) throw new Error('Unexpected install')
    localSetup.push({ runner, name: runner === 'claude' ? 'Claude Code' : 'Codex', installed: true, login: { state: 'signed-out' } })
  }
  api.upgradeAgent = async plan => {
    record('upgradeAgent',[plan])
    if (!fixture.localUpgrade || plan.to !== fixture.localUpgrade.to) throw new Error('Unexpected version')
    fixture.localUpgrade = undefined
    runnerChanged()
  }
  api.runnerStatus = async folder => [...(fixture.emptyLocal ? clone(localSetup) : knownAgents()), ...clone(addedAgents)].map(agent =>
    defaultNames.has(agent.runner) ? {...agent, name: agent.name + ' · ' + defaultNames.get(agent.runner)} : agent
  ).map(agent =>
    fixture.localUpgrade?.agent === agent.runner ? {...agent,upgrade:clone(fixture.localUpgrade)} :
    folder && fixture.preferred?.[folder.split(/[\\/]/).at(-1)] === agent.runner ? {...agent, preferred:true} : agent)
  api.attachmentPath = file => webUtils.getPathForFile(file)
  api.showChatFile = async href => { record('showChatFile', [href]); return !href.endsWith('/missing.log') }
  let extraTokens = 0
  const reportedCosts = new Map()
  const codexWindows = [{ label: 'weekly', usedPercent: 17, resetsAt: Date.now() + 101 * hour }]
  api.runnerLimits = async runner => {
    record('runnerLimits', [runner])
    if (runner === 'hermes' && fixture.hermesMeters) return [{ ...codexWindows[0], provider: 'ChatGPT' }]
    return runner === 'codex' ? clone(codexWindows) : []
  }
  api.runnerUsage = async (runner, id) => {
    record('runnerUsage', [runner, id ?? null])
    if (runner === 'hermes' && fixture.hermesMeters) return { kind: 'providers', period: id ? 'session' : 'all', sources: [
      { provider: 'ChatGPT', billing: 'subscription', tokens: id ? 700 : 3400 },
      { provider: 'Kimi', billing: 'api', tokens: id ? 300 : 1700, cost: { currency: 'USD', amount: id ? 0.20 : 1.10 }, estimated: true }
    ] }
    if (reportedCosts.has(runner)) return { kind: 'cost', scope: id ? 'session' : 'agent-sessions', amounts: [{ amount: reportedCosts.get(runner), currency: 'USD' }] }
    return runner === 'codex' ? id ? { kind: 'tokens', period: 'session', total: (id === 'installer-link' ? 12400 : 5700) + extraTokens }
      : { kind: 'tokens', period: '7d', total: 89000 + extraTokens }
    : runner === 'claude' ? { kind: 'cost', scope: id ? 'session' : 'api-tasks', amounts: [{ amount: id ? 0.08 : 1.25, currency: 'USD' }] }
      : { kind: 'unavailable', reason: 'unsupported' }
  }
  // The main process tells how it runs from the command: one for ACP is talked to, any other runs in a terminal (here: with acp in it, and no {task}).
  const acpCommand = command => !command.includes('{task}') && /(^|[^a-z])acp([^a-z]|$)/i.test(command)
  api.addCodingAgent = async (name, command) => { record('addCodingAgent', [name, command]); addedAgents.push({ runner: (acpCommand(command) ? 'acp-' : 'term-') + name.toLowerCase().replace(/[^a-z0-9]+/g, '-'), name, installed: true, added: true, command }); return api.runnerStatus() }
  // Edit: an added agent's command. How it runs stays: a command that would run it the other way is refused, as the main process does.
  api.editCodingAgent = async (id, command) => {
    record('editCodingAgent', [id, command])
    const agent = addedAgents.find(item => item.runner === id)
    if (!agent) throw new Error('That agent was not added in Togle.')
    if (acpCommand(command) !== id.startsWith('acp-')) throw new Error(`With that command ${agent.name} would be ${acpCommand(command) ? 'a conversation, not a terminal' : 'a terminal, not a conversation'}. Remove it and add it again with that command.`)
    agent.command = command
    return api.runnerStatus()
  }
  // What Add another agent lists: some found here, more from the registry (that start through npx), or none of the more when offline.
  api.agentCatalog = async () => {
    record('agentCatalog', [])
    const taken = name => addedAgents.some(agent => agent.name === name)
    const found = [{ id: 'gemini', name: 'Gemini CLI', description: 'Google\'s official CLI for Gemini', command: 'gemini --acp' }, { id: 'aider', name: 'Aider', description: 'AI pair programming in your terminal', command: 'aider' }]
    const more = [{ id: 'goose', name: 'goose', description: 'A local, extensible, open source AI agent', command: 'npx -y goose-acp@1.0.0' }, { id: 'opencode', name: 'OpenCode', description: 'The open source coding agent', command: 'npx -y opencode-ai@1.0.0 acp' }, { id: 'mistral-vibe', name: 'Mistral Vibe', description: 'Mistral\'s coding agent', command: 'uvx mistral-vibe --acp', needs: 'uvx' }]
    // (`fixture.catalogMany`: the registry's real length, a few dozen, so that its list has to scroll.)
    const extra = fixture.catalogMany ? Array.from({ length: 24 }, (_, n) => ({ id: 'extra-' + n, name: 'Extra agent ' + (n + 1), description: 'One more agent of the list, with a line about it that is long enough to be cut off at the end of its row', command: 'npx -y extra-acp-' + n + '@1.0.0' })) : []
    return clone({ found: (fixture.catalog?.found ?? found).filter(choice => !taken(choice.name)), more: fixture.catalogOffline ? [] : [...(fixture.catalog?.more ?? more), ...extra].filter(choice => !taken(choice.name)), registry: !fixture.catalogOffline })
  }
  api.removeCodingAgent = async id => { record('removeCodingAgent', [id]); if (['claude', 'codex', 'hermes'].includes(id)) removedKnown.add(id); else addedAgents.splice(addedAgents.findIndex(agent => agent.runner === id), 1); return api.runnerStatus() }
  api.restoreCodingAgent = async id => { record('restoreCodingAgent', [id]); removedKnown.delete(id); return api.runnerStatus() }
  // Devices and their tasks, when a check asks for Reach.
  let remoteForChecklist = []
  if (fixture.reach) {
    let reach = {
      available: true, link: 'member', connection: 'on', standing: 'member', canManageDevices: true, me: { device: 'pc', name: 'Windows PC', role: 'computer' },
      devices: [
        { device: 'pc', name: 'Windows PC', role: 'computer', me: true, online: true },
        { device: 'mac', name: 'MacBook', role: 'computer', me: false, online: true, alsoRemoves: ['travel'] },
        { device: 'srv', name: 'build-server', role: 'server', me: false, online: true },
        { device: 'travel', name: 'Travel laptop', role: 'computer', me: false, online: false }
      ],
      actOnThis: true,
      acted: [{ at: Date.UTC(2026, 10, 13, 9, 12), device: 'mac', name: 'MacBook', what: 'Stopped Write the release notes' }]
    }
    if (fixture.deviceAccess) {
      for (const peer of reach.devices) {
        if (!peer.me && peer.role === 'computer') Object.assign(peer, { chatReplies: true, remoteControl: true })
      }
      Object.assign(reach.devices.find(peer => peer.device === 'mac'), { chatReplies: false, notifications: true })
      reach.devices.find(peer => peer.device === 'srv').notifications = true
      reach.terminalPeers = fixture.terminalGrant ? ['mac'] : []
    }
    if (fixture.hostUpdate) reach.devices.find(peer => peer.device === 'srv').update = {
      current: '0.1.0-beta.47', available: '0.1.0-beta.48', phase: 'available', canUpdate: true
    }
    const remote = [{ device: 'srv', name: 'build-server', role: 'server', online: true, canAct: true, desktopReports: true, at: Date.now(), tasks: [
      { key: 'codex:apply', title: 'Apply the staging plan', agent: 'Codex', folder: 'infra', state: 'waiting', line: 'The plan is ready. 3 resources change and none are destroyed.', pending: [{ id: 'r1', kind: 'command', command: 'terraform apply -var-file=staging.tfvars', danger: 'It changes what runs in a live environment.' }], mine: true, commandsRunning: false, updatedAt: Date.now() },
      { key: 'hermes:report', title: 'Write the nightly report', agent: 'Hermes', folder: 'reports', state: 'working', line: 'Reading the logs', pending: [], mine: true, canSend: true, remoteTerminal: true, commandsRunning: false, updatedAt: Date.now() }
    ] }, { device: 'mac', name: 'MacBook', role: 'computer', online: true, canAct: true, desktopReports: true, at: Date.now(), tasks: [
      { key: 'codex:color', title: 'Set the chart color', agent: 'Codex', folder: 'website', state: 'waiting', line: 'Asks: Which color should I use?', pending: [{ id: 'live-color', kind: 'question', question: 'Which color should I use?', choices: ['Blue', 'Green'] }], mine: true, commandsRunning: false, updatedAt: Date.now() }
    ] }, { device: 'travel', name: 'Travel laptop', role: 'computer', online: false, at: 0, tasks: [] }]
    if (fixture.linkSessions) remoteForChecklist = remote
    if (fixture.deviceUpgrade) {
      Object.assign(reach.devices.find(peer => peer.device === 'travel'), { online: true, updateRequired: true })
      remote.find(peer => peer.device === 'travel').updateRequired = true
    }
    if (fixture.liveRemoteChat) remote[0].chatFollow = true
    if (fixture.remoteAssignment) {
      remote[0].start = { token: 'b'.repeat(43), folder: 'shared-project', browseFolders: true, agents: [{ runner: 'hermes', name: 'Hermes' }] }
      if (fixture.remoteFolderSetup) Object.assign(remote[0].start, {
        createFolders: true, reviewClaudeFolder: true, agents: [{ runner: 'claude', name: 'Claude Code' }]
      })
      remote[0].fileActions = true
      remote[1].attachments = true
      remote[0].groups = [{ id: 'g'.repeat(43), name: 'Nightly reports', kind: 'made', tasks: ['hermes:report'], startIn: 'shared-project' }]
      remote[1].tasks[0].canSend = true
      api.taskBoxRemoteFolders = async (device, token, path, offset) => {
        record('taskBoxRemoteFolders', [device, token, path, offset])
        return { path, names: path ? [] : ['Reports'] }
      }
      api.taskBoxCreateRemoteFolder = async (device, token, parent, name) => {
        record('taskBoxCreateRemoteFolder', [device, token, parent, name])
        await new Promise(resolve => { finishFolderCreation = resolve })
        return parent ? parent + '/' + name : name
      }
      api.reachChangeGroup = async (device, change) => {
        record('reachChangeGroup', [device, change])
        if (device !== 'srv' || change.kind !== 'make') throw new Error('That group change is unavailable.')
        remote[0].groups.push({ id: change.id, name: change.name, kind: 'made', tasks: [], startIn: remote[0].start.folder })
        reachChanged()
      }
    }
    if (fixture.remoteUsage) {
      remote[0].agentUsage = true
      api.reachAgentUsage = async device => {
        record('reachAgentUsage', [device])
        return { kind: 'usage', agents: [{ runner: 'hermes', name: 'Hermes', usage: { readings: [], limits: [{ label: 'weekly', provider: 'OpenAI', usedPercent: 35 }],
          measured: { kind: 'providers', period: 'all', sources: [{ provider: 'Kimi', billing: 'api', tokens: 145, cost: { amount: 0.42, currency: 'USD' } }] } } }] }
      }
    }
    if (fixture.remoteApproval) Object.assign(remote[0].tasks[0].pending[0], { approval: 'a'.repeat(43), folder: '/work/infra' })
    if (fixture.remoteConnector) {
      const connector = 'mcp__claude_ai_Atlassian__addCommentToJiraIssue'
      const input = { issueIdOrKey: 'DEMO-17', commentBody: 'The test build passed.\nPlease review the changes.' }
      Object.assign(remote[0].tasks[0], { key: 'claude:comment', title: 'Post a test comment', agent: 'Claude Code' })
      Object.assign(remote[0].tasks[0].pending[0], { connector, command: `${connector}\n${JSON.stringify(input)}`, danger: undefined })
    }
    if (fixture.agentSetup) Object.assign(remote[0].tasks[1], { state: 'failed', setup: 'model-provider', line: 'Hermes needs a model provider.' })
    if (fixture.yolo) remote[0].tasks[1].yolo = { enabled: false, token: 'y'.repeat(43) }
    if (fixture.remoteTerminalWait) {
      Object.assign(remote[0].tasks[1], { agent: 'Claude Code', state: 'waiting', waitingFor: 'permission prompt', yolo: { enabled: true, token: 'y'.repeat(43) } })
      remote[0].tasks.push({ ...remote[0].tasks[1], key: 'claude:theme', title: 'Choose a theme', waitingFor: undefined,
        pending: [{ id: 'theme', kind: 'question', question: 'Which theme should I use?' }] })
    }
    if (fixture.desktopContinue) {
      const saved = { key: 'claude:desktop', title: 'Continue the draft', agent: 'Claude Code', folder: 'notes',
        state: 'idle', line: '', mine: false, terminal: true, canRead: true, commandsRunning: false,
        pending: [], updatedAt: Date.now(), handoff: { kind: 'saved', token: 'd'.repeat(43) } }
      remote[1].tasks.push(saved,
        { ...saved, key: 'claude:pending', title: 'Question still open', pending: [{ kind: 'question', id: 'q', question: 'Where?' }] },
        { ...saved, key: 'claude:active', title: 'Active terminal', handoff: { kind: 'terminal', token: 'w'.repeat(43), interrupts: true } },
        { ...saved, key: 'claude:restricted', title: 'Needs Terminal', handoff: { ...saved.handoff, needsTerminal: true } })
    }
    if (fixture.workingHandoff) remote[0].tasks.push({
      key: 'claude:working', title: 'Review the changelog', agent: 'Claude Code', folder: 'reports',
      state: 'working', line: '', mine: false, terminal: true, canRead: true, commandsRunning: false,
      pending: [], updatedAt: Date.now(), handoff: { kind: 'terminal', token: 'h'.repeat(43), interrupts: true }
    })
    if (fixture.savedFolderReview) remote[0].tasks.push({
      key: 'claude:saved', title: 'Saved Claude conversation', agent: 'Claude Code', folder: 'reports',
      state: 'idle', line: '', mine: false, terminal: true, canRead: true, commandsRunning: false,
      pending: [], updatedAt: Date.now(), handoff: { kind: 'saved', token: 'r'.repeat(43), reviewClaudeFolder: true }
    })
    const reachChanged = () => emit('onReachChanged')
    if (fixture.agentSetup) {
      const host = remote[0]
      const ready = { runner: 'codex-p-' + 'f'.repeat(20), name: 'Codex · Work', profile: 'Work', login: { state:'verified', tag:'b'.repeat(32) } }
      const original = { runner: 'codex', name: 'Codex', login: { state:'signed-out' } }
      const claude = { runner: 'claude', name: 'Claude Code', login: { state:'signed-out' } }
      host.start = { token: 'j'.repeat(43), folder: 'workspace', agents: [], setup: { install: ['claude','codex'], profiles: [] } }
      if (fixture.agentSetup === 'upgrade') {
        original.login = { state:'verified', tag:'c'.repeat(32) }
        host.start.agents = [original]
        host.start.setup = { install:[],profiles:['codex'],upgrades:[{agent:'codex',kind:'restart',from:'0.148.0',to:'0.178.0'}] }
        Object.assign(host.tasks[0], {state:'failed',pending:[],canSend:true,canRead:true,remoteTerminal:true,
          line:'400 {"message":"The \'gpt-6-astra\' model requires a newer version of Codex. Please upgrade","detail":"sample-request-id"}'})
      }
      if (fixture.agentSetup === 'hermes') {
        host.start.agents = [{ runner: 'hermes', name: 'Hermes' }]
        host.start.setup.hermes = true
      }
      if (fixture.agentSetup === 'profiles') {
        host.start.agents = [original, ready]
        host.start.codexDeviceLogin = host.start.codexBrowserLogin = true
        host.start.setup = { install: ['claude'], profiles: ['codex'], rename: true }
      }
      if (fixture.agentSetup === 'claude-session') {
        host.start.agents = [claude]
        host.start.setup = { install:['codex'], profiles:['claude'], claude:true }
        Object.assign(host.tasks[0], {key:'claude:apply', agent:'Claude Code', state:'idle', pending:[], line:'', accountChanged:true, canSend:false, remoteTerminal:true })
      }
      api.reachCodexLogin = async (device, request) => {
        record('reachCodexLogin', [device, request])
        if (request.action !== 'browser') return
        finishCodexLogin = state => {
          host.start.codexLoginResult = { id:request.id, runner:request.runner, state }
          if (state === 'connected') host.start.agents.find(a => a.runner === request.runner).login = { state:'verified', tag:'e'.repeat(32) }
          reachChanged()
        }
      }
      api.reachAgentSetup = async (device, request) => {
        const {code,...safe} = request
        record('reachAgentSetup', [device, safe])
        if (device !== 'srv' || request.token !== host.start.token) throw new Error('Wrong device or grant')
        const {runner,action,id} = request
        if (action === 'upgrade') {
          if (!host.start.setup.upgrades?.some(plan => plan.to === request.plan?.to)) throw new Error('Wrong version')
          delete host.start.setup.upgrades
          Object.assign(host.tasks[0], { state:'idle',line:'' })
          reachChanged()
          return runner
        }
        if (action === 'install') {
          if (fixture.agentSetup === 'retry' && !host.retry) { host.retry = true; throw new Error('Installation didn’t finish.') }
          host.start.agents.push(runner === 'claude' ? claude : original)
          host.start.setup.profiles.push(runner)
          host.start.setup.install = host.start.setup.install.filter(item=>item!==runner)
          if (runner === 'claude') host.start.setup.claude = true
          else host.start.codexDeviceLogin = host.start.codexBrowserLogin = true
          reachChanged()
          return runner
        }
        if (action === 'add') {
          const other = runner + '-p-' + 'd'.repeat(20)
          host.start.agents.push({runner:other,name:'Codex · Account 3',profile:'Account 3',login:{state:'signed-out'}})
          reachChanged()
          return other
        }
        if (action === 'rename') {
          const target = host.start.agents.find(item => item.runner === runner && item.profile)
          if (!target) throw new Error('Wrong profile')
          Object.assign(target, { name: 'Codex · ' + request.name, profile: request.name })
          reachChanged()
          return
        }
        if (action === 'submit') {
          if (code !== 'temporary-code') throw new Error('Invalid code')
          claude.login = { state:'observed', tag:'a'.repeat(32) }
          host.start.setup.result = { runner, id, state:'connected' }
          if (fixture.agentSetup === 'claude-session') Object.assign(host.tasks[0], {accountChanged:undefined,canSend:true})
          reachChanged()
        }
      }
    }
    if (fixture.remoteCodexLogin) {
      const host = remote[0]
      const task = host.tasks[0]
      const runner = 'codex'
      const agent = { runner, name: 'Codex', login: { state: 'signed-out' } }
      host.start = { token: 'b'.repeat(43), folder: 'shared-project', agents: [agent, { runner: 'hermes', name: 'Hermes' }] }
      Object.assign(task, { state: 'failed', pending: [], line: 'Codex is signed out.', remoteTerminal: true })
      if (fixture.remoteCodexLogin !== 'legacy') {
        host.start.codexDeviceLogin = true
        if (['browser', 'blocked', 'history', 'history-busy', 'history-unavailable', 'logged-out'].includes(fixture.remoteCodexLogin)) host.start.codexBrowserLogin = true
        task.signedOut = true
      }
      const history = String(fixture.remoteCodexLogin).startsWith('history')
      if (fixture.remoteCodexLogin === 'logged-out') Object.assign(task, {
        state: 'idle', mine: true, line: '', signedOut: undefined, accountChanged: true, canSend: false, origin: 'a'.repeat(32)
      })
      if (history) Object.assign(task, { mine: false, canRead: true, remoteTerminal: undefined, line: '', signedOut: undefined })
      let browserBlocked = fixture.remoteCodexLogin === 'blocked'
      api.reachCodexLogin = async (device, request) => {
        record('reachCodexLogin', [device, request])
        if (request.action === 'cancel') return
        if (request.action === 'browser' && browserBlocked) {
          browserBlocked = false
          throw new Error('private browser error')
        }
        finishCodexLogin = state => {
          host.start.codexLoginResult = { id: request.id, runner, state }
          if (state === 'connected') {
            agent.login = { state: 'observed', tag: 'a'.repeat(32) }
            if (history) task.handoff = { kind: 'saved', token: 'c'.repeat(43), needsTerminal: true }
            else if (fixture.remoteCodexLogin === 'switch') Object.assign(task, { accountChanged: true, origin: 'd'.repeat(32) })
            else Object.assign(task, { state: 'idle', signedOut: undefined, accountChanged: undefined, line: '', canSend: true, origin: agent.login.tag })
          }
          reachChanged()
        }
        if (request.action === 'start') return 'DEMO-1234'
      }
    }
    if (fixture.remoteStartRecovery) {
      remote[0].start.startReceipts = true
      setStartHostOnline = online => {
        remote[0].online = online
        if (online) remote[0].start.token = 'c'.repeat(43)
        reachChanged()
      }
    }
    setReachLink = link => { reach = { ...reach, link }; reachChanged() }
    const queuedReplies = []
    const replyConfirmations = []
    const saveQueuedReply = (device, act) => {
      queuedReplies.push({ ...act, device, at: Date.now(), state: 'waiting' })
      reachChanged()
    }
    api.queueReachReply = async (device, act) => {
      record('queueReachReply', [device, act])
      saveQueuedReply(device, act)
    }
    api.queuedReachReplies = async () => clone({ queued: queuedReplies, confirmations: replyConfirmations })
    confirmQueuedReply = delivery => {
      const { id, device, task } = queuedReplies.shift()
      replyConfirmations.push({ id, device, task, delivery, at: Date.now() })
      reachChanged()
    }
    api.cancelQueuedReachReply = async (device, id) => {
      record('cancelQueuedReachReply', [device, id])
      const index = queuedReplies.findIndex(reply => reply.device === device && reply.id === id)
      if (index >= 0) queuedReplies.splice(index, 1)
      reachChanged()
    }
    setRemoteTask = (key, change) => {
      const task = remote.flatMap(device => device.tasks).find(task => task.key === key)
      if (!task) throw new Error('No remote task ' + key)
      Object.assign(task, change)
      reachChanged()
    }
    const recordedReplies = []
    if (fixture.remoteFiles) {
      remote[0].attachments = true
      recordedReplies.push({ id: 5, at: Date.now(), kind: 'you', text: 'Look at this screenshot.', delivery: 'delivered',
        attachments: [{ name: 'existing.png', picture: 'p'.repeat(43) }] })
      api.reachPicture = async (device, task, picture) => {
        record('reachPicture', [device, task, picture])
        return api.pastedPicture('sample.png')
      }
      api.reachSendFiles = async (device, action, files) => {
        record('reachSendFiles', [device, action, files.map(file => [file.name, file.bytes.length])])
        const task = remote[0].tasks.find(item => item.key === action.task)
        await new Promise(resolve => { releaseRemoteReply = resolve })
        recordedReplies.push({ id: 10 + recordedReplies.length, at: ++task.updatedAt, kind: 'you', text: action.text, delivery: 'delivered',
          attachments: files.map(file => ({ name: file.name, ...(file.name.endsWith('.png') ? { picture: 'd'.repeat(43) } : {}) })) })
        reachChanged()
        return 'sent'
      }
    }
    recordRemoteReply = text => {
      const task = remote[0].tasks.find(item => item.key === 'hermes:report')
      recordedReplies.push({ id: 10 + recordedReplies.length, at: ++task.updatedAt, kind: 'you', text, delivery: 'delivered' })
      reachChanged()
    }
    let sharedReply
    let writingSharedRecord = false
    finishSharedRecord = () => {
      const task = remote[0].tasks.find(item => item.key === 'claude:working')
      if (!task) return
      writingSharedRecord = false
      task.updatedAt++
      reachChanged()
    }
    api.reachState = async () => clone(reach)
    api.reachRemoteTasks = async () => clone(remote)
    if (fixture.earlierSessions) {
      const host = remote.find(peer => peer.device === 'mac')
      host.sessionCatalog = { id: 'x'.repeat(43), more: true }
      api.reachLoadMoreSessions = async device => {
        record('reachLoadMoreSessions', [device])
        host.tasks.push({ ...host.tasks[0], key: 'codex:archive', title: 'Earlier saved draft', state: 'idle', pending: [],
          updatedAt: Date.now() - 9 * 86_400_000 })
        host.sessionCatalog.more = false
        reachChanged()
      }
    }
    if (fixture.hostPhoneAccess) {
      reach.devices.push({ device: 'phone', name: 'Travel phone', role: 'phone', me: false, online: true, remoteControl: false, chatReplies: false })
      const hosts = reach.devices.filter(device => ['pc', 'mac', 'srv'].includes(device.device))
      for (const host of hosts) host.phoneAccess = [{ device: 'phone', access: 'view' }]
      const saved = new Map()
      setReachLink = link => {
        for (const device of reach.devices.filter(item => !item.me && item.phoneAccess)) {
          saved.set(device.device, device.phoneAccess)
          delete device.phoneAccess
        }
        if (link === 'member') {
          for (const device of reach.devices) {
            if (saved.has(device.device)) device.phoneAccess = saved.get(device.device)
          }
        }
        reach = { ...reach, link }
        reachChanged()
      }
    }
    if (fixture.phoneSharing) {
      Object.assign(reach, { actOnThis: false, canManageDevices: false, canPairDevices: true })
    }
    let terminalLease = 'x'.repeat(22)
    const terminalStream = 's'.repeat(22)
    if (fixture.terminalFiles) {
      remote[0].fileActions = true
      api.reachTerminalFiles = async (device, task, files) => {
        record('reachTerminalFiles', [device, task, files.map(file => [file.name, file.bytes.length])])
        return files.map(file => `/received/${file.name}`)
      }
    }
    let output = 'Hermes remote ready> '
    let unblockRead
    let unblockInput
    let pausedRead = false
    let streamFrom
    let heldTerminalOp
    holdTerminalResponse = op => { heldTerminalOp = op }
    const pushOutput = () => {
      if (streamFrom === undefined || streamFrom === output.length) return
      const frame = { lease: terminalLease, data: output.slice(streamFrom), next: output.length, end: output.length }
      streamFrom = output.length
      emit('onReachTerminalOutput', { device: 'srv', frame })
    }
    api.reachTerminal = async (device, request) => {
      record('reachTerminal', [device, request])
      if (request.op === heldTerminalOp) {
        heldTerminalOp = undefined
        await new Promise((resolve, reject) => { releaseTerminalResponse = error => error ? reject(new Error(error)) : resolve() })
      }
      if (request.op === 'open') {
        if (request.resume) terminalLease = 'r'.repeat(22)
        if (request.setup === 'hermes') output = 'Choose a model provider'
        if ((fixture.remoteFolderSetup || fixture.savedFolderReview) && request.review) output = 'Trust this folder? Press y to approve.'
        const from = request.cursor?.stream === terminalStream ? request.cursor.from : undefined
        return { lease: terminalLease, stream: terminalStream, read: true, pipelined: true, ...(fixture.liveTerminal ? { streaming: true } : {}),
          ...(fixture.terminalOutputReceipts && request.outputReceipts ? { outputReceipts: true } : {}),
          ...(fixture.terminalSized && request.size ? { sized: true } : {}),
          ...(fixture.terminalWatchOnSync ? { watchOnSync: true } : {}), data: output.slice(from ?? 0),
          next: output.length, end: output.length, ...(from === undefined ? { reset: true } : {}) }
      }
      if (request.op === 'close') { streamFrom = undefined; return }
      if (request.op === 'receipt') return
      if (request.op === 'watch' || (fixture.terminalWatchOnSync && request.op === 'sync' && request.watch)) {
        streamFrom = request.from
        output += '\r\nOutput sent by the VPS' + (fixture.terminalLink ? '\r\nhttps://example.test/checks' : '')
        if (fixture.terminalLink) output += '\r\nhttps://auth.openai.com/oauth/authorize?redirect_uri=http%3A%2F%2Flocalhost%3A1455%2Fauth%2Fcallback'
        queueMicrotask(pushOutput)
      }
      if (fixture.liveTerminal) {
        if (request.input) {
          if ((fixture.remoteFolderSetup || fixture.savedFolderReview) && request.input === 'y') remoteFolderApproved = true
          output += '\r\nheard: ' + request.input
          queueMicrotask(pushOutput)
        }
        return { lease: terminalLease, data: '', next: request.from, end: request.from }
      }
      if (request.op === 'read' && !pausedRead) {
        pausedRead = true
        await new Promise(resolve => { unblockRead = resolve })
        record('remoteReadReturned', [])
      }
      if (request.input) {
        output += '\r\nheard: ' + request.input
        unblockRead?.()
        if (request.input === 'hello') await new Promise(resolve => { unblockInput = resolve })
        else unblockInput?.()
      }
      return { lease: terminalLease, data: output.slice(request.from), next: output.length, end: output.length }
    }
    const readSession = async (device, key, older, since) => {
      record('reachSession', since ? [device, key, older, since] : older ? [device, key, older] : [device, key])
      const host = remote.find(item => item.device === device && item.desktopReports)
      const task = host?.tasks.find(item => item.key === key)
      if (!task) throw new Error('The conversation is unavailable.')
      const at = task.updatedAt
      if (String(fixture.remoteCodexLogin).startsWith('history') && key === 'codex:apply' && !task.mine)
        return { kind: 'session', task: key, activity: [], usage: { readings: [], limits: [] } }
      if ((fixture.remoteCodexLogin || fixture.agentSetup === 'upgrade') && key === 'codex:apply') return { kind: 'session', task: key,
        activity: [{ id: 1, at, kind: 'you', text: 'Review the staging plan', delivery: 'delivered' }],
        usage: { readings: [], limits: [] } }
      if (fixture.remoteLiveHistory && key === 'hermes:report') {
        const activity = task.line ? [{ id: 1, at, kind: 'agent', text: task.line }] : []
        const cursor = activity.map(entry => createHash('sha256').update(JSON.stringify(entry)).digest('base64url'))
        const session = 's'.repeat(43)
        const token = createHash('sha256').update(JSON.stringify([session, false, cursor])).digest('base64url')
        return clone({ kind: 'session', task: key, activity, ...(activity.length ? {} : { model: 'Updated model' }),
          usage: { readings: [], limits: [] }, history: { session, recorded: false, cursor, token } })
      }
      if (fixture.remoteHistory && key === 'hermes:report') {
        const session = 's'.repeat(43)
        if (fixture.liveChatPreview && since === null && !older) {
          const entry = { id: 1, at, kind: 'agent', text: 'Live nightly update' }
          const cursor = [createHash('sha256').update(JSON.stringify(entry)).digest('base64url')]
          const token = createHash('sha256').update(JSON.stringify([session, false, cursor])).digest('base64url')
          return clone({ kind: 'session', task: key, activity: [entry], usage: { readings: [], limits: [] }, livePreview: true,
            history: { session, recorded: false, cursor, token } })
        }
        const revised = !older && task.line === 'Revised message 72'
        const first = older?.before === 'b'.repeat(43) ? 1 : older ? 25 : revised ? 50 : 49
        const activity = Array.from({ length: 24 }, (_, index) => ({ id: first + index, at: 1_790_000_000_000 + first + index,
          kind: fixture.remoteSingleTurn || (first + index) % 2 === 0 ? 'agent' : 'you',
          text: revised && first + index === 72 ? task.line : `Saved message ${first + index}` }))
        const cursor = since !== undefined ? activity.map(entry => createHash('sha256').update(JSON.stringify(entry)).digest('base64url')) : undefined
        const updates = since ? activity.filter((_entry, index) => !since.entries.includes(cursor[index])) : activity
        const token = cursor && createHash('sha256').update(JSON.stringify([session, true, cursor])).digest('base64url')
        return clone({ kind: 'session', task: key, activity: updates, usage: { readings: [], limits: [] },
          history: { session, recorded: true, ...(older ? { before: older.before } : {}),
            ...(first > 1 ? { earlier: (older ? 'b' : 'a').repeat(43) } : {}),
            ...(cursor ? { cursor, token } : {}), ...(updates.length < activity.length ? { delta: true } : {}) } })
      }
      const activity = fixture.remoteApproval && key === 'codex:apply' ? [
        { id: 1, at, kind: 'you', text: 'Review the staging plan and apply it if the changes look safe.', delivery: 'delivered' },
        { id: 2, at, kind: 'work', text: '3 steps: read 2 files, ran 1 command' },
        { id: 3, at, kind: 'agent', text: 'The plan updates **3 resources** and deletes none. I need your approval to apply it.' }
      ] : [
        { id: 1, at, kind: 'you', text: 'Use the chart colors from the design.', delivery: 'delivered' },
        { id: 2, at, kind: 'agent', text: 'I reviewed the **chart** colors.' }
      ]
      if (!task.pending.length) activity.push({ id: activity.length + 1, at, kind: 'agent', text: task.line })
    if (key === 'codex:color') activity.push({ id:activity.length+1, at, kind:'you', text:'Choose a color for the line.', delivery:'delivered' })
      if (key === 'hermes:report') {
        if (fixture.agentSetup) activity.push({ id: 8, at: Date.now(), kind: 'you', text: 'Write the nightly report', delivery: 'delivered' })
        activity.push(...recordedReplies)
      }
      if (key === 'claude:working') {
        if (sharedReply) activity.push({ id: 4, at, kind: 'you', text: sharedReply, delivery: 'delivered' })
        if (writingSharedRecord) record('sharedRecordWriting', [])
        return clone({ kind: 'session', task: key,
          history: { session: 's'.repeat(43), recorded: !writingSharedRecord },
          activity: writingSharedRecord ? activity.slice(-1) : activity.filter(entry => entry.text),
          usage: { readings: [], limits: [] } })
      }
      return clone({ kind: 'session', task: key, model: key === 'hermes:report' && task.agent === 'Claude Code' ? 'Sonnet · High' : 'GPT 6.2 Sol · high · Fast', activity,
        usage: { readings: ['480 tokens'], limits: [{ label: 'weekly', usedPercent: 32, resetsAt: Date.now() + 4 * 86_400_000 + 5 * 3_600_000 }] } })
    }
    api.reachSession = async (...args) => {
      const report = await readSession(...args)
      if (fixture.remoteSingleTurn && args[2]) await new Promise(resolve => { releaseEarlierHistory = resolve })
      if (!fixture.reachTiming || args[2]) return { report }
      await new Promise(resolve => setTimeout(resolve, 100))
      return { report, receivedAt: performance.timeOrigin + performance.now() - 15 }
    }
    api.reachFollowChat = async (...args) => { record('reachFollowChat', args); return true }
    api.reachConversationTiming = async timing => { record('reachConversationTiming', [timing]) }
    api.reachAct = async (device, act) => {
      record('reachAct', [device, act])
      const task = remote.find(item => item.device === device)?.tasks.find(item => item.key === act.task)
      if (!task) throw new Error('That task is gone.')
      if (fixture.holdRemoteReplies && act.what === 'send-message') {
        const result = await new Promise((resolve, reject) => {
          releaseRemoteReply = (error, delivery) => error ? reject(new Error(error)) : resolve(delivery)
        })
        if (result === 'waiting') {
          saveQueuedReply(device, act)
          return result
        }
      }
      if (act.what === 'refuse') task.pending = task.pending.filter(item => item.id !== act.request)
      if (act.what === 'set-yolo') {
        if (act.token !== task.yolo?.token) throw new Error('The setting changed.')
        task.yolo = { enabled: act.enabled, token: (act.enabled ? 'n' : 'y').repeat(43) }
      }
      if (act.what === 'allow-once' || act.what === 'refuse-approval') {
        if (!task.pending.some(item => item.id === act.request && item.approval === act.token)) throw new Error('That request has changed.')
        task.pending = task.pending.filter(item => item.id !== act.request)
        task.state = 'working'
      }
      if (act.what === 'stop') task.state = 'stopped'
      if (act.what === 'take-over') {
        if (fixture.remoteCodexLogin === 'history-unavailable') throw new Error('Codex could not find this saved conversation.')
        if (codexWriterBusy) {
          codexWriterBusy = false
          throw new Error('Another Codex session has this conversation open. Close it there, then try again.')
        }
        if (String(fixture.remoteCodexLogin).startsWith('history')) Object.assign(task, { remoteTerminal: true, origin: 'a'.repeat(32) })
        if (fixture.savedFolderReview && task.key === 'claude:saved' && !remoteFolderApproved) {
          throw new Error('Review this folder in Claude Code before starting the task.')
        }
        task.mine = true
        task.terminal = false
        task.canSend = true
        task.state = 'idle'
        task.handoff = undefined
      }
      if (act.what === 'reply-choice') {
        const request = task.pending.find(item => item.id === act.request)
        if (!request?.choices?.[act.choice]) throw new Error('That question is no longer available.')
        task.line = 'Selected ' + request.choices[act.choice]
        task.state = 'working'
        task.pending = []
      }
      if (act.what === 'send-message' && task.key === 'claude:working') {
        sharedReply = act.text
        writingSharedRecord = true
      }
      reachChanged()
      if (act.what === 'send-message') return 'queued'
    }
    api.reachInvite = async () => {
      reach = { ...reach, invite: { code: 'togle-pair:v1:' + 'x'.repeat(22) + ':' + 'A'.repeat(64), expiresAt: Date.now() + 600_000, joined: false }, adding: { stage: 'joining' } }
      reachChanged()
      return clone(reach)
    }
    api.reachCancelAdd = async () => {
      reach = { ...reach, invite: undefined, adding: undefined }
      reachChanged()
      return clone(reach)
    }
    // The other device opens the invitation: the add screen asks for a yes. The app has no call for this; the other device makes it.
    api.reachDeviceJoined = async which => {
      const candidate = which === 'phone' || which === 'tablet'
        ? { device: which, name: which === 'phone' ? 'Travel phone' : 'Tablet', role: 'phone', canShareAccess: true }
        : { device: 'gpu', name: 'gpu-box', role: 'server', canShareAccess: false }
      reach = { ...reach, adding: { stage: 'confirm', ...candidate } }
      reachChanged()
      return clone(reach)
    }
    api.reachConfirmAdd = async (device, shareAccess) => {
      record('reachConfirmAdd', [device, shareAccess])
      const { name, role } = reach.adding
      const peer = { device, name, role, me: false, online: true }
      if (role !== 'server') Object.assign(peer, { remoteControl: shareAccess, chatReplies: shareAccess })
      reach = { ...reach, invite: undefined, adding: { stage: 'added', device, name, role }, devices: [...reach.devices, peer] }
      reachChanged()
      return clone(reach)
    }
    api.reachRemove = async device => {
      record('reachRemove', [device])
      // As Reach does: the devices that were added from the removed one go with it.
      const gone = [device, ...(reach.devices.find(item => item.device === device)?.alsoRemoves ?? [])]
      reach = { ...reach, devices: reach.devices.filter(item => !gone.includes(item.device)) }
      const index = remote.findIndex(item => item.device === device)
      if (index >= 0) remote.splice(index, 1)
      reachChanged()
      return clone(reach)
    }
    api.reachControlAccess = async (device, allow) => {
      record('reachControlAccess', [device, allow])
      if (!allow) reach.terminalPeers = reach.terminalPeers?.filter(id => id !== device)
      reach = { ...reach, devices: reach.devices.map(peer => peer.device === device
        ? { ...peer, remoteControl: allow, chatReplies: peer.chatReplies === undefined ? undefined : allow } : peer) }
      reachChanged()
      return clone(reach)
    }
    api.reachHostPhoneAccess = async (host, phone, allow) => {
      record('reachHostPhoneAccess', [host, phone, allow])
      if (host === 'mac') throw new Error('MacBook is offline.')
      releasePhoneAccess = () => {
        reach = { ...reach, devices: reach.devices.map(peer => peer.device === host
          ? { ...peer, phoneAccess: [{ device: phone, access: allow ? 'chat' : 'view' }] } : peer) }
        reachChanged()
      }
      if (!allow) releasePhoneAccess()
      return clone(reach)
    }
    api.reachDeviceNotifications = async (device, allow) => {
      record('reachDeviceNotifications', [device, allow])
      reach = { ...reach, devices: reach.devices.map(peer => peer.device === device ? { ...peer, notifications: allow } : peer) }
      reachChanged()
      return clone(reach)
    }
    api.reachHostUpdate = async (device, version, mode) => {
      record('reachHostUpdate', [device, version, mode])
      reach = { ...reach, devices: reach.devices.map(peer => peer.device === device
        ? { ...peer, update: { ...peer.update, phase: mode === 'now' ? 'installing' : 'queued' } } : peer) }
      reachChanged()
      return clone(reach)
    }
  }
  api.runnerTasks = async () => clone(runnerTasks.map(runnerView)).sort((a, b) => runnerRank(a) - runnerRank(b) || b.updatedAt - a.updatedAt)
  api.runnerDetail = async key => { const found = runnerFind(key); return clone({ task: runnerView(found), log: found.log, progress: found.progress }) }
  // A conversation as its agent keeps it: a task given `history` has it (its last turns, and with `all` the older ones too); any other has none to read.
  api.runnerHistory = async (key, all, before) => {
    record('runnerHistory', before ? [key, all === true, before] : [key, all === true])
    const found = runnerFind(key)
    if (!found.history) return null
    if (before) {
      const page = found.history.pages?.[before]
      if (fixture.holdLocalHistory) await new Promise(resolve => { releaseEarlierHistory = resolve })
      return page ? clone(page) : null
    }
    const queued = found.history.queued?.map((text, index) => ({ id: Number.MAX_SAFE_INTEGER - index, at: found.updatedAt, text }))
    return clone({ entries: all && found.history.older ? [...found.history.older, ...found.history.entries] : found.history.entries,
      more: !!found.history.earlier || (!!found.history.older && all !== true), earlier: found.history.earlier,
      progress: found.history.progress,
      ...(queued?.length ? { queued } : {}), ...(found.history.questions ? { questions: found.history.questions } : {}) })
  }
  // What a step holds (what a command printed, a thought's words), as a task given `history.details` keeps it by the step's key.
  api.runnerStep = async (key, more) => {
    record('runnerStep', [key, more])
    const text = runnerFind(key).history?.details?.[more]
    return typeof text === 'string' ? clone({ text, cut: text.length > 24000 }) : null
  }
  let failTask = false
  const folderTrusted = !fixture.folderTrust
  const folderReviewKey = 'claude:fixture-folder-review'
  // An agent that wants the person signed in first (Cline): it refuses a task, and offers its ways of signing in, until one is used.
  let signIn = null, signInFails = false
  api.agentSignInChoices = async runner => (signIn && signIn.runner === runner ? clone(signIn.choices) : [])
  api.signInAgent = async (runner, method) => {
    record('signInAgent', [runner, method])
    if (method?.profile === 'default' && fixture.emptyLocal) {
      const agent = localSetup.find(a => a.runner === runner)
      agent.signingIn = true
      delete agent.signInFailed
      runnerChanged()
      finishLocalSignIn = (result = 'f') => {
        if (result === 'failed') {
          delete agent.signingIn
          agent.signInFailed = true
          runnerChanged()
          return
        }
        if (runner === 'codex') return setLocalCodex(result)
        agent.login = { state:'observed', tag:'f'.repeat(32) }
        delete agent.signingIn
        runnerChanged()
      }
      return runner
    }
    if (method?.profile === 'add') {
      const id = runner + '-p-' + 'a'.repeat(20)
      const name = knownAgents().find(agent => agent.runner === runner).name
      const profile = method.name || 'Account 2'
      addedAgents.push({runner:id, name:name + ' · ' + profile, profile, installed:true,
        login:{state:'verified', tag:'b'.repeat(32)}})
      return id
    }
    if (!signIn || signIn.runner !== runner || !signIn.choices.some(choice => choice.id === method)) throw new Error('No such way to sign in.')
    if (signInFails) throw new Error('Sign-in was cancelled')
    signIn = null
  }
  api.startRunnerTask = async request => {
    record('startRunnerTask', [request])
    if (request.runner === 'claude' && !folderTrusted) throw new Error('Review this folder in Claude Code before starting the task.')
    return startFixtureTask(request)
  }
  const startFixtureTask = request => {
    if (signIn && signIn.runner === request.runner) throw new Error(signIn.name + ' needs you to sign in first.')
    if (failTask) { failTask = false; throw new Error('That folder is not there.') }
    const started = task('claude:new' + ++sequence, { title: request.prompt.slice(0, 40), folder: request.folder, runner: request.runner, state: 'working', mine: true, line: 'Working…', log: [{ id: 100 + sequence, at: Date.now(), kind: 'you', text: request.prompt }] })
    started.key = request.runner + ':new' + sequence
    runnerTasks.push(started); runnerChanged()
    // As the main process does: the task is on the to-do list, as the item it was given from (when that is as it was) or
    // an item of its own.
    const item = request.todo && todoItems[request.todo.line]
    if (item && item.text === request.todo.text) item.task = started.key
    else todoItems.push({ text: started.title, done: false, task: started.key })
    emit('onTodoChanged')
    return clone(runnerView(started))
  }
  // A task in the background has the agent's own screen: opening a task whose screen is closed opens it again, a new screen.
  api.openRunnerTask = async key => {
    record('openRunnerTask', [key]); const found = runnerFind(key)
    if (fixture.openError) throw new Error(fixture.openError)
    found.mine = true
    if (found.screen && !found.terminal) {
      found.terminal = true; found.screenId = '3f2a9c1e-' + ++found.screens; delete found.screenClosed
      const printed = 'Claude Code v2.1.323\r\n> '
      terminals.set(key, { text: printed, end: printed.length })
    }
    runnerChanged(); return clone(runnerView(found))
  }
  // Take over moves the conversation into the background and makes the agent's own screen in Togle: a terminal Togle also hears,
  // that waits for a message. Hand back closes the screen: the task goes on.
  api.takeOverRunnerTask = async key => {
    record('takeOverRunnerTask', [key]); const found = runnerFind(key)
    Object.assign(found, { mine: true, terminal: true, screen: true, job: '3f2a9c1e', screens: 1, screenId: '3f2a9c1e-1', state: 'idle', line: '' }); delete found.pid
    const printed = 'Claude Code v2.1.323\r\n> '
    terminals.set(key, { text: printed, end: printed.length }); runnerChanged(); return clone(runnerView(found))
  }
  // As main does (hub.ts sendOrHold): words for an agent written to on its screen wait while it works, and go in when its turn ends. Claude Code and
  // Hermes are typed to at once while they only work (Claude Code's own queue takes them, Hermes steers its turn with them); only a question or a
  // permission that waits on the screen holds them. (Another agent in a terminal of the person's own holds them while it works: `slow` in a task.)
  const takesNoWords = found => !!found.screen && found.runner !== 'codex' && (found.runner === 'claude' || found.runner === 'hermes' ? found.state === 'waiting' || !!found.waitingFor || (found.pending ?? []).length > 0 : found.state === 'working' || found.state === 'waiting' || !!found.waitingFor)
  const dropHeld = found => { const held = found.held ?? []; delete found.held; delete found.heldNote; delete found.heldPaused; return held }
  api.handBackRunnerTask = async key => {
    record('handBackRunnerTask', [key]); const found = runnerFind(key)
    delete found.terminal; delete found.screenId
    const held = dropHeld(found); runnerChanged()
    return { command: 'claude attach 3f2a9c1e', folder: found.folder, ...(held.length ? { held: held.join('\n\n') } : {}) }
  }
  api.sendToRunnerTask = async (key, text) => {
    record('sendToRunnerTask', [key, text]); const found = runnerFind(key)
    if (fixture.sendError) throw new Error(fixture.sendError)
    if (takesNoWords(found)) { found.held = [...(found.held ?? []), text]; delete found.heldNote; delete found.heldPaused; runnerChanged(); return }
    found.log.push({ id: 200 + ++sequence, at: Date.now(), kind: 'you', text }); found.state = 'working'; found.line = 'Working…'; runnerChanged()
  }
  api.giveToRunnerTask = async (key, text, item) => {
    record('giveToRunnerTask', [key, text, item])
    if (fixture.giveFails?.[key]) throw new Error(fixture.giveFails[key])
    if (!runnerFind(key).mine) await api.openRunnerTask(key)
    await api.sendToRunnerTask(key, text)
    if (item) {
      try { todoAt(item).task = key; emit('onTodoChanged') }
      catch (error) { return { todoProblem: error.message } }
    }
    return {}
  }
  // The model and effort a task's agent works with now (a task given `model: { model, effort }`), as main reads them from the agent's record.
  api.runnerModel = async key => { record('runnerModel', [key]); return clone(runnerFind(key).model ?? null) }
  // What waits in the agent's own queue (a task given `history.queued`), given back as main does it: its screen's Up arrow and an emptied prompt.
  // The words come back in the order they were queued, and the queue is empty.
  api.takeBackRunnerQueue = async key => {
    record('takeBackRunnerQueue', [key]); const found = runnerFind(key)
    const words = found.history?.queued ?? []
    if (found.history) { found.history = { ...found.history }; delete found.history.queued }
    runnerChanged(); return clone(words)
  }
  api.heldRunnerReply = async (key, action, index) => {
    record('heldRunnerReply', index === undefined ? [key, action] : [key, action, index]); const found = runnerFind(key)
    if (action === 'drop') {
      if (index === undefined) dropHeld(found)
      else { found.held = (found.held ?? []).filter((_, at) => at !== index); if (!found.held.length) dropHeld(found) }
      runnerChanged(); return
    }
    // An interrupt stops what the agent does first, and what is queued goes in at once.
    if (action !== 'interrupt' && takesNoWords(found)) throw new Error('Claude Code is still working. It goes in when it finishes.')
    const text = dropHeld(found).join('\n\n')
    if (!text) return
    found.pending = []
    found.log.push({ id: 200 + ++sequence, at: Date.now(), kind: 'you', text }); found.state = 'working'; found.line = 'Working…'; runnerChanged()
  }
  // An interrupt, as main does it (hub.ts interrupt): what the agent does is stopped, and these words go in at once.
  api.interruptRunnerTask = async (key, text) => {
    record('interruptRunnerTask', [key, text]); const found = runnerFind(key)
    found.pending = []
    found.log.push({ id: 200 + ++sequence, at: Date.now(), kind: 'you', text }); found.state = 'working'; found.line = 'Working…'; runnerChanged()
  }
  // A picture in a conversation: a task given `history.pictures` keeps each as a data: address by its key.
  api.runnerPicture = async (key, picture) => { record('runnerPicture', [key, picture]); return runnerFind(key).history?.pictures?.[picture] ?? null }
  api.answerRunnerTask = async (key, requestId, decision) => {
    record('answerRunnerTask', [key, requestId, decision]); const found = runnerFind(key)
    found.pending = found.pending.filter(request => request.id !== requestId)
    found.log.push({ id: 300 + ++sequence, at: Date.now(), kind: 'note', text: decision === 'refuse' ? 'You refused it.' : 'You allowed it.' })
    if (!found.pending.length) { found.state = 'working'; found.line = 'Working…' }
    runnerChanged()
  }
  api.setRunnerYolo = async (key, enabled, version) => {
    record('setRunnerYolo', [key, enabled, version])
    const task = runnerFind(key)
    task.yolo = { enabled, version: enabled ? 'local-on' : 'local-off' }
    if (enabled && task.pending.length) {
      task.pending = task.pending.filter(request => request.kind === 'question')
      if (!task.pending.length && task.state === 'waiting' && !task.waitingFor) {
        task.state = 'working'
        task.line = 'Working…'
      }
    }
    runnerChanged()
  }
  api.replyRunnerTask = async (key, requestId, text) => { record('replyRunnerTask', [key, requestId, text]); Object.assign(runnerFind(key), { pending:[], state:'working' }); runnerChanged() }
  // What an agent offers for the reply box, in the words Claude Code 2.1.323 tells them; Codex tells none.
  api.runnerOffers = async key => {
    record('runnerOffers', [key])
    if (!key.startsWith('claude:')) return { commands: [], models: [] }
    return {
      commands: [
        { name: 'code-review', description: 'Review the current diff, or a PR number/branch/path target, for correctness bugs', hint: '[low|medium|high|xhigh|max] [--fix] [--comment] [<pr#>|<branch>|<path>]' },
        { name: 'supabase:supabase', description: '(supabase) Use when doing ANY task involving Supabase.' },
        { name: 'clear', description: 'Start a new session with empty context; previous session stays on disk (resumable with /resume)', hint: '[name]' },
        { name: 'compact', description: 'Free up context by summarizing the conversation so far', hint: '<optional custom summarization instructions>' },
        { name: 'config', description: 'Set a setting by key', hint: 'key=value' },
        { name: 'context', description: 'Show current context usage' },
        { name: 'model', description: 'Set the AI model for Claude Code', hint: '<model>' }
      ],
      models: [
        { id: 'default', name: 'Default (recommended)', description: 'Fable 5.2' },
        { id: 'opus', name: 'Opus 5.5', description: 'For complex work and everyday tasks' },
        { id: 'fable', name: 'Fable 5.2', description: 'For your toughest challenges' },
        { id: 'sonnet', name: 'Sonnet 5.5', description: 'Most efficient for simpler tasks' },
        { id: 'haiku', name: 'Haiku 5.5', description: 'Fastest for quick answers' }
      ]
    }
  }
  api.stopRunnerTask = async key => { record('stopRunnerTask', [key]); const found = runnerFind(key); found.state = 'stopped'; found.pending = []; found.line = ''; if (found.runner === 'codex') found.commandsRunning = true; if (found.held?.length) found.heldPaused = true; runnerChanged() }
  api.endRunnerCommands = async key => { record('endRunnerCommands', [key]); runnerFind(key).commandsRunning = false; runnerChanged(); return 1 }
  api.closeRunnerTask = async key => { record('closeRunnerTask', [key]); runnerFind(key).mine = false; runnerChanged() }
  // A task in a terminal of Togle's own: what it printed (a test adds to it with onTerminalData), and what is sent to it.
  const terminals = new Map()
  let paneSequence = 0
  api.openSessionShell = async key => {
    const task = runnerFind(key)
    record('openSessionShell',[key,task.folder])
    if (!task.folderTerminal) throw new Error('Not a project shell')
    const text = task.folder + '> '
    terminals.set(key,{text,end:text.length})
  }
  api.openTerminalPane = async key => {
    const task = runnerFind(key)
    if (!task.paneKeys) throw new Error('No access to this folder')
    const pane = 'pane/' + String(++paneSequence).padStart(22,'0')
    record('openTerminalPane',[key,task.folder])
    const text = task.folder + '> '
    terminals.set(pane,{text,end:text.length})
    task.paneKeys.push(pane)
    runnerChanged()
    return pane
  }
  api.closeTerminalPane = async (key,pane) => {
    const task = runnerFind(key)
    if (!task.paneKeys?.includes(pane)) throw new Error('Not an extra pane')
    task.paneKeys = task.paneKeys.filter(id => id !== pane)
    record('closeTerminalPane',[key,pane])
    terminals.delete(pane)
    runnerChanged()
  }
  api.terminalRead = async key => { record('terminalRead', [key]); return clone(terminals.get(key) ?? { text: '', end: 0 }) }
  api.copyTerminal = async text => { record('copyTerminal', [text]) }
  api.pasteTerminal = async () => {
    record('pasteTerminal', [])
    const data = new DataTransfer()
    data.setData('text/plain', fixture.clipboardText ?? 'Clipboard text')
    document.activeElement.dispatchEvent(new ClipboardEvent('paste', { bubbles: true, cancelable: true, clipboardData: data }))
  }
  let reviewStart
  api.terminalWrite = async (key, data) => {
    record('terminalWrite', [key, data])
    if (key === folderReviewKey && data === 'y' && reviewStart) {
      const pending = reviewStart
      reviewStart = undefined
      terminals.delete(key)
      pending.resolve(startFixtureTask(pending.request))
    }
  }
  api.terminalResize = async (key, cols, rows) => { record('terminalResize', [key, cols, rows]) }
  api.setupHermes = async () => {
    record('setupHermes', [])
    const text = 'Choose a model provider'
    const key = 'hermes:setup-123'
    terminals.set(key, { text, end: text.length })
    return key
  }
  api.reviewClaudeFolder = async request => {
    record('reviewClaudeFolder', [request])
    reviewStart = { ...Promise.withResolvers(), request }
    const text = 'Do you trust this folder?\r\n'
    terminals.set(folderReviewKey, { text, end: text.length })
    return folderReviewKey
  }
  api.reviewedClaudeStart = async () => reviewStart.promise
  api.closeDraftTerminal = async key => {
    record('closeDraftTerminal', [key])
    terminals.delete(key)
    reviewStart?.reject(new Error('Closed folder review'))
    reviewStart = undefined
  }
  // A picture pasted into a terminal: kept where main keeps one (pasted-pictures.ts), here only by name. A type that is no picture fails as main's does.
  api.savePastedPicture = async (bytes, type) => {
    record('savePastedPicture', [bytes?.length ?? 0, type])
    if (!/^image\//.test(type)) throw new Error('That is not a picture Togle can paste.')
    return 'C:\\Users\\someone\\AppData\\Roaming\\Togle\\pasted\\paste-20261118-120000.png'
  }
  // A picture kept that way, read back: a small one for any file, and none for a file named "gone" (a week has passed).
  api.pastedPicture = async file => { record('pastedPicture', [file]); return /gone|other-profile/.test(file) ? null : 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==' }
  api.typeTerminalWords = async key => { record('typeTerminalWords', [key]); delete runnerFind(key).words; runnerChanged() }
  // The window's own buttons: maximized or not, as main tells it.
  let maximized = false
  api.isMaximized = async () => maximized
  api.maximize = () => { record('maximize', []); maximized = !maximized; emit('onMaximized', maximized) }
  api.pickRunnerFolder = async () => { record('pickRunnerFolder', []); return 'C:\\work\\picked' }
  api.pickTaskBoxFolder = async () => { record('pickTaskBoxFolder', []); return 'C:\\work\\chosen-for-box' }
  api.openTaskBox = async opening => { record('openTaskBox', [opening]) }
  api.assignRemoteTask = async (request, files) => {
    record('assignRemoteTask', files ? [request, files.map(file => [file.name, file.bytes.length])] : [request])
    if (fixture.remoteStartRecovery && request.kind === 'new') return new Promise(resolve => {
      loseStartReply = () => { setStartHostOnline(false); resolve({ startPending: true }) }
    })
    if (fixture.remoteFolderSetup && request.kind === 'new' && request.runner === 'claude' && !remoteFolderApproved)
      throw new Error('Review this folder in Claude Code before starting the task.')
    return {}
  }
  // What the box was opened with before its page listened (its first opening), when a test gives it one.
  api.taskBoxOpening = async () => clone(fixture.taskBoxOpening ?? null)
  // What the corner notices showed before their pages listened, when a test gives it.
  api.callNoticeNow = async () => { record('callNoticeNow', []); return clone(fixture.callNoticeNow ?? null) }
  api.keysNoticeNow = async () => { record('keysNoticeNow', []); return clone(fixture.keysNoticeNow ?? null) }
  // The to-do list, in memory: the lines of its file, each with the words it had when it was shown.
  const todoItems = fixture.savedTasks ?? (fixture.scenario === 'tasks' ? [
    { text: 'Review the onboarding copy', done: false },
    { text: 'Fix the login redirect', done: false, task: 'claude:s2' },
    { text: 'Write the release notes', done: false, task: 'claude:s3' },
    { text: 'Send the invoice to Marta', done: true }
  ] : fixture.scenario === 'geni' ? [{ text:'Rebuild the pricing page', done:false, task:'claude:s2' }] : [])
  // Chat tests opt into a saved checklist. The default data deliberately
  // leaves sessions unassigned and uses independent task titles.
  const saveSession = (row, key = row.key) => todoItems.push({ text: row.title, done: false, task: key })
  if (fixture.linkSessions) {
    todoItems.splice(0)
    for (const row of runnerTasks) saveSession(row)
    for (const host of remoteForChecklist) for (const row of host.tasks) saveSession(row, 'remote:' + host.device + ':' + row.key)
  }
  const todoView = () => ({ items: todoItems.map((item, line) => ({ line, workId: item.workId, text: item.text, done: item.done, ...(item.task ? { task: item.task } : {}) })), file: 'C:\\Users\\demo\\AppData\\Roaming\\Togle\\to-do.md' })
  const todoAt = ref => { const item = todoItems[ref.line]; if (!item || item.text !== ref.text) throw new Error('The list changed while you were looking at it. Look at it again.'); return item }
  api.todoList = async () => clone(todoView())
  api.addTodo = async text => { record('addTodo', [text]); if (!text.trim()) throw new Error('Say what the item is.'); todoItems.push({ text: text.trim(), done: false }); return clone(todoView()) }
  api.setTodoDone = async (ref, done) => { record('setTodoDone', [ref, done]); todoAt(ref).done = done; return clone(todoView()) }
  api.editTodo = async (ref, text) => { record('editTodo', [ref, text]); todoAt(ref).text = text; return clone(todoView()) }
  api.removeTodo = async ref => { record('removeTodo', [ref]); todoAt(ref); todoItems.splice(ref.line, 1); return clone(todoView()) }
  // What calls left for today, in the scenario with a to-do list: names to confirm, notes ready, to-dos that are the person's.
  api.clearTodos = async refs => {
    refs.forEach(todoAt)
    for (const line of refs.map(ref => ref.line).sort((a,b) => b-a)) todoItems.splice(line, 1)
    emit('onTodoChanged')
    return clone(todoView())
  }
  const reviewedTodos = new Set()
  api.reviewMeetingTodo = async (call, text, action) => {
    record('reviewMeetingTodo', [call, text, action])
    const key = JSON.stringify([call, text])
    if (!reviewedTodos.has(key) && action === 'add') todoItems.push({ text: text.replace(/\.$/, ''), done: false })
    reviewedTodos.add(key)
    emit('onTodoChanged')
    return clone(todoView())
  }
  api.meetingOffers = async callId => {
    const offers = fixture.scenario === 'tasks' ? {
      calls: [{ id: 'sprint', title: 'Sprint review', startedAt: Date.now() - 3600_000, notes: true, toConfirm: 2 }, { id: 'planning', title: 'Planning sync', startedAt: Date.now() - 7200_000, notes: true, toConfirm: 0 }],
      items: [{ callId: 'planning', title: 'Planning sync', startedAt: Date.now() - 7200_000, text: 'Send the API timeline to Dario.' }, { callId: 'planning', title: 'Planning sync', startedAt: Date.now() - 7200_000, text: 'Book the staging review.' }]
    } : { calls: [], items: [] }
    const meeting = sessions.find(call => call.id === callId)
    if (meeting?.title === 'Acme renewal') offers.items = ['Send the report.', 'Book the review.'].map(text => ({ callId, title: meeting.title, startedAt: meeting.startedAt, text }))
    offers.items = offers.items.filter(item => (!callId || callId === item.callId) && !reviewedTodos.has(JSON.stringify([item.callId, item.text])))
    return clone(offers)
  }
  api.linkTodo = async (ref, task) => { record('linkTodo', [ref, task]); const item = todoAt(ref); if (task) item.task = task; else delete item.task; return clone(todoView()) }
  api.showTodoFile = async () => { record('showTodoFile', []) }
  // F8 Show's overlay: the frozen screen it shows, and the picture it gives back (its first bytes and its size, from the
  // PNG's header).
  api.showPicture = async () => fixture.showPicture ?? null
  api.showDone = png => { const view = new DataView(png.buffer, png.byteOffset, png.byteLength); record('showDone', [{ head: [...png.slice(0, 8)], width: view.getUint32(16), height: view.getUint32(20), png: Buffer.from(png).toString('base64') }]) }
  api.showCancel = () => { record('showCancel', []) }
  // How long main takes to answer, per call, in milliseconds (`fixture.slow`, or later togleUITest.slow), and a call that fails
  // once (togleUITest.failNext): the waits of the real app, made visible. A call neither slowed nor failing answers as before.
  const slow = { ...(fixture.slow ?? {}) }
  const failOnce = new Set()
  for (const name of Object.keys(api)) {
    const answer = api[name]
    if (typeof answer !== 'function' || name.startsWith('on')) continue
    api[name] = (...args) => {
      if (!slow[name] && !failOnce.has(name)) return answer(...args)
      const failing = failOnce.delete(name)
      return new Promise((resolve, reject) => setTimeout(() => {
        if (failing) return reject(new Error('It did not answer.'))
        try { Promise.resolve(answer(...args)).then(resolve, reject) } catch (error) { reject(error) }
      }, slow[name] ?? 0))
    }
  }
  if (fixture.scenario === 'geni') {
    const { ipcRenderer } = require('electron')
    api.reachState = async () => ({
      available: true, link: 'member', connection: 'on', standing: 'member', canManageDevices: true,
      me: { device: 'pc', name: 'Studio PC', role: 'computer' }, actOnThis: true, acted: [],
      devices: [
        { device: 'pc', name: 'Studio PC', role: 'computer', me: true, online: true, phoneAccess: [{ device: 'phone', access: 'chat', terminal: true }] },
        { device: 'phone', name: 'Pixel', role: 'phone', online: true, remoteControl: true, chatReplies: true }
      ]
    })
    api.geni = async query => {
      record('geni', [query])
      return ipcRenderer.invoke('test:geni', query, current())
    }
    api.meetingMedia = async request => {
      record('meetingMedia', [{ ...request, data: request.data?.byteLength }])
      return ipcRenderer.invoke('test:geni-media', request)
    }
    ipcRenderer.on('test:geni-refresh', () => emit('onGeniChanged'))
    ipcRenderer.on('test:geni-stream', (_, value) => emit('onGeniText', value))
  }
  contextBridge.exposeInMainWorld('togle', api)
  // A noisy call's measurement, as the capture's noise check reports it when the call ends (the audio here is silent).
  const noiseReport = () => ({ analyzedMs: 600000, speechMs: 180000, quietMs: 360000, noisyMs: 162000, bursts: 41, floorDb: -47, peakDb: -38, speechDb: -24, snrDb: 23, verdict: 'noisy', sample: new Float32Array(1600) })
  contextBridge.exposeInMainWorld('togleDev', { silentAudio: !['audio', 'start-failure'].includes(fixture.scenario), ...(fixture.scenario === 'noisy-call' ? { noiseReport } : {}) })
  contextBridge.exposeInMainWorld('togleUITest', {
    finishSharedRecord: () => finishSharedRecord(),
    setReachLink: link => setReachLink(link),
    releasePhoneAccess: () => releasePhoneAccess(),
    confirmQueuedReply: delivery => confirmQueuedReply(delivery),
    setRemoteTask: (key, change) => setRemoteTask(key, change),
    finishCodexLogin: state => finishCodexLogin(state),
    finishLocalSignIn: result => finishLocalSignIn(result),
    setLocalCodex, confirmLocalSwitch: () => { confirmSwitch = true },
    pushRemoteChat: (token, report) => emit('onReachChatUpdate', { token, event: { report } }),
    releaseRemoteReply: (error, delivery) => releaseRemoteReply(error, delivery),
    releaseEarlierHistory: () => releaseEarlierHistory(),
    holdTerminalResponse: op => holdTerminalResponse(op),
    releaseTerminalResponse: error => releaseTerminalResponse(error),
    finishFolderCreation: () => finishFolderCreation(),
    loseStartReply: () => loseStartReply(),
    reconnectStartHost: () => setStartHostOnline(true),
    recordRemoteReply: text => recordRemoteReply(text),
    setExtraTokens: n => { extraTokens = n },
    changeNativeSession: (key, id) => { runnerFind(key).sessionId = id; runnerChanged() },
    publishWeeklyLimit: n => { codexWindows[0].usedPercent = n; emit('onRunnerLimitsChanged', { runner: 'codex', windows: clone(codexWindows) }) },
    setReportedCost: (runner, amount) => { reportedCosts.set(runner, amount) },
    // A session that runs in a terminal asks about a command and the question is held here: it waits, and can be answered.
    // An agent answers a question put to it on a call: the question as it was sent (with where the call is saved), and its words after.
    answerOnCall: (key, question, answer) => {
      const found = runnerFind(key)
      found.history = { entries: [{ id: 400 + ++sequence, at: Date.now(), kind: 'you', text: question + '\n\nA call is saved at "C:\\calls\\live.md".' }, { id: 400 + ++sequence, at: Date.now(), kind: 'agent', text: answer }] }
      found.state = 'idle'; runnerChanged()
    },
    // An agent's own record of a task gains entries (what was said to it, what it did), as it does a moment after a reply is sent.
    // An entry with an id the record already has takes its place (a command that ended).
    recorded: (key, entries) => {
      const found = runnerFind(key), kept = [...(found.history?.entries ?? [])]
      for (const entry of clone(entries)) { const at = kept.findIndex(one => one.id === entry.id); if (at < 0) kept.push(entry); else kept[at] = entry }
      found.history = { ...found.history, entries: kept }; found.updatedAt = Date.now(); runnerChanged()
    },
    askOutside: (key, request) => { const found = runnerFind(key); found.pending = [clone(request)]; found.state = 'waiting'; found.line = 'Wants to run ' + (request.command ?? ''); runnerChanged() },
    // A task of an agent without ACP, in a terminal of Togle's own that has printed `printed` so far.
    terminalTask: (props, printed) => {
      const added = task(props.key, { mine: true, state: 'working', terminal: true, line: 'Working…', ...props })
      runnerTasks.push(added)
      terminals.set(added.key, { text: printed, end: printed.length })
      if (fixture.linkSessions) { saveSession(added); emit('onTodoChanged') }
      runnerChanged()
    },
    // A task Togle runs stops: by the person's Stop, or by itself (an error, or its agent signed out: `extra`).
    stopTask: (key, state, line, extra) => { const found = runnerFind(key); found.state = state; found.line = line; found.pending = []; Object.assign(found, extra ?? {}); runnerChanged() },
    // A task changes by itself: its subject given, it finishes and is new (unless it is on screen), it is touched.
    setTask: (key, props) => { const found = runnerFind(key); Object.assign(found, clone(props)); if (found.fresh && found.key === onScreen) found.fresh = false; runnerChanged() },
    // A task that cannot be sent a call: what giving it the call answers.
    giveFails: (key, problem) => { fixture.giveFails = { ...(fixture.giveFails ?? {}), [key]: problem } },
    // Agents found on this computer, in a scenario that has none by default (Claude Code and Codex).
    agentsFound: on => { fixture.agentsFound = on },
    // The registry of more agents cannot be reached (no connection): Add another agent lists only what is found here.
    catalogOffline: on => { fixture.catalogOffline = on },
    catalogMany: on => { fixture.catalogMany = on },
    // What the window is told of Claude Code's connection to Togle, changed by hand.
    failNextTask: () => { failTask = true },
    signInNeeded: (runner, name, choices) => { signIn = { runner, name, choices: clone(choices) } },
    signInFails: on => { signInFails = on },
    microphone: status => { microphone = clone(status); microphoneChanged() },
    failNextShowMicrophone: message => { showFails = message },
    calls: () => clone(calls), emit, settings: () => clone(fixture.settings),
    failNextAuto: () => { rejectAuto = true }, failNextSettings: () => { rejectSettings = true }, holdNextClear: () => { holdClear = true }, releaseClear: () => { holdClear = false; releaseClear?.() },
    failNextVocabulary: () => { rejectVocabulary = true },
    failNextHistory: () => { rejectHistory = true }, failNextNotes: () => { rejectNotes = true },
    slow: (name, ms) => { if (ms) slow[name] = ms; else delete slow[name] }, failNext: name => { failOnce.add(name) },
    dictationEntry: (id, text) => { const history = historyOf(id); if (!history.enabled) return; history.entries.unshift({ id: 'dictation-' + ++sequence, revision: 'entry-' + sequence, text, originalText: text, startedAt: Date.now() - 3000, finishedAt: Date.now(), destination: 'Slack', outcome: 'inserted' }); histories.set(id, history) },
    notesChanged: (id, text) => { const session = needSession(id); session.summary = text; session.minutes = { state: 'ready', template: 'concise', revision: 'remote-' + ++sequence }; emit('onCallSessions', { id }) }
  })
}
