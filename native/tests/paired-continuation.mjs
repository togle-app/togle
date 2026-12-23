import assert from 'node:assert/strict'
import { randomBytes } from 'node:crypto'
import { readFile } from 'node:fs/promises'
import path from 'node:path'

// Exercise the same stopped CLI, sibling PTYs and local unsent text on each device.
export async function savedSession({client, session, log, until, stopFixture}) {
  const list = async () => (await client.call('list')).data
  const current = async () => (await list()).find(row => row.id === session)
  const chat = async () => (await client.call('codex_chat', {session})).data
  const initial = await current()
  const lines = async file => (await readFile(file, 'utf8')).trimEnd().split(/\r?\n/)
  const [cwd, config, start] = await lines(log)
  assert.match(start, /^--session-id [0-9a-f-]{36}$/)
  const shells = []
  for (let i = 0; i < 2; i++) {
    const opened = await client.call('open_shell', {parent: session})
    assert.equal(opened.result, 'started')
    shells.push(opened.data)
  }
  const privateText = 'Unsent on the owner computer'
  const draft = await client.call('codex_draft', {session, text:privateText, version:(await chat()).draft.version})
  assert.equal(draft.result, 'draft')
  const checkSiblings = async () => {
    const rows = await list()
    assert.deepEqual(rows.filter(row => row.parent === session && !row.ended).map(row => row.pid).sort(),
      shells.map(row => row.pid).sort())
    assert.equal(rows.filter(row => row.id === session).length, 1)
    assert.deepEqual((await chat()).draft, draft.data)
  }
  const stop = async () => {
    await stopFixture(client, session)
    await until(async () => {
      const row = await current()
      return row.ended && row.can_resume && (await chat()).disconnected
    }, 'the stopped master with its saved thread')
    await checkSiblings()
  }
  await stop()
  const checkResumed = async () => {
    const master = await until(async () => {
      const row = await current()
      return !row.ended && (await chat()).ready && row
    }, 'the original conversation back at its CLI prompt')
    assert.notEqual(master.pid, initial.pid)
    assert.equal(master.folder, initial.folder)
    assert.deepEqual(master.cli, initial.cli)
    await checkSiblings()
    const file = path.join(path.dirname(log), 'fixture-' + master.pid + '.txt')
    assert.deepEqual(await lines(file), [cwd, config, start.replace('--session-id', '--resume')])
    return master.pid
  }
  const close = async () => {
    for (const shell of shells) await stopFixture(client, shell.id)
  }
  return {shells, privateText, checkSiblings, stop, current, checkResumed, close}
}

// Ask a computer as a phone of today does, and see its authenticated answers
// before the legacy phone discards new fields.
export function directLine({phone, guest, until}) {
  const sessions = phone.deviceSessions
  const open = sessions.open
  const replies = new Map()
  let tasks
  sessions.open = function(box) {
    const payload = open.call(this, box)
    if (payload && box.from === guest) {
      try {
        const note = JSON.parse(Buffer.from(payload).toString('utf8'))
        if (note.kind === 'phone-report' || note.kind === 'acted') replies.set(note.n, note)
        if (note.kind === 'tasks') tasks = note
      } catch {}
    }
    return payload
  }
  return {
    request: async (body, at = Date.now()) => {
      const n = randomBytes(12).toString('hex')
      await phone.send(guest, {...body, n, at, nativeProtocol:1})
      return until(() => replies.get(n), 'a paired response to ' + body.kind)
    },
    tasks: () => tasks,
    close: () => { sessions.open = open },
  }
}

export async function pairedContinuation({phone, guest, permission, receiptQuery, conversation, ...context}) {
  const {session, until} = context
  const task = String(session)
  const {request, close} = directLine({phone, guest, until})
  const read = async (overrides = {}) => (await request({
    kind:'phone-read', query:{...receiptQuery, native_continue:true, ...overrides},
  })).report
  const act = async (offer, options = {}, at) => {
    const reply = await request({kind:'act', act:{what:'continue-cli', task, ...offer, ...options}}, at)
    assert.equal(reply.kind, 'acted')
    return reply.ok
  }
  try {
    assert.equal((await read()).native_continue, undefined)
    const item = await savedSession(context)
    const stopped = await read()
    assert.equal(stopped.conversation, conversation)
    assert(!JSON.stringify(stopped).includes(item.privateText))
    const offer = stopped.native_continue
    assert(offer, 'The stopped shared CLI must offer Continue')
    assert.equal(offer.conversation, conversation)
    assert.match(offer.token, /^[\w-]{43}$/)
    assert.deepEqual((await read()).native_continue, offer)
    assert.equal((await read({native_continue:false})).native_continue, undefined)
    assert.equal((await read({before:stopped.activity.at(-1).cursor})).native_continue, undefined)
    assert.equal(await act(offer, {task:String(item.shells[0].id)}), false)
    assert.equal(await act(offer, {conversation:'a'.repeat(64)}), false)
    assert.equal(await act(offer, {token:'b'.repeat(43)}), false)
    assert.equal(await act(offer, {interrupt:true}), false)
    assert.equal(await act(offer, {}, Date.now() - 120_000), false)
    assert.equal(await act(offer, {}, Date.now() + 120_000), false)
    for (const grant of ['terminal', 'chat']) {
      const previous = (await read()).native_continue
      assert(previous)
      await permission(grant, false)
      assert.equal((await read()).native_continue, undefined)
      assert.equal(await act(previous), false)
      await permission(grant, true)
      if (grant === 'chat') await permission('terminal', true)
      assert.equal(await act(previous), false)
    }
    assert.equal((await item.current()).ended, true)
    await item.checkSiblings()
    const latest = (await read()).native_continue
    assert(latest && latest.token !== offer.token)
    assert.deepEqual((await Promise.all([act(latest), act(latest)])).sort(), [false, true])
    await item.checkResumed()
    const active = await read()
    assert.equal(active.native_continue, undefined)
    assert.equal(active.conversation, conversation)
    assert.equal(await act(latest), false)
    await item.stop()
    assert.equal(await act(latest), false)
    assert.equal((await item.current()).ended, true)
    await item.close()
    console.log('The phone continued one exact saved CLI once. Two shell PIDs and the desktop draft survived revocation, stale requests and replay.')
  } finally {
    close()
  }
}

