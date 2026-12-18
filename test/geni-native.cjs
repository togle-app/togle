// Runs inside give-flow's isolated development profile. Exercise the production
// preload, main-process authorization, API model adapter and a real runner hub.
const assert = require('node:assert/strict')
const http = require('node:http')
const fs = require('node:fs')
const path = require('node:path')
const { randomBytes } = require('node:crypto')
const key = () => randomBytes(12).toString('hex')

module.exports = async function checkGeni({ main, invoke, target, said, profile, wait, idle }) {
  const posts = []
  const instruction = 'Verify the Wednesday change.'
  const server = http.createServer(async (req, res) => {
    if (req.method === 'GET') {
      res.writeHead(200, { 'content-type': 'application/json' })
      return res.end(JSON.stringify({ data: [{ id: 'test-deep' }] }))
    }
    let body = ''
    for await (const chunk of req) body += chunk
    const input = JSON.parse(body)
    const manager = input.messages.some(m => m.role === 'system' && String(m.content).includes('personal assistant in Togle'))
    const proposing = manager && input.messages.at(-1).role === 'user' &&
      String(input.messages.at(-1).content).includes('Tell the agent about Wednesday')
    const delta = proposing ? { tool_calls: [{ index: 0, id: 'proposal', function: {
      name: 'session_send', arguments: JSON.stringify({ id: 'S1', text: instruction })
    } }] } : { content: manager ? 'Private test response.' : '{"title":"Example"}' }
    if (manager) posts.push(input)
    res.writeHead(200, { 'content-type': 'text/event-stream' })
    res.end('data: ' + JSON.stringify({ choices: [{ delta }] }) + '\n\ndata: [DONE]\n\n')
  })
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve))
  const dispatch = async q => (await main.webContents.executeJavaScript('window.togle.geni(' + JSON.stringify(q) + ')')).data
  const snapshot = () => dispatch({ op: 'snapshot' })
  const ask = async (text, extra = {}) => dispatch({ op: 'ask', epoch: (await snapshot()).epoch,
    prompt: { mode: 'agents', id: key(), text, ...extra } })
  const submit = async (change, id = key(), epoch) => dispatch({ op: 'change', request: {
    id, change, epoch: epoch ?? (await snapshot()).epoch
  } })
  try {
    await wait(idle(target.key), 'the worker before Geni')
    const connection = await invoke('connections:add', { kind: 'local', label: 'Geni test',
      baseUrl: 'http://127.0.0.1:' + server.address().port + '/v1', model: '' })
    const tasks = Object.fromEntries(['quick', 'deep', 'vision', 'background'].map(lane =>
      [lane, { sourceId: connection.id, model: 'test-' + lane, effort: 'low' }]))
    await invoke('settings:update', { ai: { tasks }, assist: { autoNotes: false, rememberCalls: true } })
    const start = await snapshot()
    assert.equal(start.connection.available, true, start.note)
    assert.equal(start.connection.tools, true)
    assert.equal(start.connection.model, 'test-deep')
    for (const lane of ['quick', 'vision', 'background']) assert.equal(start.connection.routes[lane].model, 'test-' + lane)
    const identity = await ask('What model are you using?')
    assert.equal(identity.work.kind, 'local')
    assert.match(identity.text, /test-vision/)
    assert.ok(start.sessions.find(s => s.id === target.key)?.send)
    assert.throws(() => invoke('geni:query', { op: 'snapshot' }), /main Togle window/)
    const before = await said(target.key)
    const progress = await ask('Get updates', { session: target.key })
    assert.deepEqual(progress.sources, [target.key])
    assert.equal(posts.length, 0, 'reading an agent never calls the local model')
    const reply = await ask('Tell the agent about Wednesday', { session: target.key })
    assert.equal(posts.length, 2)
    assert.equal(posts[0].model, 'test-deep')
    assert.equal(reply.work.model, posts[0].model)
    assert.equal((await snapshot()).presence.latest.model, posts[0].model)
    assert.ok(posts[0].tools.some(t => t.function.name === 'session_send'))
    assert.deepEqual(await said(target.key), before)
    const decision = reply.proposals[0].decision
    assert.equal(decision.id, target.key)
    assert.equal(decision.text, instruction)
    const id = key()
    const send = () => submit({ op: 'session', decision }, id, reply.epoch)
    await Promise.all([send(), send()])
    await wait(idle(target.key), 'approved message to finish')
    assert.deepEqual(await said(target.key), [...before, 'Geni · on your behalf\n' + instruction])
    assert.equal((await snapshot()).activity[0].session, target.key)
    assert.equal(fs.readFileSync(path.join(profile, 'geni.bin')).includes(Buffer.from(instruction)), false)

    const { id: event } = await submit({ op: 'save-event', draft: {
      title: 'Native dry run', calendar: 'local', guests: [], minutes: 20
    } })
    await invoke('session:clear')
    const live = await invoke('session:listening', true, event)
    assert.equal((await snapshot()).events.find(e => e.id === event).call, live.id)
    await invoke('dev:transcript', 'them', 'Is Wednesday available?', 'geni-test-turn')
    const current = await invoke('call:current')
    const privateReply = () => ask('Suggest a reply.', { mode: 'meeting', live: live.id, event, intent: 'reply', turn: current.transcript.at(-1).id })
    const requests = posts.length
    await assert.rejects(privateReply(), /Enable Geni/)
    assert.equal(posts.length, requests, 'notes only sends no live transcript')
    await submit({op:'enable-live', call:live.id})
    const answer = await privateReply()
    assert.equal(answer.text, 'Private test response.')
    assert.equal(posts.at(-1).model, 'test-quick')
    assert.equal(answer.work.model, posts.at(-1).model)
    assert.equal((await snapshot()).presence.latest.kind, 'reply')
    assert.match(JSON.stringify(posts.at(-1).messages), /Is Wednesday available/)
    assert.deepEqual(await dispatch({ op: 'history', event }), [])
    await invoke('session:listening', false)
    assert.ok((await snapshot()).events.find(e => e.id === event).endedAt)
    await ask('Review the call', { mode: 'meeting', after: live.id, event })
    assert.match(JSON.stringify(posts.at(-1).messages), /Is Wednesday available/)
    assert.deepEqual(await dispatch({ op: 'history', event }), [])
    await invoke('calls:delete', live.id)
    assert.equal((await snapshot()).events.find(e => e.id === event).call, undefined)
    const old = (await snapshot()).epoch
    await submit({ op: 'pause', paused: true })
    assert.equal((await snapshot()).paused, true)
    await assert.rejects(submit({ op: 'session', decision }, key(), old), /changed|paused|review|again|expired/i)
    await submit({ op: 'pause', paused: false })
    assert.equal((await snapshot()).paused, false)
    // Two isolated accounts under one desktop. Inspect real loopback model
    // requests and encrypted files rather than just the renderer state.
    const subscription = await invoke('accounts:add', 'Business')
    assert.equal((await invoke('accounts:list')).some(a => a.id === subscription.id && !a.signedIn), true)
    await invoke('accounts:remove', subscription.id)
    assert.equal((await invoke('accounts:list')).some(a => a.id === subscription.id), false)
    const personal = await invoke('connections:add', { kind: 'local', label: 'Home',
      baseUrl: 'http://127.0.0.1:' + server.address().port + '/personal/v1', model: '' })
    await invoke('connections:model', personal.id, personal.revision, 'local-personal')
    const create = async (name, source) => (await submit({ op: 'space-save', revision: (await snapshot()).setup.revision,
      name, source, members: [] })).id
    const company = await create('Company', connection.id)
    await submit({ op: 'assistant-name', name: 'Mira' })
    const preference = 'Put the marigold report first'
    await submit({ op: 'preference', area: 'agents', text: preference })
    const brief = await ask('Prepare my operations brief')
    assert.equal(brief.author, 'Mira')
    assert.equal(brief.work.model, (await snapshot()).connection.model)
    assert.equal(posts.at(-1).model, 'test-deep')
    assert.match(JSON.stringify(posts.at(-1).messages), /marigold report/)
    assert.equal(fs.readFileSync(path.join(profile, 'geni-' + company + '.bin')).includes(Buffer.from(preference)), false)
    const companyContext = (await snapshot()).context
    const home = await create('Personal', personal.id)
    await assert.rejects(async () => invoke('connections:remove', personal.id, true), /workspace/)
    assert.notEqual((await snapshot()).context, companyContext)
    assert.deepEqual((await snapshot()).memory.notes, [])
    await assert.rejects(dispatch({ op: 'history', context: companyContext, mode: 'agents' }), /changed|again|expired/)
    assert.equal((await snapshot()).assistant, 'Geni')
    const day = await ask('How should I plan my day?')
    assert.equal(day.work.model, (await snapshot()).connection.model)
    assert.equal(posts.at(-1).model, 'local-personal')
    assert.doesNotMatch(JSON.stringify(posts.at(-1)), /Mira|marigold|operations brief|Wednesday/)
    await submit({ op: 'space-switch', id: company })
    assert.equal((await snapshot()).memory.notes[0].text, preference)
    assert.equal((await snapshot()).assistant, 'Mira')
    assert.doesNotMatch(JSON.stringify(await dispatch({ op: 'history', mode: 'agents' })), /plan my day/)
    assert.ok(fs.existsSync(path.join(profile, 'geni-' + home + '.bin')))
    await submit({ op: 'space-switch', id: home })
    await submit({ op: 'space-archive', id: home, revision: (await snapshot()).setup.revision })
    await assert.rejects(async () => invoke('connections:remove', personal.id, true), /workspace/)
    await submit({ op: 'space-restore', id: home, revision: (await snapshot()).setup.revision })
    assert.equal((await snapshot()).connection.name, 'Home')
    assert.equal(fs.readFileSync(path.join(profile, 'geni-spaces.bin')).includes(Buffer.from('Company')), false)
    console.log('Geni native checks passed')
  } finally {
    server.closeAllConnections()
    await new Promise(resolve => server.close(resolve))
  }
}