// Run in the opposite direction too. Only the group owner can continue
// another computer's saved conversation with both grants.
export async function managingContinuation({root, share, owner, hostId, peer, peerId, restart, until, launchTerminalFixture, stopFixture}) {
  const {session, log, saveTurn} = await launchTerminalFixture(peer, share, 'Managed conversation', path.join(root,'paired-computer'))
  const task = String(session)
  const target = {device:peerId, task}
  const grant = async (permission, enabled) => {
    const saved = await peer.call('set_device_' + permission, {device:hostId, enabled})
    assert.equal(saved.result, 'device_setup')
  }
  const result = ticket => until(async () => {
    const response = await owner.call('device_read', {ticket})
    if (response.result !== 'device_read_pending') return response
  }, 'the managing computer receives a Chat response')
  const read = async () => {
    const start = await owner.call('start_device_read', {...target, rich_chat:true})
    assert.equal(start.result,'device_read_ticket')
    const reply = await result(start.data)
    if (reply.result === 'paired_chat') return reply.data
  }
  const act = async (offer, key = task) => {
    const start = await owner.call('start_device_chat_action', {
      ...target, task:key, request:{kind:'continue', offer},
    })
    assert.equal(start.result,'device_chat_ticket')
    return (await result(start.data.ticket)).result
  }
  await saveTurn('Original question', 'The conversation was saved')
  await grant('chat',true)
  await grant('terminal',true)
  const live = await until(async () => {
    const view = await read()
    return view?.can_send && view
  }, 'the managing computer can send')
  assert(!live.continuation && live.terminal)
  const {runner, conversation, scope, version} = live.draft
  const changed = await owner.call('edit_paired_chat_draft', {...target, runner, conversation, scope, version,
    edit:{kind:'save', text:'My private reply', quote:'The conversation was saved'}})
  assert.equal(changed.result,'paired_chat_draft')
  const item = await savedSession({client:peer, session, log, until, stopFixture})
  const stopped = await read()
  assert.equal(stopped.state, 'stopped')
  assert(stopped.terminal && stopped.continuation)
  assert.deepEqual(stopped.draft,changed.data)
  assert.equal(await act(stopped.continuation,String(item.shells[0].id)), 'error')
  await grant('terminal',false)
  assert(!(await read()).continuation)
  await grant('terminal',true)
  assert.equal(await act(stopped.continuation),'error')
  const current = await read()
  assert(current.continuation && current.continuation.token !== stopped.continuation.token)
  assert.equal(await act(current.continuation),'ok')
  assert.equal(await act(current.continuation),'error')
  await item.checkResumed()
  const resumed = await read()
  assert(resumed.terminal && resumed.can_send && !resumed.continuation)
  assert.deepEqual(resumed.draft, changed.data)
  await item.stop()
  await item.close()
  const previous = await until(async () => {
    const view = await read()
    return view?.continuation && !view.terminal && view
  }, 'only saved history remains once all panes close')
  peer = await restart()
  const fromDisk = await until(async () => {
    const view = await read()
    return view?.continuation && view
  }, 'the managed computer restored the saved conversation')
  assert.deepEqual(fromDisk.draft, changed.data)
  assert.equal(await act(previous.continuation),'error')
  assert.equal(await act(fromDisk.continuation),'ok')
  await until(async () => (await peer.call('codex_chat', {session})).data.ready, 'the restored CLI is ready')
  const restored = await read()
  assert(restored.terminal && restored.can_send && !restored.continuation)
  assert.deepEqual(restored.draft,changed.data)
  assert(restored.messages.some(row => row.text === 'The conversation was saved'))
  assert.equal((await peer.call('codex_chat', {session})).data.draft.text, item.privateText)
  await stopFixture(peer,session)
  await grant('chat',false)
  console.log('Only the manager could continue the paired CLI. Both drafts, the session and its shells survived, and the host rejected obsolete offers across restart.')
  return peer
}
