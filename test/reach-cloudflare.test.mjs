import assert from 'node:assert/strict'
import { createPublicKey, randomBytes, verify } from 'node:crypto'
import { createServer } from 'node:http'
import { EventEmitter, once } from 'node:events'
import { mkdir, mkdtemp, realpath, rm, writeFile } from 'node:fs/promises'
import os from 'node:os'
import path from 'node:path'
import { test } from 'node:test'
import { setTimeout as wait } from 'node:timers/promises'
import { fileURLToPath } from 'node:url'
import { rolldown } from 'rolldown'
import { WebSocketServer } from 'ws'
import { fakeCourier } from './fake-courier.mjs'
import { Book, CourierLink, DeviceChannel, Reach, formatRecoveryKey, groupRecoveryText, handoffKey, issuePass, issueRelayPass, lock, makeIdentity, makeRecoveryKey, recoveryScope,
  pairKey, publicKeys, recoveryPublicKey, signRecoveryText, signedRecoveryAnchor, unlock } from './.build/togle.mjs'
import { Reach as PhoneReach } from './.build/phone-reach.mjs'

const account = 'aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee'
const access = 'fixture-account-token'
const service = 'https://relay.example.test'
const keyPrefix = Buffer.from('302a300506032b6570032100', 'hex')

function signed(key, text, signature) {
  const publicKey = createPublicKey({ key: Buffer.concat([keyPrefix, Buffer.from(key, 'base64url')]), type: 'spki', format: 'der' })
  return verify(null, Buffer.from(text), publicKey, Buffer.from(signature, 'base64url'))
}

function memoryStore() {
  const values = new Map()
  return { values, read: async name => structuredClone(values.get(name) ?? null), write: async (name, value) => values.set(name, structuredClone(value)) }
}

async function until(check, label) {
  const deadline = Date.now() + 6000
  do {
    if (check()) return
    await wait(15)
  } while (Date.now() < deadline)
  assert.fail('Timed out waiting for ' + label)
}

async function cloudflareForBuild(hosted) {
  const build = await rolldown({
    input: fileURLToPath(new URL('../src/main/reach/cloudflare.ts', import.meta.url)),
    platform: 'node',
    resolve: { alias: { '@shared': fileURLToPath(new URL('../src/shared', import.meta.url)) } },
    transform: { define: { __TOGLE_USE_HOSTED_CLOUDFLARE_RELAY__: String(hosted) } }
  })
  try {
    const { output: [entry] } = await build.generate({ format: 'esm' })
    return await import('data:text/javascript;base64,' + Buffer.from(entry.code).toString('base64'))
  } finally {
    await build.close()
  }
}

test('hosted builds use the Cloudflare relay by default and an empty override disables it', async () => {
  const [hosted, local] = await Promise.all([cloudflareForBuild(true), cloudflareForBuild(false)])
  assert.equal(hosted.cloudflareRelayUrl(undefined), 'wss://togle-courier.togle.app/v1')
  assert.equal(hosted.cloudflareRelayUrl(''), undefined)
  assert.equal(hosted.cloudflareRelayUrl('wss://untrusted.example/v1'), undefined)
  assert.equal(local.cloudflareRelayUrl(undefined), undefined)
  const override = 'wss://togle-courier.togle.workers.dev/v1'
  assert.equal(hosted.cloudflareRelayUrl(override), override)
  assert.equal(local.cloudflareRelayUrl(override), override)
})

test('forbidden Cloudflare admission backs off and cancels when the link stops', async () => {
  const { cloudflareRelayUrl, requestCloudflareAdmission } = await cloudflareForBuild(true)
  let status = 403
  const post = async () => new Response(null, { status })
  const identity = makeIdentity()
  const controller = new AbortController()
  const admit = () => requestCloudflareAdmission(cloudflareRelayUrl(), identity, { account, pass: 'fixture' }, access, controller.signal, undefined, post)

  const result = admit().then(() => 'admitted', error => error.name)
  assert.equal(await Promise.race([result, wait(25, 'backing off')]), 'backing off')
  controller.abort()
  assert.equal(await result, 'AbortError')

  status = 503
  await assert.rejects(requestCloudflareAdmission(cloudflareRelayUrl(), identity, { account, pass: 'fixture' }, access, new AbortController().signal, undefined, post),
    /could not admit/)
})

test('Cloudflare reports only recognized timings from a successful admission', async () => {
  const { cloudflareRelayUrl, requestCloudflareAdmission } = await cloudflareForBuild(true)
  const identity = makeIdentity()
  const token = 'fixture.' + 'a'.repeat(86)
  const stages = []
  let grant = { token, expiresAt: Date.now() + 60_000 }
  let header = 'togle-auth;dur=40, togle-owner;dur=17, togle-member;dur=-10, togle-policy;dur=0, ' +
    'togle-lookup;dur=21, togle-worker;dur=61, cfEdge;dur=42, unrelated;desc="ignored"'
  const post = async () => {
    await wait(60)
    return Response.json(grant, { headers: header ? { 'Server-Timing': header } : {} })
  }
  const admit = () => requestCloudflareAdmission(cloudflareRelayUrl(), identity, { account, pass: 'fixture' }, access,
    new AbortController().signal, value => stages.push(value), post)
  assert.equal(await admit(), token)
  assert.ok(stages[0].requestMs >= 45)
  const { requestMs: _requestMs, ...worker } = stages[0]
  assert.deepEqual(worker, { authMs: 40, ownerMs: 17, policyMs: 0, lookupMs: 21, workerMs: 61 })

  header = undefined
  assert.equal(await admit(), token)
  assert.deepEqual(Object.keys(stages[1]), ['requestMs'])

  header = 'togle-worker;dur=10'
  grant = { ...grant, token: 'invalid' }
  await assert.rejects(admit(), /invalid admission/)
  assert.equal(stages.length, 2)
})

test('Node upgrades on the admission socket when the relay keeps it open', async t => {
  const { requestCloudflareAdmission } = await cloudflareForBuild(true)
  for (const keepAlive of [true, false]) {
    await t.test(keepAlive ? 'reuses the connection' : 'opens a new connection when the relay closes it', async t => {
      const identity = makeIdentity()
      const token = 'fixture.' + 'a'.repeat(86)
      const body = Promise.withResolvers()
      let admittedOn, upgradedOn, receivedAuthorization, acceptedEncoding
      const server = createServer((request, response) => {
        admittedOn = request.socket
        acceptedEncoding = request.headers['accept-encoding']
        request.resume()
        response.writeHead(200, { Connection: keepAlive ? 'keep-alive' : 'close', 'Content-Type': 'application/json' })
        response.flushHeaders()
        void body.promise.then(() => response.end(JSON.stringify({ token, expiresAt: Date.now() + 60_000 })))
      })
      const sockets = new WebSocketServer({ noServer: true })
      server.on('upgrade', (request, socket, head) => {
        upgradedOn = socket
        receivedAuthorization = request.headers.authorization
        sockets.handleUpgrade(request, socket, head, ws => {
          ws.send(JSON.stringify({ t: 'welcome', member: true, owner: identity.device, connection: 'on', online: [] }))
        })
      })
      server.listen(0, '127.0.0.1')
      await once(server, 'listening')
      const url = 'ws://127.0.0.1:' + server.address().port + '/v1'
      const link = new CourierLink({ url, identity, kind: 'computer',
        admission: signal => requestCloudflareAdmission(url, identity, { account, pass: 'fixture' }, access, signal) })
      t.after(async () => {
        body.resolve()
        link.stop()
        for (const peer of sockets.clients) peer.terminate()
        server.closeAllConnections()
        await new Promise(resolve => server.close(resolve))
      })
      link.start()
      await until(() => admittedOn, 'admission headers')
      assert.equal(upgradedOn, undefined, 'the upgrade waits until the admission body is available')
      body.resolve()
      await until(() => link.state === 'member', 'the WebSocket welcome')
      assert.equal(acceptedEncoding, 'identity')
      assert.equal(receivedAuthorization, 'Bearer ' + token)
      assert.equal(admittedOn === upgradedOn, keepAlive)
    })
  }
})

test('stopping the link aborts a Node admission with a held response body', async t => {
  const { requestCloudflareAdmission } = await cloudflareForBuild(true)
  const identity = makeIdentity()
  let started = false, closed = false, opens = 0
  const server = createServer((request, response) => {
    request.resume()
    response.on('close', () => { closed = true })
    response.writeHead(200, { 'Content-Type': 'application/json' })
    response.write('{"token":')
    started = true
  })
  server.listen(0, '127.0.0.1')
  await once(server, 'listening')
  const url = 'ws://127.0.0.1:' + server.address().port + '/v1'
  const link = new CourierLink({ url, identity, kind: 'computer',
    admission: signal => requestCloudflareAdmission(url, identity, { account, pass: 'fixture' }, access, signal),
    open: () => { opens++; throw new Error('Unexpected socket') } })
  t.after(async () => {
    link.stop()
    server.closeAllConnections()
    await new Promise(resolve => server.close(resolve))
  })
  link.start()
  await until(() => started, 'the partial response')
  link.stop()
  await until(() => closed, 'admission cancellation')
  assert.equal(opens, 0)
  assert.equal(link.state, 'off')
})

test('Node does not follow an admission redirect', async t => {
  const { requestCloudflareAdmission } = await cloudflareForBuild(true)
  const paths = []
  const server = createServer((request, response) => {
    paths.push(request.url)
    request.resume()
    response.writeHead(307, { Location: '/another-endpoint' }).end()
  })
  server.listen(0, '127.0.0.1')
  await once(server, 'listening')
  t.after(async () => {
    server.closeAllConnections()
    await new Promise(resolve => server.close(resolve))
  })
  const url = 'ws://127.0.0.1:' + server.address().port + '/v1'
  await assert.rejects(requestCloudflareAdmission(url, makeIdentity(), { account, pass: 'fixture' }, access, new AbortController().signal),
    /redirected/)
  assert.deepEqual(paths, ['/v1/admission'])
})

test('Cloudflare measures held connection stages and retries a dropped socket in 250 ms', async t => {
  const sockets = [], admissions = [], timings = []
  const link = new CourierLink({ url: 'wss://relay.example.test/v1', identity: makeIdentity(), kind: 'server',
    admission: () => { const gate = Promise.withResolvers(); admissions.push(gate); return gate.promise },
    open: () => {
      const socket = Object.assign(new EventEmitter(), { readyState: 1, send() {}, close() {}, terminate() {} })
      sockets.push(socket)
      return socket
    }, timing: sample => timings.push(sample) })
  t.after(() => link.stop())
  link.start()
  assert.equal(sockets.length, 0)
  await wait(35)
  admissions[0].resolve('fixture-admission')
  await until(() => sockets.length === 1, 'the held admission to finish')
  const socket = sockets[0]
  await wait(35)
  socket.emit('open')
  await wait(35)
  socket.emit('message', JSON.stringify({ t: 'challenge', nonce: 'fixture-nonce' }), false)
  await wait(35)
  assert.deepEqual(timings, [])
  socket.emit('message', JSON.stringify({ t: 'welcome', member: true, online: [] }), false)
  assert.equal(link.state, 'member')
  assert.equal(timings[0].outcome, 'welcome')
  for (const stage of ['admissionMs', 'upgradeMs', 'challengeMs', 'proofMs']) assert.ok(timings[0][stage] >= 25, stage)
  assert.ok(timings[0].elapsedMs >= 100)
  assert.doesNotMatch(JSON.stringify(timings), /fixture|example/)

  t.mock.method(Math, 'random', () => 0.5)
  t.mock.timers.enable({ apis: ['setTimeout'] })
  socket.emit('close')
  t.mock.timers.tick(249)
  assert.equal(admissions.length, 1)
  t.mock.timers.tick(1)
  assert.equal(admissions.length, 2)
  admissions[1].reject(new Error('fixture-admission-error'))
  await new Promise(resolve => setImmediate(resolve))
  assert.equal(timings[1].outcome, 'admission-failed')
  assert.equal(timings[1].attempt, 2)
  assert.ok(timings[1].retryWaitMs >= 0)
  t.mock.timers.tick(1_999)
  assert.equal(admissions.length, 2)
  t.mock.timers.tick(1)
  assert.equal(admissions.length, 3, 'continued failures use the existing backoff')
  for (const delay of [5_000, 10_000, 12_500, 12_500]) {
    const count = admissions.length
    admissions.at(-1).reject(new Error('fixture-admission-error'))
    await new Promise(resolve => setImmediate(resolve))
    t.mock.timers.tick(delay - 1)
    assert.equal(admissions.length, count)
    t.mock.timers.tick(1)
    assert.equal(admissions.length, count + 1, 'the retry delay stays bounded during a long outage')
  }
})

test('a desktop wake keeps an active socket and reconnects when the relay goes silent', async t => {
  const sockets = []
  let admissions = 0
  const identity = makeIdentity()
  const link = new CourierLink({ url: 'wss://relay.example.test/v1', identity, kind: 'computer',
    admission: async () => { admissions++; return 'fixture-admission' },
    open: () => {
      const sent = []
      const socket = Object.assign(new EventEmitter(), { readyState: 1, sent, close() {},
        send(data) { sent.push(JSON.parse(data)) },
        terminate() { this.readyState = 3; this.emit('close') }
      })
      sockets.push(socket)
      return socket
    }
  })
  t.after(() => link.stop())
  t.mock.timers.enable({ apis: ['setTimeout'] })
  const receive = (socket, frame) => socket.emit('message', JSON.stringify(frame), false)
  const welcome = { t: 'welcome', member: true, connection: 'on', online: [] }
  link.start()
  await Promise.resolve()
  const socket = sockets[0]
  receive(socket, welcome)

  const presence = once(link, 'presence')
  link.resumeConnection()
  link.resumeConnection()
  assert.equal(socket.sent.length, 1, 'overlapping wake and network events share a check')
  assert.equal(socket.sent[0].t, 'devices')
  t.mock.timers.tick(4_999)
  assert.equal(link.state, 'member')
  receive(socket, { t: 'ok', id: socket.sent[0].id, devices: [] })
  assert.deepEqual(await presence, [[]])
  assert.equal(admissions, 1, 'a responsive connection stays open')

  link.resumeConnection()
  receive(socket, { t: 'error', id: socket.sent[1].id, code: 'later', message: 'Try again later.' })
  await Promise.resolve()
  assert.equal(link.state, 'member', 'a relay error also proves the connection is alive')

  link.resumeConnection()
  const peer = makeIdentity().device
  const separate = link.request({ t: 'devices', device: peer })
  receive(socket, { t: 'ok', id: socket.sent.at(-1).id, devices: [] })
  await separate
  t.mock.timers.tick(5_000)
  await Promise.resolve()
  assert.equal(link.state, 'member', 'a separate reply keeps the socket open during a missing roster reply')
  t.mock.timers.tick(20_000)
  assert.deepEqual(socket.sent.map(frame => frame.t), Array(5).fill('devices'))
  receive(socket, { t: 'box', box: { from: peer, to: identity.device, nonce: 'fixture', box: 'sealed' }, at: 1 })
  t.mock.timers.tick(12_000)
  await Promise.resolve()
  assert.equal(link.state, 'member', 'a session message also keeps the socket open')
  t.mock.timers.tick(20_000)
  assert.equal(socket.sent.length, 6)
  assert.equal(socket.sent.at(-1).t, 'devices')
  t.mock.timers.tick(12_000)
  await Promise.resolve()
  assert.equal(link.state, 'connecting', 'an unanswered check discards the stale socket')
  assert.equal(admissions, 1)
  link.resumeConnection()
  link.resumeConnection()
  assert.equal(admissions, 2, 'the network event skips backoff without duplicating admission')
  await Promise.resolve()
  receive(sockets[1], welcome)
  assert.equal(link.state, 'member')
  link.stop()
  link.resumeConnection()
  assert.equal(admissions, 2, 'a stopped connection stays off')
})

test('desktop network return shortens a pending check and keeps responsive Cloudflare sockets', async t => {
  const sent = []
  const socket = Object.assign(new EventEmitter(), { readyState: 1, close() {},
    send(data) { sent.push(JSON.parse(data)) },
    terminate() { this.readyState = 3; this.emit('close') }
  })
  const link = new CourierLink({ url: 'wss://relay.example.test/v1', identity: makeIdentity(), kind: 'computer',
    admission: async () => 'fixture-admission', open: () => socket })
  t.after(() => link.stop())
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'] })
  const tick = ms => t.mock.timers.tick(ms)
  const receive = frame => socket.emit('message', JSON.stringify(frame), false)
  link.start()
  await Promise.resolve()
  receive({ t: 'welcome', member: true, connection: 'on', online: [] })

  link.resumeConnection('network')
  const lookup = link.request({ t: 'devices', device: makeIdentity().device })
  receive({ t: 'ok', id: sent.at(-1).id, devices: [] })
  await lookup
  tick(2_000)
  await Promise.resolve()
  assert.equal(link.state, 'member', 'the other reply establishes liveness')

  link.resumeConnection()
  assert.equal(sent.length, 3, 'the previous network check finished at its short deadline')
  tick(100)
  link.resumeConnection('network')
  tick(1_999)
  link.resumeConnection('network')
  assert.equal(sent.length, 3, 'the network events share the pending check')
  assert.equal(link.state, 'member')
  tick(1)
  await Promise.resolve()
  assert.equal(link.state, 'connecting', 'the network event shortens the earlier wake deadline')
})

test('Cloudflare uses control pings between roster checks and falls back if pongs are lost', async t => {
  const sent = []
  const pings = []
  const socket = Object.assign(new EventEmitter(), { readyState: 1, close() {},
    send(data) { sent.push(JSON.parse(data)) },
    ping(data) { pings.push(data) },
    terminate() { this.emit('close') }
  })
  const link = new CourierLink({ url: 'wss://relay.example.test/v1', identity: makeIdentity(), kind: 'server',
    admission: async () => 'fixture-admission', open: () => socket })
  t.after(() => link.stop())
  t.mock.timers.enable({ apis: ['setTimeout'] })
  const tick = ms => t.mock.timers.tick(ms)
  const receive = frame => socket.emit('message', JSON.stringify(frame), false)
  const roster = () => receive({ t: 'ok', id: sent.at(-1).id, devices: [] })
  const pong = () => socket.emit('pong', pings.at(-1))
  link.start()
  await Promise.resolve()
  receive({ t: 'welcome', member: true, connection: 'on', online: [] })

  tick(20_000)
  assert.equal(pings.length, 1)
  assert.deepEqual(sent, [], 'idle keepalive leaves the application channel quiet')
  socket.emit('pong', Buffer.from('unrelated'))
  tick(4_999)
  assert.equal(pings.length, 1)
  pong()
  tick(20_000)
  assert.equal(pings.length, 2)
  assert.deepEqual(sent, [])
  pong()
  tick(20_000)
  assert.deepEqual(sent.map(frame => frame.t), ['devices'], 'periodic reconciliation still refreshes the roster')
  roster()
  await Promise.resolve()

  tick(20_000)
  assert.equal(pings.length, 3)
  tick(5_000)
  assert.deepEqual(sent.map(frame => frame.t), ['devices', 'devices'], 'a lost pong falls back to the application check')
  pong()
  roster()
  await Promise.resolve()
  assert.equal(link.state, 'member', 'a successful roster reply keeps the connection open')
  tick(20_000)
  assert.equal(pings.length, 3, 'the socket keeps using the compatible check')
  assert.equal(sent.length, 3)
  tick(12_000)
  await Promise.resolve()
  assert.equal(link.state, 'connecting', 'missing application replies still trigger reconnect')
})

const fixtureServerRegistration = `enrolled.${'s'.repeat(86)}`
const fixtureRecoveryGrant = `recovery.${'r'.repeat(86)}`

async function fastCourier(now = Date.now, deliver = (_box, forward, reply) => { forward(); reply() }, reconnect = false, registerServers = false,
  { restore, guest, recoveryConfigured, recover, decline, handoff, enroll } = {}) {
  const sockets = new WebSocketServer({ noServer: true })
  const members = new Map()
  const memberKinds = new Map()
  const credentials = new Map()
  const invitations = new Map()
  const attempted = []
  const serverRegistrations = []
  const setups = []
  const deliveries = []
  const errors = []
  let holdServer = Promise.withResolvers()
  let origin
  const server = createServer(async (request, response) => {
    if (request.method !== 'POST' || !['/v1/admission', '/v1/groups', '/v1/groups/recover', '/v1/groups/reconnect', '/v1/invitations/admission'].includes(request.url)) return response.writeHead(404).end()
    try {
      const chunks = []
      for await (const chunk of request) chunks.push(chunk)
      const body = JSON.parse(Buffer.concat(chunks).toString())
      if (request.url === '/v1/invitations/admission' && enroll) {
        const invite = invitations.get(body.invitation)
        assert.ok(invite)
        const { guest, at, signature } = body
        assert.ok(signed(guest.sign, 'togle-courier-invitation-proof-v1\n' +
          JSON.stringify({ origin, invitation: body.invitation, guest, at }), signature))
        const token = randomBytes(24).toString('base64url') + '.' + randomBytes(64).toString('base64url')
        credentials.set(token, { ...guest, owner: invite.owner, invitation: body.invitation })
        return response.writeHead(200, { 'Content-Type': 'application/json' }).end(JSON.stringify({ token, expiresAt: invite.expiresAt }))
      }
      if (request.url === '/v1/groups/reconnect') {
        if (!handoff) return response.writeHead(404).end()
        const result = await handoff(body, request.headers.authorization, origin)
        return response.writeHead(200, { 'Content-Type': 'application/json' }).end(JSON.stringify(result))
      }
      if (request.url === '/v1/groups/recover') {
        if (!recover) return response.writeHead(404).end()
        assert.equal(request.headers.authorization, 'Bearer ' + access)
        assert.equal(body.account, account)
        assert.equal(body.previousOwner, recover.owner)
        const message = groupRecoveryText({ origin, ...body })
        assert.ok(signed(body.owner.sign, message, body.signature))
        assert.ok(signed(recover.key, message, body.recoveryProof))
        return response.writeHead(201, { 'Content-Type': 'application/json' }).end(JSON.stringify({ owner: body.owner.device, recoveryConfigured: true }))
      }
      if (request.url === '/v1/groups') {
        const { owner, recovery, at, signature } = body
        assert.equal(request.headers.authorization, 'Bearer ' + access)
        assert.equal(body.account, account)
        assert.ok(signed(owner.sign, 'togle-courier-group-setup-v1\n' + JSON.stringify({ origin, account, owner, recovery, at }), signature))
        setups.push(owner.device)
        return response.writeHead(201, { 'Content-Type': 'application/json' }).end(JSON.stringify({ owner: owner.device, recoveryConfigured: true }))
      }
      const { owner, pass, deviceProof } = body
      const [payload, signature] = pass.split('.')
      const member = JSON.parse(Buffer.from(payload, 'base64url').toString())
      assert.equal(member.owner, owner.device)
      assert.equal(member.account, account)
      assert.equal('name' in member, false)
      assert.equal('presence' in member, false)
      assert.ok(signed(owner.sign, 'togle-courier-roster-pass-v1\n' + payload, signature))
      assert.ok(member.issuedAt <= now() && member.expiresAt > now(), 'the presented pass is current')
      attempted.push(member.kind)
      if (member.kind === 'server') {
        serverRegistrations.push(body.serverRegistration)
        assert.equal(request.headers.authorization, undefined)
        assert.equal(deviceProof.account, account)
        assert.ok(signed(member.sign,
          'togle-courier-device-admission-v1\n' + JSON.stringify({ origin, pass, at: deviceProof.at }), deviceProof.signature))
        await holdServer.promise
      } else {
        assert.equal(request.headers.authorization, 'Bearer ' + access)
        assert.equal(deviceProof, undefined)
      }
      if (response.destroyed) return
      const refused = decline?.(member, origin)
      if (refused) return response.writeHead(403, { 'Content-Type': 'application/json' }).end(JSON.stringify(refused))
      const token = randomBytes(24).toString('base64url') + '.' + randomBytes(64).toString('base64url')
      credentials.set(token, member)
      const issuedAt = Date.now()
      response.writeHead(200, { 'Content-Type': 'application/json', 'Server-Timing': 'togle-lookup;dur=21' })
        .end(JSON.stringify({ token, expiresAt: issuedAt + 60_000,
          reconnectUntil: reconnect ? issuedAt + 30_000 : undefined,
          serverRegistration: registerServers && member.kind === 'server' ? fixtureServerRegistration : undefined }))
    } catch (error) {
      errors.push(error)
      response.writeHead(403).end()
    }
  })
  server.on('upgrade', (request, socket, head) => {
    try {
      const member = credentials.get((request.headers.authorization ?? '').replace(/^Bearer /, ''))
      assert.ok(member)
      assert.equal(request.url, member.invitation ? '/v1/pair?handshake=early' : '/v1?handshake=early')
      sockets.handleUpgrade(request, socket, head, ws => {
        const send = frame => ws.send(JSON.stringify(frame))
        const nonce = randomBytes(32).toString('base64url')
        let active = false
        send({ t: 'challenge', nonce })
        ws.on('message', raw => {
          try {
            const frame = JSON.parse(String(raw))
            if (!active) {
              assert.deepEqual(Object.keys(frame).sort(), ['signature', 't'])
              assert.equal(frame.t, 'prove')
              assert.ok(signed(member.sign, 'togle-courier-hello\n' + JSON.stringify({ device: member.device, nonce }), frame.signature))
              active = true
              if (member.invitation || guest?.(member)) {
                send({ t: 'welcome', member: false, online: [], ...(member.invitation ? { owner: member.owner } : {}) })
                return
              }
              send({ t: 'welcome', member: true, owner: member.owner, connection: 'on', online: [...members.keys()],
                ...(restore && member.device === member.owner ? { restoreRoster: true } : {}),
                ...(recoveryConfigured && member.device === member.owner ? { recoveryConfigured: true } : {}) })
              for (const peer of members.values()) peer.send(JSON.stringify({ t: 'online', device: member.device, online: true }))
              members.set(member.device, ws)
              memberKinds.set(member.device, member.kind)
              return
            }
            if (enroll && frame.t === 'invite-open') {
              const room = randomBytes(16).toString('base64url') + '.' + 's'.repeat(86)
              const expiresAt = now() + 60_000
              invitations.set(room, { opener: ws, inviter: member.device, owner: member.owner, session: frame.session, expiresAt })
              send({ t: 'ok', id: frame.id, room, expiresAt })
              return
            }
            if (enroll && frame.t === 'invite-join') {
              assert.equal(member.invitation, frame.room)
              const invite = invitations.get(frame.room)
              assert.ok(invite)
              invite.guest = ws
              invite.candidate = member
              send({ t: 'ok', id: frame.id, room: frame.room, session: invite.session, expiresAt: invite.expiresAt })
              invite.opener.send(JSON.stringify({ t: 'room-peer', room: frame.room }))
              return
            }
            if (enroll && frame.t === 'room-say') {
              const invite = invitations.get(frame.room)
              if (!invite) return
              const target = ws === invite.opener ? invite.guest : invite.opener
              target?.send(JSON.stringify({ t: 'room-say', room: frame.room, data: frame.data }))
              return
            }
            if (enroll && frame.t === 'room-close') {
              const invite = invitations.get(frame.room)
              invitations.delete(frame.room)
              const target = ws === invite?.opener ? invite?.guest : invite?.opener
              if (target?.readyState === 1) target.send(JSON.stringify({ t: 'room-closed', room: frame.room, reason: 'closed' }))
              return
            }
            if (enroll && frame.t === 'enroll') {
              assert.equal(member.device, member.owner)
              const invite = frame.room ? invitations.get(frame.room) : [...invitations.values()].find(candidate => candidate.opener === ws)
              assert.equal(invite?.candidate?.device, frame.device)
              if (frame.room) assert.equal(invite.inviter, frame.approvedBy)
              enroll(frame, () => send({ t: 'ok', id: frame.id }))
              return
            }
            if (enroll && frame.t === 'forget') {
              members.get(frame.device)?.close()
              send({ t: 'ok', id: frame.id })
              return
            }
            if (frame.t === 'devices') {
              send({ t: 'ok', id: frame.id, devices: [...members.keys()].filter(device => !frame.device || frame.device === device)
                .map(device => ({ device, kind: memberKinds.get(device), online: true })) })
              return
            }
            if (frame.t === 'restore-roster' && restore) {
              restore(frame, code => send(code ? { t: 'error', id: frame.id, code, message: 'Retry shortly.' } : { t: 'ok', id: frame.id }))
              return
            }
            assert.equal(frame.t, 'send')
            assert.equal(frame.box.from, member.device)
            const peer = members.get(frame.box.to)
            if (!peer) return send({ t: 'error', id: frame.id, code: 'later', message: 'The peer is offline.' })
            deliveries.push(frame.box)
            deliver(frame.box, () => peer.send(JSON.stringify({ t: 'box', box: frame.box, at: Date.now() })),
              () => send({ t: 'ok', id: frame.id, queued: false }))
          } catch (error) { errors.push(error); ws.close(1008) }
        })
        ws.on('close', () => {
          if (members.get(member.device) !== ws) return
          members.delete(member.device)
          memberKinds.delete(member.device)
          for (const peer of members.values()) peer.send(JSON.stringify({ t: 'online', device: member.device, online: false }))
        })
      })
    } catch (error) { errors.push(error); socket.destroy() }
  })
  server.listen(0, '127.0.0.1')
  await once(server, 'listening')
  origin = 'http://127.0.0.1:' + server.address().port
  return {
    url: origin.replace('http:', 'ws:') + '/v1', members, attempted, serverRegistrations, setups, deliveries, errors,
    allowServer: () => holdServer.resolve(),
    pauseServer: () => { holdServer = Promise.withResolvers() },
    async close() {
      holdServer.resolve()
      for (const socket of sockets.clients) socket.terminate()
      server.closeAllConnections()
      await new Promise(resolve => server.close(resolve))
    }
  }
}

// Observe the test endpoints before encryption so the relay can hold specific opaque packets.
function observeCourierNotes(t, legacyKey) {
  const notes = new Map()
  const seal = DeviceChannel.prototype.seal
  t.mock.method(DeviceChannel.prototype, 'seal', function (plaintext) {
    const box = seal.call(this, plaintext)
    notes.set(box.box, JSON.parse(plaintext.toString('utf8')))
    return box
  })
  return box => notes.get(box.box) ?? unlock(legacyKey, box)
}

async function deliverEncryptedTaskList(t, reader, host, at) {
  const send = randomBytes(32), receive = randomBytes(32), hash = randomBytes(32)
  const device = reader.state().me.device
  const sender = new DeviceChannel({ send, receive, hash }, host.device, device)
  const recipient = new DeviceChannel({ send: receive, receive: send, hash }, device, host.device)
  t.mock.method(reader.deviceSessions, 'open', box => recipient.opens(box) ? recipient.open(box) : undefined)
  await reader.received(sender.seal(Buffer.from(JSON.stringify({ kind: 'tasks', at, tasks: [] }))))
}

test('desktop and Android require fresh keys, show the upgrade, and reconnect after the host updates', async t => {
  const manager = makeIdentity(), hostId = makeIdentity(), phoneId = makeIdentity(), oldId = makeIdentity()
  const book = Book.start(manager, 'Managing computer')
  const add = (identity, role, name) => {
    const pass = issuePass(manager, { ...publicKeys(identity), role, name })
    assert.ok(book.add(pass))
    return pass
  }
  const hostPass = add(hostId, 'server', 'Linux host')
  const phonePass = add(phoneId, 'phone', 'Phone')
  const oldPass = add(oldId, 'server', 'Older Linux host')
  const readNote = observeCourierNotes(t, pairKey(manager, hostId))
  const legacyKey = pairKey(manager, oldPass)
  const legacyHosts = new Map([[manager.device, legacyKey], [phoneId.device, pairKey(phoneId, oldPass)]])
  let holdLegacyBooks = true
  const legacyBooks = new Map()
  let missedAnswer = false
  let missedConfirm = false
  const relay = await fastCourier(Date.now, (box, forward, reply) => {
    const key = holdLegacyBooks && box.from === oldId.device ? legacyHosts.get(box.to) : undefined
    if (key && unlock(key, box).kind === 'book') {
      legacyBooks.set(box.to, forward)
      reply()
      return
    }
    if (!missedConfirm && [manager.device, hostId.device].includes(box.from) &&
        [manager.device, hostId.device].includes(box.to)) {
      const note = readNote(box)
      if (!missedAnswer && note.kind === 'noise-answer') { missedAnswer = true; reply(); return }
      if (note.kind === 'noise-confirm') { missedConfirm = true; reply(); return }
    }
    forward()
    reply()
  }, true)
  relay.allowServer()
  const auth = { who: () => ({ user: account, email: 'test@example.test' }), token: async () => access }
  const sharingKey = 'fixture-sharing-key'
  function options(identity, pass) {
    const store = memoryStore()
    store.values.set('reach-identity', identity)
    store.values.set('reach-book', { standing: 'member', account: pass.role === 'server' ? null : account, sharingKey, book: book.for(pass),
      ...(pass.device !== manager.device ? { relayPass: issueRelayPass(manager, account, pass) } : {}) })
    if (pass.role === 'server') store.values.set('reach-settings', { sharingKey, sharedFolder: os.tmpdir(), actOnThis: true })
    return { store, courier: relay.url, cloudflareOnly: true, kind: pass.role, name: () => pass.name,
      ...(pass.role === 'server' ? { hostedBeta: true } : { account: auth }), delays: [20, 40] }
  }
  const choices = [], stopped = []
  const sample = { key: 'codex:encrypted', id: 'encrypted', runner: 'codex', agent: 'Codex', title: 'Encrypted task',
    folder: os.tmpdir(), state: 'working', mine: true, updatedAt: Date.now(), commandsRunning: false, pending: [], line: 'Working' }
  const desktopOptions = { ...options(manager, book.get(manager.device)), hostedBeta: true }
  let desktop = new Reach(desktopOptions)
  const host = new Reach({ ...options(hostId, hostPass), phonePilot: true, phoneActivity: true, desktopActivity: true,
    tasks: { list: async () => [{ ...sample }], replyChoice: (...args) => choices.push(args), stop: async key => { stopped.push(key) },
      phone: { detail: async () => ({ task: { ...sample }, log: [] }) } } })
  const phone = new PhoneReach(options(phoneId, phonePass))
  const olderOptions = { ...options(oldId, oldPass), phonePilot: true, phoneActivity: true, desktopActivity: true,
    tasks: { list: async () => [{ ...sample, title: 'Updated host task' }], phone: { detail: async () => ({ task: { ...sample }, log: [] }) } } }
  let oldHost = new Reach({ ...olderOptions, deviceSessions: false })
  t.after(async () => { desktop.stop(); host.stop(); oldHost.stop(); await phone.stop(); await relay.close() })
  await Promise.all([desktop.start(), host.start(), phone.start(), oldHost.start()])

  const channel = (client, identity) => client.deviceSessions.channel(identity.device)?.id
  const shared = (client, identity) => client.remoteTasks().find(row => row.device === identity.device)?.tasks[0]?.title
  const needsUpdate = client => client.state().devices.find(row => row.device === oldId.device)?.updateRequired === true
  const delivered = new Set()
  const legacyReport = { kind: 'tasks', at: Date.now(), tasks: [{ ...sample, title: 'Legacy task', pending: [], folder: 'project' }] }
  for (const [client, device] of [[desktop, manager.device], [phone, phoneId.device]]) {
    client.link.on('box', box => {
      if (box.from === oldId.device && holdLegacyBooks && unlock(legacyHosts.get(device), box).at === legacyReport.at) delivered.add(device)
    })
  }
  await until(() => legacyBooks.size === 2, 'the older host rosters to be held by the relay')
  await Promise.all([oldHost.send(manager.device, legacyReport), oldHost.send(phoneId.device, legacyReport)])
  await until(() => delivered.size === 2, 'the reports to reach both clients before the roster')
  for (const client of [desktop, phone]) {
    assert.equal(needsUpdate(client), false)
    assert.equal(shared(client, oldId), undefined, 'a report encrypted with the long-lived keys is discarded')
  }
  holdLegacyBooks = false
  for (const forward of legacyBooks.values()) forward()
  await until(() => needsUpdate(desktop) && needsUpdate(phone), 'both clients to identify the older host')
  assert.equal(desktop.remoteTasks().find(row => row.device === oldId.device)?.updateRequired, true)
  const stop = { what: 'stop', task: sample.key }
  for (const client of [desktop, phone]) {
    await assert.rejects(client.act(oldId.device, stop), /Update Togle on Older Linux host to reconnect/)
  }
  await until(() => missedAnswer && missedConfirm && channel(desktop, hostId) && channel(host, manager),
    'session retry after a lost answer and confirmation')
  await until(() => channel(phone, hostId) && channel(host, phoneId), 'the Android and host session')
  await until(() => shared(desktop, hostId) === sample.title && shared(phone, hostId) === sample.title, 'secure task reports')
  assert.equal(channel(desktop, hostId), channel(host, manager))
  assert.equal(channel(phone, hostId), channel(host, phoneId))
  assert.equal(channel(desktop, oldId), undefined)
  assert.ok(desktop.options.store.values.get('reach-session-peers').peers.includes(hostId.device))
  await until(() => desktop.taskDelivery.canConfirmReports(hostId.device) && host.taskDelivery.canConfirmReports(manager.device),
    'both peers to negotiate task delivery when a session record replaces the lost confirmation')

  oldHost.stop()
  oldHost = new Reach(olderOptions)
  await oldHost.start()
  await until(() => shared(desktop, oldId) === 'Updated host task' && shared(phone, oldId) === 'Updated host task',
    'the updated host to resume the existing pairing')
  assert.equal(needsUpdate(desktop), false)
  assert.equal(needsUpdate(phone), false)

  const first = channel(desktop, hostId)
  const firstPhone = channel(phone, hostId)
  assert.ok(relay.deliveries.some(box => box.from === hostId.device && box.to === phoneId.device && box.box.startsWith(firstPhone)))
  const socket = relay.members.get(hostId.device)
  const approvalsBeforeDrop = relay.attempted.filter(kind => kind === 'server').length
  relay.pauseServer()
  socket.terminate()
  await until(() => {
    const fresh = channel(desktop, hostId), freshPhone = channel(phone, hostId)
    return fresh && fresh !== first && freshPhone && freshPhone !== firstPhone &&
      channel(host, manager) === fresh && channel(host, phoneId) === freshPhone
  }, 'fresh keys after the host reconnects')
  assert.equal(relay.attempted.filter(kind => kind === 'server').length, approvalsBeforeDrop, 'a brief reconnect skips admission')
  relay.allowServer()

  sample.title = 'After reconnect'
  sample.updatedAt = Date.now()
  host.tasksChanged()
  await until(() => shared(desktop, hostId) === sample.title && shared(phone, hostId) === sample.title,
    'live reports under the replacement keys')
  const restarted = channel(desktop, hostId)
  desktop.stop()
  desktop = new Reach(desktopOptions)
  await desktop.start()
  assert.equal(desktop.deviceSessions.required(hostId.device), true, 'the known peer still requires Noise after a restart')
  await until(() => channel(desktop, hostId) && channel(desktop, hostId) !== restarted &&
    channel(host, manager) === channel(desktop, hostId), 'fresh keys after the desktop restarts')

  await host.setControlAccess(phoneId.device, true)
  sample.state = 'waiting'
  sample.pending = [{ id: 'prompt', kind: 'question', codexInputId: 'choice-request',
    questions: [{ id: 'choice', text: 'Continue?', options: ['Continue', 'Wait'], secret: false, free: false }], offersAlways: false }]
  const confirmAfterDrop = async (controller, controllerId, disconnected, act) => {
    const forwarded = Promise.withResolvers()
    const sendFromController = controller.send
    const sendFromHost = host.send
    const socket = relay.members.get(disconnected)
    let dropped = false
    const sending = t.mock.method(controller, 'send', (device, note, ...args) => {
      const result = sendFromController.call(controller, device, note, ...args)
      if (note.kind === 'act') void result.then(() => forwarded.resolve(), () => undefined)
      return result
    })
    const answering = t.mock.method(host, 'send', async (device, note, ...args) => {
      if (!dropped && device === controllerId && note.kind === 'acted' && note.ok) {
        dropped = true
        await forwarded.promise
        socket.terminate()
        return
      }
      return sendFromHost.call(host, device, note, ...args)
    })
    try {
      await controller.act(hostId.device, act)
      assert.equal(dropped, true, 'the first confirmation was lost')
      assert.notEqual(relay.members.get(disconnected), socket, 'the receipt came through a replacement socket')
      assert.equal(sending.mock.calls.filter(call => call.arguments[1].kind === 'act').length, 1, 'one action was sent')
    } finally {
      sending.mock.restore()
      answering.mock.restore()
    }
  }
  await confirmAfterDrop(phone, phoneId.device, phoneId.device,
    { what: 'reply-choice', task: sample.key, request: 'choice-request', choice: 0 })
  assert.deepEqual(choices, [[sample.key, 'choice-request', 0]], 'the phone action ran only once')
  await host.setControlAccess(manager.device, true)
  await confirmAfterDrop(desktop, manager.device, hostId.device, { what: 'stop', task: sample.key })
  assert.deepEqual(stopped, [sample.key], 'the desktop action ran only once')
  assert.deepEqual(relay.errors, [])
})

test('stopping aborts timed Cloudflare admission before a socket can open', async () => {
  const pending = Promise.withResolvers()
  let signal
  let opens = 0
  const link = new CourierLink({
    url: service.replace('https:', 'wss:') + '/v1', identity: makeIdentity(), kind: 'computer',
    admission: current => { signal = current; return pending.promise },
    open: () => { opens++; throw Error('Unexpected socket') }
  })
  link.start()
  link.start()
  assert.ok(signal)
  assert.equal(opens, 0)
  link.stop()
  assert.equal(signal.aborted, true)
  pending.resolve('late-grant')
  await wait(0)
  assert.equal(opens, 0)
  assert.equal(link.state, 'off')
})

test('desktop network return replaces a pending Cloudflare connection and ignores late replies', async t => {
  for (const phase of ['admission', 'handshake']) {
    await t.test(phase, async t => {
      const attempts = [], sockets = []
      const link = new CourierLink({
        url: 'wss://relay.example.test/v1', identity: makeIdentity(), kind: 'computer',
        admission: signal => {
          const grant = Promise.withResolvers()
          attempts.push({ signal, grant })
          return grant.promise
        },
        open: (_url, headers) => {
          const socket = Object.assign(new EventEmitter(), { readyState: 1, headers, send() {}, close() {},
            terminate() { this.readyState = 3; this.emit('close') }
          })
          sockets.push(socket)
          return socket
        }
      })
      t.after(() => link.stop())
      const welcome = socket => socket.emit('message', JSON.stringify({ t: 'welcome', member: true, connection: 'on', online: [] }), false)
      link.start()
      if (phase === 'handshake') {
        attempts[0].grant.resolve('previous-attempt')
        await Promise.resolve()
        assert.equal(sockets.length, 1)
      }

      link.resumeConnection()
      assert.equal(attempts.length, 1, 'a wake can share a pending attempt')
      link.resumeConnection('network')
      link.resumeConnection('network')
      assert.equal(attempts.length, 2, 'network return starts one fresh attempt')
      if (phase === 'admission') {
        assert.equal(attempts[0].signal.aborted, true)
        attempts[0].grant.resolve('previous-attempt')
        await Promise.resolve()
        assert.equal(sockets.length, 0)
      } else {
        assert.equal(sockets[0].readyState, 3)
        welcome(sockets[0])
        assert.equal(link.state, 'connecting')
      }

      attempts[1].grant.resolve('current-attempt')
      await Promise.resolve()
      assert.equal(sockets.at(-1).headers.Authorization, 'Bearer current-attempt')
      welcome(sockets.at(-1))
      assert.equal(link.state, 'member')
    })
  }
})

test('a desktop reuses an accepted grant and requests a fresh one if reconnect fails', async t => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'] })
  let admissions = 0
  const sockets = []
  const link = new CourierLink({
    url: 'wss://relay.example.test/v1', identity: makeIdentity(), kind: 'computer', delays: [250],
    admission: async () => ++admissions === 1
      ? { token: 'cached-grant', reconnectUntil: Date.now() + 30_000, canReuse: () => true }
      : 'fresh-grant',
    open: (_url, headers) => {
      const socket = Object.assign(new EventEmitter(), { readyState: 1, headers, send() {}, close() {} })
      sockets.push(socket)
      return socket
    }
  })
  t.after(() => link.stop())
  link.start()
  await Promise.resolve()
  assert.equal(sockets[0].headers.Authorization, 'Bearer cached-grant')
  sockets[0].emit('message', JSON.stringify({ t: 'welcome', member: true, connection: 'on', online: [] }), false)
  sockets[0].emit('close')
  link.resumeConnection()
  assert.equal(admissions, 1)
  assert.equal(sockets[1].headers.Authorization, 'Bearer cached-grant')

  sockets[1].emit('close')
  await Promise.resolve()
  assert.equal(admissions, 2)
  assert.equal(sockets[2].headers.Authorization, 'Bearer fresh-grant')
})

test('a Cloudflare-only desktop registers before opening its primary connection', async t => {
  const fast = await fastCourier(Date.now, undefined, true)
  const store = memoryStore()
  const timing = []
  const desktop = new Reach({
    courier: fast.url, cloudflareOnly: true, kind: 'computer', name: () => 'Managing PC', store, hostedBeta: true,
    timing: value => timing.push(value),
    account: { who: () => ({ user: account, email: 'test@example.test' }), token: async () => wait(60, access) }
  })
  t.after(async () => { desktop.stop(); await fast.close() })
  await desktop.start()
  assert.equal(desktop.state().link, 'off')
  await desktop.connectAccount()
  assert.equal(desktop.state().link, 'member')
  assert.deepEqual(fast.setups, [desktop.state().me.device])
  assert.equal(store.values.get('reach-book').account, account)
  assert.ok(fast.members.has(desktop.state().me.device))
  const admission = timing.find(value => value.kind === 'admission')
  assert.ok(admission.accountTokenMs >= 45)
  assert.equal(admission.device, 'computer')
  assert.equal(admission.lookupMs, 21)
  assert.equal(timing.find(value => value.kind === 'connection').outcome, 'welcome')
  const device = desktop.state().me.device
  const previous = fast.members.get(device)
  previous.terminate()
  await until(() => fast.members.has(device) && fast.members.get(device) !== previous && desktop.state().link === 'member', 'the desktop to reconnect')
  assert.deepEqual(fast.attempted, ['computer'], 'reconnect skips the admission request')
  assert.deepEqual(fast.errors, [])
})

test('a paired Android device saves the public recovery key signed by its managing computer', async t => {
  const manager = makeIdentity()
  const phone = makeIdentity()
  const recovery = makeRecoveryKey(manager.device)
  const book = Book.start(manager, 'Manager')
  const phonePass = issuePass(manager, { ...publicKeys(phone), name: 'Phone', role: 'phone' })
  assert.ok(book.add(phonePass))
  const secret = pairKey(manager, phone)
  let heldBook
  const fast = await fastCourier(Date.now, (box, forward, reply) => {
    if (box.from === manager.device && unlock(secret, box).kind === 'book') {
      heldBook = forward
      reply()
      return
    }
    forward()
    reply()
  }, false, false, { recoveryConfigured: true })
  const options = (identity, pass) => {
    const store = memoryStore()
    store.values.set('reach-identity', identity)
    store.values.set('reach-book', { standing: 'member', book: book.for(pass), account, relayPass: issueRelayPass(manager, account, pass) })
    return { store, courier: fast.url, cloudflareOnly: true, deviceSessions: false, kind: pass.role, name: () => pass.name, hostedBeta: true,
      account: { who: () => ({ user: account }), token: async () => access } }
  }
  const desktopOptions = options(manager, book.get(manager.device))
  desktopOptions.store.values.set('reach-recovery', { account, key: recovery })
  const desktop = new Reach(desktopOptions)
  const phoneOptions = options(phone, phonePass)
  const android = new PhoneReach(phoneOptions)
  t.after(async () => { desktop.stop(); await android.stop(); await fast.close() })
  await desktop.start()
  await android.start()
  await until(() => heldBook, 'the signed device book to reach the relay')
  assert.equal(phoneOptions.store.values.get('reach-book').book.recovery, undefined)
  heldBook()
  const anchor = signedRecoveryAnchor(manager, account, recovery)
  await until(() => phoneOptions.store.values.get('reach-book').book.recovery?.key === anchor.key, 'the Android device to save the recovery key')
  assert.deepEqual(phoneOptions.store.values.get('reach-book').book.recovery, anchor)
  assert.equal(JSON.stringify(phoneOptions.store.values.get('reach-book')).includes(recovery.seed), false)
  assert.deepEqual(fast.errors, [])
})

test('a recovery claim must match the saved public recovery key and the replacement device', () => {
  const manager = makeIdentity()
  const replacement = makeIdentity()
  const wrong = makeIdentity()
  const phone = makeIdentity()
  const oldKey = makeRecoveryKey(manager.device)
  const newKey = makeRecoveryKey(replacement.device)
  const original = Book.start(manager, 'Original manager')
  const phonePass = issuePass(manager, { ...publicKeys(phone), name: 'Phone', role: 'phone' })
  assert.ok(original.add(phonePass))
  const prior = Book.joined(phone.device, original.get(manager.device), original.for(phonePass))
  const anchor = signedRecoveryAnchor(manager, account, oldKey)
  assert.equal(prior.pinRecovery({ ...anchor, key: recoveryPublicKey(makeRecoveryKey(manager.device)) }), false)
  assert.equal(prior.pinRecovery(anchor), true)
  assert.equal(prior.pinRecovery(signedRecoveryAnchor(manager, account, makeRecoveryKey(manager.device))), false)

  const basis = { origin: service, account, previousOwner: manager.device, owner: publicKeys(replacement),
    recovery: recoveryPublicKey(newKey), at: Date.now() }
  const proof = { ...basis, recoveryProof: signRecoveryText(oldKey, groupRecoveryText(basis)) }
  const recovered = { recovery: signedRecoveryAnchor(replacement, account, newKey), recoveredFrom: proof }
  const restored = new Book(phone.device, prior.data())
  assert.equal(restored.allowsRecovery(recovered, replacement, account, service, basis.at), true)
  assert.equal(restored.allowsRecovery(recovered, wrong, account, service, basis.at), false)
  assert.equal(restored.allowsRecovery(recovered, replacement, 'other-account', service, basis.at), false)
  assert.equal(restored.allowsRecovery(recovered, replacement, account, 'https://another.example.test', basis.at), false)
  assert.equal(restored.allowsRecovery({ ...recovered, recoveredFrom: { ...proof, at: basis.at - 1 } }, replacement, account, service, basis.at), false)
  assert.equal(restored.allowsRecovery({ ...recovered, recovery: { ...recovered.recovery, signature: anchor.signature } }, replacement, account, service, basis.at), false)
  assert.equal(restored.allowsRecovery({}, replacement, account, service, basis.at), true, 'older invitations can still use manual pairing')
})

test('recovery saves the confirmed transition alongside the replacement computer’s public recovery key', async t => {
  const old = makeIdentity()
  const recovery = makeRecoveryKey(old.device)
  const fast = await fastCourier(Date.now, undefined, false, false, { recover: { owner: old.device, key: recoveryPublicKey(recovery) } })
  const store = memoryStore()
  const desktop = new Reach({ courier: fast.url, cloudflareOnly: true, kind: 'computer', name: () => 'Replacement', store,
    account: { who: () => ({ user: account }), token: async () => access } })
  t.after(async () => { desktop.stop(); await fast.close() })
  await desktop.start()
  await desktop.connectAccount(formatRecoveryKey(recovery))
  const saved = store.values.get('reach-book').book
  const manager = saved.members.find(member => member.device === saved.owner)
  assert.equal(saved.recovery.owner, manager.device)
  assert.equal(saved.recoveredFrom.previousOwner, old.device)
  assert.equal(saved.recoveredFrom.recovery, saved.recovery.key)
  assert.ok(signed(recoveryPublicKey(recovery), groupRecoveryText(saved.recoveredFrom), saved.recoveredFrom.recoveryProof))
  assert.deepEqual(fast.errors, [])
})

test('desktop and Android recognize a replacement only from the pinned recovery key', async t => {
  const manager = makeIdentity()
  const replacement = makeIdentity()
  const recovery = makeRecoveryKey(manager.device)
  const forged = makeRecoveryKey(manager.device)
  const replacementKey = makeRecoveryKey(replacement.device)
  const book = Book.start(manager, 'Manager')
  assert.ok(book.pinRecovery(signedRecoveryAnchor(manager, account, recovery)))
  for (const valid of [true, false]) {
    await t.test(valid ? 'valid proof' : 'unrecognized proof', async t => {
      const fast = await fastCourier(Date.now, undefined, false, false, { decline: (_member, origin) => {
        const fields = { origin, account, owner: publicKeys(replacement), recovery: recoveryPublicKey(replacementKey),
          previousOwner: manager.device, at: Date.now() }
        return { error: 'Replacement reported', recoveredFrom: {
          ...fields, recoveryProof: signRecoveryText(valid ? recovery : forged, groupRecoveryText(fields))
        } }
      } })
      const clients = [[Reach, 'computer'], [PhoneReach, 'phone']].map(([Client, kind]) => {
        const device = makeIdentity()
        const pass = issuePass(manager, { ...publicKeys(device), role: kind, name: kind })
        assert.ok(book.add(pass))
        const store = memoryStore()
        const saved = { standing: 'member', account, book: book.for(pass), relayPass: issueRelayPass(manager, account, pass) }
        store.values.set('reach-identity', device)
        store.values.set('reach-book', saved)
        const client = new Client({ kind, store, name: () => kind, courier: fast.url, cloudflareOnly: true,
          account: { who: () => ({ user: account }), token: async () => access } })
        return { client, store, saved }
      })
      t.after(async () => { await Promise.all(clients.map(({ client }) => client.stop())); await fast.close() })
      await Promise.all(clients.map(({ client }) => client.start()))
      await until(() => clients.every(({ client }) => client.state().needsInvitation && client.state().link === 'off'), 'both devices to receive the admission reply')
      for (const { client, store, saved } of clients) {
        assert.equal(client.state().problem, valid ? 'Your managing computer was replaced. Use an invitation from the replacement computer.'
          : 'Ask the managing computer for a new invitation to reconnect.')
        assert.deepEqual(store.values.get('reach-book'), saved)
      }
      assert.deepEqual(fast.errors, [])
    })
  }
})

test('one reviewed recovery reconnects desktop, Android and Linux with fresh passes', { timeout: 15_000 }, async t => {
  const former = makeIdentity()
  const replacement = makeIdentity()
  const oldKey = makeRecoveryKey(former.device)
  const prior = Book.start(former, 'Former manager')
  assert.ok(prior.pinRecovery(signedRecoveryAnchor(former, account, oldKey)))
  const requests = new Map()
  const approvals = new Map()
  const approvalEntered = Promise.withResolvers()
  const completeApproval = Promise.withResolvers()
  const auth = { who: () => ({ user: account, email: 'test@example.test' }), token: async () => access }
  let proof
  const relay = await fastCourier(Date.now, undefined, false, true, {
    recover: { owner: former.device, key: recoveryPublicKey(oldKey) },
    decline: member => member.owner === former.device ? { error: 'Replacement reported', recoveredFrom: proof, recoveryGrant: fixtureRecoveryGrant } : undefined,
    handoff: async (command, authorization, origin) => {
      const { actor, at, signature, previousOwner, replacement: owner, action } = command
      assert.equal(command.account, account)
      assert.equal(previousOwner, former.device)
      assert.equal(owner, replacement.device)
      const details = action === 'request' ? [command.previous, command.pass, command.box]
        : action === 'list' ? [command.after] : [command.device, command.box]
      assert.ok(signed(actor.sign, 'togle-courier-reconnect-v1\n' +
        JSON.stringify([origin, action, account, previousOwner, owner, actor, at, ...details]), signature))
      if (action === 'request') {
        assert.equal(authorization, 'Bearer ' + fixtureRecoveryGrant)
        assert.equal(JSON.stringify(command).includes('Private device'), false)
        requests.set(actor.device, command)
        return { box: approvals.get(actor.device) ?? null }
      }
      assert.equal(authorization, 'Bearer ' + access)
      assert.equal(actor.device, replacement.device)
      if (action === 'list') return { requests: [...requests.values()] }
      approvalEntered.resolve()
      await completeApproval.promise
      approvals.set(command.device, command.box)
      return { approved: true }
    }
  })
  relay.allowServer()

  const replacementStore = memoryStore()
  replacementStore.values.set('reach-identity', replacement)
  const manager = new Reach({ kind: 'computer', store: replacementStore, name: () => 'Replacement manager', courier: relay.url,
    cloudflareOnly: true, account: auth, delays: [20] })
  const clients = [[Reach, 'computer'], [PhoneReach, 'phone'], [Reach, 'server']].map(([Client, kind]) => {
    const identity = makeIdentity()
    const pass = issuePass(former, { ...publicKeys(identity), role: kind, name: 'Private device ' + kind, ...(kind === 'phone' ? { starts: true } : {}) })
    assert.ok(prior.add(pass))
    const store = memoryStore()
    const saved = { standing: 'member', account: kind === 'server' ? null : account, book: prior.for(pass),
      relayPass: issueRelayPass(former, account, pass), deviceAccessScope: 'old-scope', ...(kind === 'server' ? { sharingKey: 'old-folder' } : {}) }
    store.values.set('reach-identity', identity)
    store.values.set('reach-book', saved)
    if (kind === 'server') {
      store.values.set('reach-settings', { sharingKey: 'old-folder', sharedFolder: os.tmpdir(), actOnThis: true,
        shareTerminalSessions: true, terminalOwner: former.device, terminalPeers: [former.device] })
      store.values.set('reach-control-access', { owner: former.device, scope: 'old-scope', devices: [former.device] })
    }
    if (kind === 'computer') store.values.set('reach-control-access', { owner: former.device, scope: 'old-scope', devices: [replacement.device] })
    const options = { kind, store, name: () => pass.name, courier: relay.url, cloudflareOnly: true,
      ...(kind === 'server' ? { hostedBeta: true, tasks: { list: async () => [], terminal: {} } } : { account: auth, tasks: { list: async () => [] } }), delays: [25] }
    return { client: new Client(options), options, store, identity, kind, saved }
  })
  t.after(async () => {
    completeApproval.resolve()
    manager.stop()
    await Promise.all(clients.map(({ client }) => client.stop()))
    await relay.close()
  })
  await manager.start()
  await manager.connectAccount(formatRecoveryKey(oldKey))
  proof = replacementStore.values.get('reach-book').book.recoveredFrom
  assert.equal(manager.state().canReconnectDevices, true)
  await Promise.all(clients.map(({ client }) => client.start()))
  await until(() => clients.every(({ client }) => client.state().waitingForRecovery), 'the devices to request recovery')
  await until(() => requests.size === clients.length, 'all signed requests to reach the relay')
  const pending = await manager.recoveryRequests()
  assert.deepEqual(pending.map(candidate => candidate.role), ['computer', 'phone', 'server'])
  assert.equal(manager.state().devices.length, 1)

  const approval = manager.approveRecoveryDevices(pending.map(candidate => candidate.device))
  await Promise.race([approvalEntered.promise, approval])
  for (const { client, store, saved, identity } of clients) {
    assert.equal(client.state().needsInvitation, true)
    assert.equal(relay.members.has(identity.device), false)
    assert.deepEqual(store.values.get('reach-book'), saved)
  }
  const phone = clients.find(({ kind }) => kind === 'phone')
  await phone.client.stop()
  completeApproval.resolve()
  await approval
  phone.client = new PhoneReach(phone.options)
  await phone.client.start()
  await until(() => clients.every(({ client }) => client.state().link === 'member'), 'the devices to join the replacement computer')
  assert.equal(manager.state().devices.length, 4)
  assert.deepEqual(await manager.recoveryRequests(), [])
  for (const { client, store, identity, kind } of clients) {
    const record = store.values.get('reach-book')
    assert.equal(record.book.owner, replacement.device)
    assert.equal(record.book.recovery.key, proof.recovery)
    assert.equal(record.book.members.find(entry => entry.device === identity.device).issuer, replacement.device)
    assert.equal(client.state().needsInvitation, undefined)
    assert.deepEqual(store.values.get('reach-identity'), identity)
    if (kind === 'computer') assert.equal(client.state().devices.find(entry => entry.device === replacement.device).remoteControl, false)
    if (kind === 'phone') assert.equal(record.book.members.find(entry => entry.device === identity.device).starts, false)
    if (kind === 'server') {
      assert.equal(record.serverRegistration, fixtureServerRegistration)
      assert.equal(client.state().actOnThis, false)
      assert.equal(client.state().sharedFolder, undefined)
      assert.deepEqual(client.terminalSetup(), { device: replacement.device, name: 'Replacement manager', allowed: false })
    }
  }
  assert.deepEqual(relay.errors, [])
})

test('an encrypted recovery approval with an unrelated recovery key leaves the device paired to its saved group', async t => {
  const former = makeIdentity()
  const replacement = makeIdentity()
  const device = makeIdentity()
  const oldKey = makeRecoveryKey(former.device)
  const nextKey = makeRecoveryKey(replacement.device)
  const prior = Book.start(former, 'Old manager')
  prior.pinRecovery(signedRecoveryAnchor(former, account, oldKey))
  const pass = issuePass(former, { ...publicKeys(device), role: 'phone', name: 'Phone' })
  prior.add(pass)
  const store = memoryStore()
  const saved = { standing: 'member', account, book: prior.for(pass), relayPass: issueRelayPass(former, account, pass) }
  store.values.set('reach-identity', device)
  store.values.set('reach-book', saved)
  let proof
  const relay = await fastCourier(Date.now, undefined, false, false, {
    decline: (_member, origin) => {
      const statement = { origin, account, owner: publicKeys(replacement), recovery: recoveryPublicKey(nextKey),
        previousOwner: former.device, at: Date.now() }
      proof = { ...statement, recoveryProof: signRecoveryText(oldKey, groupRecoveryText(statement)) }
      return { error: 'Replacement reported', recoveredFrom: proof, recoveryGrant: fixtureRecoveryGrant }
    },
    handoff: () => {
      const book = Book.start(replacement, 'New manager')
      const fresh = issuePass(replacement, { ...publicKeys(device), role: 'phone', name: 'Phone' })
      book.add(fresh)
      book.pinRecovery(signedRecoveryAnchor(replacement, account, makeRecoveryKey(replacement.device)))
      const key = handoffKey(pairKey(replacement, device), recoveryScope(proof))
      return { box: lock(key, replacement.device, device.device, { kind: 'recovery-approval', book: book.for(fresh),
        adder: book.get(replacement.device), relayPass: issueRelayPass(replacement, account, fresh) }) }
    }
  })
  const phone = new PhoneReach({ kind: 'phone', store, name: () => 'Phone', courier: relay.url, cloudflareOnly: true,
    account: { who: () => ({ user: account }), token: async () => access } })
  t.after(async () => { await phone.stop(); await relay.close() })
  await phone.start()
  await until(() => phone.state().needsInvitation && phone.state().link === 'off', 'the phone to reject the mismatched recovery key')
  assert.equal(phone.state().waitingForRecovery, undefined)
  assert.deepEqual(store.values.get('reach-book'), saved)
  assert.deepEqual(relay.attempted, ['phone'], 'never request admission with the mismatched group')
})

test('a managing computer retries restoring its signed current device list while staying connected', async t => {
  const manager = makeIdentity()
  const phone = makeIdentity()
  const removed = makeIdentity()
  const book = Book.start(manager, 'Managing PC')
  assert.ok(book.add(issuePass(manager, { ...publicKeys(phone), name: 'Private device name', role: 'phone' })))
  assert.ok(book.add(issuePass(manager, { ...publicKeys(removed), name: 'Removed phone', role: 'phone' })))
  book.remove(manager, removed.device)
  const store = memoryStore()
  store.values.set('reach-identity', manager)
  store.values.set('reach-book', { standing: 'member', book: book.data(), account })
  const restores = []
  const relay = await fastCourier(Date.now, undefined, false, false, { restore: (frame, reply) => restores.push({ frame, reply }) })
  const desktop = new Reach({
    courier: relay.url, cloudflareOnly: true, kind: 'computer', name: () => 'Managing PC', store, hostedBeta: true,
    account: { who: () => ({ user: account }), token: async () => access }
  })
  t.after(async () => { desktop.stop(); await relay.close() })
  await desktop.start()
  await until(() => restores.length === 1, 'the first directory repair request')
  const { frame, reply } = restores[0]
  assert.deepEqual(frame.owner, publicKeys(manager))
  assert.equal(frame.more, undefined)
  const restored = frame.passes.map(pass => {
    const [payload, signature] = pass.split('.')
    assert.ok(signed(manager.sign, 'togle-courier-roster-pass-v1\n' + payload, signature))
    const { name, device } = JSON.parse(Buffer.from(payload, 'base64url'))
    assert.equal(name, undefined)
    return device
  })
  assert.deepEqual(restored.sort(), [manager.device, phone.device].sort())
  assert.equal(desktop.state().link, 'member')
  assert.ok(desktop.state().devices.some(device => device.device === phone.device))
  const socket = relay.members.get(manager.device)
  reply('later')
  await until(() => restores.length === 2, 'the directory repair to retry after the held reply')
  const { id, ...batch } = restores[1].frame
  assert.notEqual(id, frame.id)
  assert.deepEqual({ id: frame.id, ...batch }, frame)
  assert.equal(relay.members.get(manager.device), socket)
  restores[1].reply()
  assert.deepEqual(relay.errors, [])
})

test('a Cloudflare membership retry keeps the desktop and Android pairing saved', async t => {
  const manager = makeIdentity()
  const phoneIdentity = makeIdentity()
  const book = Book.start(manager, 'Managing PC')
  const phonePass = issuePass(manager, { ...publicKeys(phoneIdentity), name: 'Phone', role: 'phone' })
  assert.ok(book.add(phonePass))
  const pending = new Set()
  let guest = true
  const relay = await fastCourier(Date.now, undefined, false, false, { guest: member => {
    if (!guest) return false
    pending.add(member.device)
    return true
  } })
  const clients = [[Reach, manager, book.get(manager.device)], [PhoneReach, phoneIdentity, phonePass]].map(([Client, identity, pass]) => {
    const store = memoryStore()
    const saved = { standing: 'member', book: book.data(), account, relayPass: issueRelayPass(manager, account, pass) }
    store.values.set('reach-identity', identity)
    store.values.set('reach-book', saved)
    const client = new Client({ courier: relay.url, cloudflareOnly: true, kind: pass.role, name: () => pass.name, store,
      delays: [50], account: { who: () => ({ user: account }), token: async () => access } })
    return { client, store, saved, kind: pass.role }
  })
  const desktop = clients.find(({ kind }) => kind === 'computer')
  const recovery = { account, key: { owner: manager.device, secret: 'fixture' } }
  desktop.store.values.set('reach-recovery', recovery)
  t.after(async () => { await Promise.all(clients.map(({ client }) => client.stop())); await relay.close() })
  await Promise.all(clients.map(({ client }) => client.start()))
  await until(() => pending.size === 2, 'both accounts to begin reconnecting')
  for (const { client, store, saved } of clients) {
    assert.equal(client.state().standing, 'member')
    assert.deepEqual(store.values.get('reach-book'), saved)
  }
  assert.deepEqual(desktop.store.values.get('reach-recovery'), recovery)
  guest = false
  await until(() => clients.every(({ client }) => client.state().link === 'member'), 'both saved devices to reconnect')
  assert.deepEqual(relay.errors, [])
})

test('a reconnecting manager saves renewed passes before requesting Cloudflare admission', async t => {
  let offset = 0
  const now = () => Date.now() + offset
  const fast = await fastCourier(now, undefined, true)
  const store = memoryStore()
  const desktop = new Reach({
    courier: fast.url, cloudflareOnly: true, kind: 'computer', name: () => 'Managing PC', store, hostedBeta: true,
    delays: [50, 100], now, account: { who: () => ({ user: account, email: 'test@example.test' }), token: async () => access }
  })
  const blocked = Promise.withResolvers()
  t.after(async () => { blocked.resolve(); desktop.stop(); await fast.close() })
  await desktop.start()
  await desktop.connectAccount()
  const device = desktop.state().me.device
  const stored = () => store.values.get('reach-book').book.members.find(pass => pass.device === device)
  const original = stored()
  const socket = fast.members.get(device)
  const attempts = fast.attempted.length
  const write = store.write
  let renewals = 0
  store.write = async (name, snapshot) => {
    if (name === 'reach-book' && snapshot.book.members.some(pass => pass.device === device && pass.issuedAt > original.issuedAt)) {
      if (++renewals === 1) {
        await blocked.promise
        throw new Error('Fixture could not save the device book')
      }
    }
    await write(name, snapshot)
  }

  offset = 8 * 86_400_000
  socket.terminate()
  await until(() => renewals === 1, 'the renewal to reach storage on reconnect')
  assert.equal(fast.attempted.length, attempts, 'admission waits for the renewed pass to be saved')
  assert.equal(stored().expiresAt, original.expiresAt)
  blocked.resolve()
  await until(() => fast.members.has(device) && fast.members.get(device) !== socket && desktop.state().link === 'member', 'the manager to rejoin after retrying the write')
  assert.equal(renewals, 2)
  assert.equal(stored().device, original.device)
  assert.equal(stored().expiresAt - stored().issuedAt, 7 * 86_400_000)
  assert.ok(stored().issuedAt > original.expiresAt)
  assert.deepEqual(fast.setups, [device], 'renewal uses the saved device group')
  assert.deepEqual(fast.errors, [])
})

test('renewed passes reach a phone while another device’s relay reply is held', async t => {
  const manager = makeIdentity()
  const laptop = makeIdentity()
  const phone = makeIdentity()
  let offset = 0
  const now = () => Date.now() + offset
  const book = Book.start(manager, 'Managing PC', undefined, now())
  const memberPass = ({ device, sign, agree }, name, role) => issuePass(manager, { device, sign, agree, name, role }, now())
  const laptopPass = memberPass(laptop, 'Laptop', 'computer')
  const phonePass = memberPass(phone, 'Phone', 'phone')
  assert.ok(book.add(laptopPass))
  assert.ok(book.add(phonePass))

  let replyToLaptop
  const readLaptopNote = observeCourierNotes(t, pairKey(manager, laptopPass))
  const fast = await fastCourier(now, (box, forward, reply) => {
    forward()
    if (offset && box.from === manager.device && box.to === laptop.device && readLaptopNote(box).kind === 'book') {
      replyToLaptop = reply
    } else reply()
  })
  const clients = []
  t.after(async () => { clients.forEach(client => client.stop()); await fast.close() })
  const connect = async (identity, pass) => {
    const store = memoryStore()
    store.values.set('reach-identity', identity)
    store.values.set('reach-book', { standing: 'member', book: book.for(pass),
      account: pass.role === 'computer' ? account : undefined, relayPass: issueRelayPass(manager, account, pass) })
    const client = new Reach({
      courier: fast.url, cloudflareOnly: true, kind: pass.role, name: () => pass.name, store, now,
      hostedBeta: true, account: { who: () => ({ user: account, email: 'test@example.test' }), token: async () => access }
    })
    clients.push(client)
    await client.start()
    await until(() => client.state().link === 'member', `${pass.name} to connect`)
    return { client, store }
  }
  const { client: desktop } = await connect(manager, book.get(manager.device))
  await connect(laptop, laptopPass)
  const { store } = await connect(phone, phonePass)
  await until(() => desktop.online.has(laptop.device) && desktop.online.has(phone.device), 'both devices to be online')

  offset = 3 * 86_400_000
  const renewal = desktop.renew()
  try {
    await until(() => replyToLaptop, 'the relay to hold the laptop reply')
    await until(() => store.values.get('reach-book').book.members.some(pass =>
      pass.device === phone.device && pass.issuedAt > phonePass.issuedAt), 'the phone to save its renewed pass')
  } finally {
    replyToLaptop?.()
    await renewal
  }
  assert.deepEqual(fast.errors, [])
})

test('a removed device uses fresh keys for its next invitation and keeps them on retry', async t => {
  const invitation = `togle-pair:v2:room.${'s'.repeat(86)}:${'A'.repeat(64)}`
  for (const [label, Client, kind] of [['desktop', Reach, 'computer'], ['Android', PhoneReach, 'phone'], ['Linux host', Reach, 'server']]) {
    await t.test(label, async t => {
      const guests = []
      const relay = createServer(async (request, response) => {
        assert.equal(request.url, '/v1/invitations/admission')
        const body = []
        for await (const part of request) body.push(part)
        guests.push(JSON.parse(Buffer.concat(body).toString()).guest)
        response.writeHead(403, { 'Content-Type': 'application/json' }).end('{}')
      })
      relay.listen(0, '127.0.0.1')
      await once(relay, 'listening')
      t.after(() => { relay.closeAllConnections(); return new Promise(resolve => relay.close(resolve)) })
      const removed = makeIdentity()
      const store = memoryStore()
      // This is the saved state written when an older release accepted a signed removal.
      store.values.set('reach-identity', removed)
      store.values.set('reach-book', { standing: 'removed', account: null })
      const options = { courier: `ws://127.0.0.1:${relay.address().port}/v1`, cloudflareOnly: true,
        kind, name: () => label, store, delays: [500], account: { who: () => ({ user: account }), token: async () => access } }
      const tryInvitation = async client => {
        await client.start()
        const count = guests.length
        const joining = client.joinInvitation(invitation)
        void joining.catch(() => undefined)
        try {
          await until(() => guests.length > count, 'the invitation proof to reach the relay')
          return guests[count]
        } finally {
          client.cancelCode()
          await joining
          await client.stop()
        }
      }
      const first = await tryInvitation(new Client(options))
      const replacement = store.values.get('reach-identity')
      assert.notEqual(first.device, removed.device)
      assert.deepEqual(first, { ...publicKeys(replacement), kind })
      assert.equal(store.values.get('reach-book').removedDevice, removed.device)
      const retry = await tryInvitation(new Client(options))
      assert.deepEqual(retry, first, 'restart after an interrupted invitation keeps the replacement key')
    })
  }
})

test('an older Cloudflare-only host keeps its saved group while waiting for an invitation', async t => {
  const store = memoryStore()
  const hostIdentity = makeIdentity()
  const manager = makeIdentity()
  const book = Book.start(manager, 'Managing PC')
  assert.ok(book.add(issuePass(manager, { device: hostIdentity.device, sign: hostIdentity.sign, agree: hostIdentity.agree, name: 'Linux host', role: 'server' })))
  const saved = { standing: 'member', book: book.data(), sharingKey: 'fixture-sharing-key' }
  store.values.set('reach-identity', hostIdentity)
  store.values.set('reach-book', saved)
  store.values.set('reach-settings', { sharingKey: saved.sharingKey, sharedFolder: os.tmpdir(), actOnThis: true, shareSubfolders: true })
  const host = new Reach({
    courier: service.replace('https:', 'wss:') + '/v1', cloudflareOnly: true, kind: 'server', name: () => 'Linux host', store, hostedBeta: true,
    open: () => assert.fail('A host without a Cloudflare pass should wait for an invitation')
  })
  t.after(() => host.stop())
  await host.start()
  assert.equal(host.state().link, 'off')
  assert.equal(host.state().needsInvitation, true)
  assert.equal(host.state().sharedFolder, os.tmpdir())
  assert.equal(host.state().shareSubfolders, true)
  assert.deepEqual(store.values.get('reach-book'), saved)
})

test('a Cloudflare-only Linux host keeps its server registration across a restart', async t => {
  const relay = await fastCourier(Date.now, undefined, false, true)
  relay.allowServer()
  const manager = makeIdentity(), identity = makeIdentity()
  const book = Book.start(manager, 'Managing computer')
  const member = issuePass(manager, { ...publicKeys(identity), name: 'Linux host', role: 'server' })
  assert.ok(book.add(member))
  const store = memoryStore()
  store.values.set('reach-identity', identity)
  store.values.set('reach-book', { standing: 'member', account: null, book: book.for(member), relayPass: issueRelayPass(manager, account, member) })
  const options = { courier: relay.url, cloudflareOnly: true, hostedBeta: true, store, kind: 'server', name: () => 'Linux host', delays: [20, 40] }
  let host = new Reach(options)
  t.after(async () => { host.stop(); await relay.close() })
  await host.start()
  await until(() => relay.members.has(identity.device) && store.values.get('reach-book').serverRegistration === fixtureServerRegistration,
    'the host to connect and save its registration')
  assert.deepEqual(relay.serverRegistrations, [null])
  host.stop()
  await until(() => !relay.members.has(identity.device), 'the first host socket to close')
  host = new Reach(options)
  await host.start()
  await until(() => relay.members.has(identity.device), 'a new process to connect')
  assert.deepEqual(relay.serverRegistrations, [null, fixtureServerRegistration])
  assert.deepEqual(relay.errors, [])
})

test('a Cloudflare desktop starts task sync when an online host becomes trusted', async t => {
  const manager = makeIdentity()
  const reader = makeIdentity()
  const host = makeIdentity()
  const departed = makeIdentity()
  const book = Book.start(manager, 'Managing PC')
  const makePass = ({ device, sign, agree }, name, role) => issuePass(manager, { device, sign, agree, name, role })
  const readerPass = makePass(reader, 'Reader', 'computer')
  assert.ok(book.add(readerPass))
  const desktop = new Reach({
    courier: 'wss://relay.example.test/v1', cloudflareOnly: true, kind: 'computer', store: memoryStore(), hostedBeta: true,
    account: { who: () => ({ user: account, email: 'test@example.test' }), token: async () => access }
  })
  const link = Object.assign(new EventEmitter(), { state: 'member', welcome: { connection: 'on' }, stop() {} })
  desktop.identity = reader
  desktop.book = new Book(reader.device, book.data())
  desktop.boundAccount = account
  desktop.standing = 'member'
  desktop.link = link
  const sent = []
  desktop.send = async (device, note) => { sent.push([device, note.kind]) }
  desktop.wire(link)
  t.after(() => desktop.stop())

  const update = (data) => desktop.received(lock(pairKey(manager, readerPass), manager.device, reader.device, { kind: 'book', book: data }))
  const hostPass = makePass(host, 'New host', 'server')
  assert.ok(book.add(hostPass))
  assert.ok(book.add(makePass(departed, 'Offline host', 'server')))
  link.emit('online', departed.device, true)
  link.emit('presence', [{ device: host.device, online: true }])
  const previous = desktop.book.data()
  await update({ ...previous, members: [...previous.members, { ...hostPass, name: 'Unsigned name' }] })
  assert.deepEqual(sent, [])

  await update(book.data())
  assert.deepEqual(sent, [[host.device, 'book'], [host.device, 'want']])
  assert.equal(desktop.remoteTasks().find(tasks => tasks.device === departed.device)?.online, false)
  const at = Date.now()
  await deliverEncryptedTaskList(t, desktop, host, at)
  assert.equal(desktop.remoteTasks().find(tasks => tasks.device === host.device)?.at, at)
  await update(book.data())
  assert.equal(sent.length, 2)
})

test('a Cloudflare desktop spaces out unanswered task-list requests and retries promptly on reconnect', async t => {
  const manager = makeIdentity()
  const host = makeIdentity()
  const { device, sign, agree } = host
  const book = Book.start(manager, 'Managing PC')
  assert.ok(book.add(issuePass(manager, { device, sign, agree, name: 'Linux host', role: 'server' })))
  const desktop = new Reach({
    courier: 'wss://relay.example.test/v1', cloudflareOnly: true, kind: 'computer', store: memoryStore(), hostedBeta: true,
    account: { who: () => ({ user: account, email: 'test@example.test' }), token: async () => access }
  })
  const link = Object.assign(new EventEmitter(), { state: 'member', welcome: { connection: 'on' }, stop() {} })
  desktop.identity = manager
  desktop.book = book
  desktop.boundAccount = account
  desktop.standing = 'member'
  desktop.link = link
  desktop.wire(link)
  const wants = []
  desktop.send = async (_, note) => { if (note.kind === 'want') wants.push(note) }
  t.after(() => desktop.stop())
  t.mock.timers.enable({ apis: ['setTimeout'] })
  const advance = async ms => {
    t.mock.timers.tick(ms)
    await new Promise(resolve => setImmediate(resolve))
  }

  link.emit('online', device, true)
  assert.equal(wants.length, 1)
  assert.equal(wants[0].greeting, true)
  await advance(2_000)
  assert.equal(wants.length, 2, 'the first retry is immediate when the greeting deadline expires')
  await advance(5_000)
  assert.equal(wants.length, 3)
  await advance(9_999)
  assert.equal(wants.length, 3)
  await advance(1)
  assert.equal(wants.length, 4)
  await advance(14_999)
  assert.equal(wants.length, 4)
  await advance(1)
  assert.equal(wants.length, 5)
  await advance(15_000)
  assert.equal(wants.length, 6, 'the retry interval caps at fifteen seconds')

  link.emit('online', device, false)
  await advance(30_000)
  assert.equal(wants.length, 6)
  link.emit('online', device, true)
  assert.equal(wants.length, 7)
  assert.equal(wants[6].greeting, true)
  await advance(2_000)
  await advance(5_000)
  assert.equal(wants.length, 9, 'the new connection starts with a quick retry')

  const at = Date.now()
  await deliverEncryptedTaskList(t, desktop, host, at)
  assert.equal(desktop.remoteTasks()[0]?.at, at)
  await advance(30_000)
  assert.equal(wants.length, 9)
})

test('desktop and Android time the first accepted task list on connection and reconnect', async t => {
  const manager = makeIdentity()
  const phoneIdentity = makeIdentity()
  const server = makeIdentity()
  const book = Book.start(manager, 'Manager')
  const phonePass = issuePass(manager, { ...publicKeys(phoneIdentity), name: 'Phone', role: 'phone' })
  const serverPass = issuePass(manager, { ...publicKeys(server), name: 'Server', role: 'server' })
  assert.ok(book.add(phonePass))
  assert.ok(book.add(serverPass))
  const keys = new Map([[manager.device, pairKey(manager, serverPass)], [phoneIdentity.device, pairKey(phoneIdentity, serverPass)]])
  const held = new Map()
  let holding = true
  const relay = await fastCourier(Date.now, (box, forward, reply) => {
    if (holding && box.from === server.device) {
      const note = unlock(keys.get(box.to), box)
      if (['tasks', 'task-changes', 'tasks-current'].includes(note.kind)) {
        if (!held.has(box.to)) held.set(box.to, forward)
        reply()
        return
      }
    }
    forward()
    reply()
  }, true)
  const options = (identity, pass, timing) => {
    const store = memoryStore()
    store.values.set('reach-identity', identity)
    const sharingKey = 'fixture-sharing-key'
    store.values.set('reach-book', { standing: 'member', book: book.for(pass), account: pass.role === 'server' ? null : account,
      sharingKey, relayPass: issueRelayPass(manager, account, pass) })
    if (pass.role === 'server') store.values.set('reach-settings', { sharingKey, sharedFolder: os.tmpdir(), actOnThis: true })
    return { courier: relay.url, cloudflareOnly: true, kind: pass.role, name: () => pass.name, store, timing,
      deviceSessions: false, hostedBeta: true, delays: [20], account: { who: () => ({ user: account }), token: async () => access } }
  }
  const desktopTimings = []
  const phoneTimings = []
  const desktop = new Reach(options(manager, book.get(manager.device), sample => {
    if (sample.kind === 'tasks-ready') desktopTimings.push(sample)
  }))
  const phone = new PhoneReach(options(phoneIdentity, phonePass, sample => phoneTimings.push(sample)))
  const task = { key: 'codex:timing', id: 'timing', runner: 'codex', agent: 'Codex', title: 'Ready', folder: os.tmpdir(),
    state: 'working', mine: true, updatedAt: Date.now(), pending: [], commandsRunning: false, line: 'Working' }
  const host = new Reach({ ...options(server, serverPass), account: undefined, phonePilot: true, phoneActivity: true,
    tasks: { list: async () => [task] } })
  t.after(async () => { desktop.stop(); host.stop(); await phone.stop(); await relay.close() })
  relay.allowServer()
  await host.start()
  await Promise.all([desktop.start(), phone.start()])

  const check = async count => {
    await until(() => held.size === 2, 'both task lists to be held')
    assert.equal(desktopTimings.length, count - 1)
    assert.equal(phoneTimings.length, count - 1)
    await wait(60)
    holding = false
    for (const forward of held.values()) forward()
    held.clear()
    await until(() => desktopTimings.length === count && phoneTimings.length === count, 'both viewers to record readiness')
    for (const [samples, device] of [[desktopTimings, 'computer'], [phoneTimings, 'phone']]) {
      const sample = samples.at(-1)
      assert.deepEqual(Object.keys(sample).sort(), ['device', 'elapsedMs', 'kind'])
      assert.equal(sample.device, device)
      assert.equal(sample.kind, 'tasks-ready')
      assert.ok(sample.elapsedMs >= 50)
    }
  }
  await check(1)
  holding = true
  relay.members.get(manager.device).terminate()
  relay.members.get(phoneIdentity.device).terminate()
  await check(2)
  assert.deepEqual(relay.errors, [])
})

test('a shared-access invitation works across desktop, Android, and a Linux host', async t => {
  const managerKeys = makeIdentity()
  const desktopKeys = makeIdentity()
  const hostKeys = makeIdentity()
  const otherKeys = makeIdentity()
  const book = Book.start(managerKeys, 'Managing desktop')
  for (const [identity, role, name] of [[desktopKeys, 'computer', 'Paired desktop'],
    [hostKeys, 'server', 'Shared host'], [otherKeys, 'server', 'View-only host']]) {
    assert.ok(book.add(issuePass(managerKeys, { ...publicKeys(identity), role, name })))
  }
  const held = Promise.withResolvers()
  const enrolled = []
  const relay = await fastCourier(Date.now, undefined, false, false, {
    enroll(frame, reply) {
      enrolled.push(frame)
      void held.promise.then(reply)
    }
  })
  relay.allowServer()
  const accountOptions = { who: () => ({ user: account }), token: async () => access }
  const task = { key: 'codex:shared', id: 'shared', runner: 'codex', agent: 'Codex', title: 'Shared task', folder: os.tmpdir(),
    state: 'working', mine: true, updatedAt: Date.now(), pending: [], commandsRunning: false, line: 'Working' }
  const messages = []
  const stopped = []
  const devices = []
  function client(identity, kind, name, paired = true) {
    const store = memoryStore()
    store.values.set('reach-identity', identity)
    if (paired) {
      const pass = book.get(identity.device)
      const sharingKey = 'fixture-sharing-scope'
      store.values.set('reach-book', { standing: 'member', book: book.for(pass), account: kind === 'server' ? null : account,
        deviceAccessScope: 'fixture-device-access-scope', ...(kind === 'server' ? { sharingKey } : {}),
        relayPass: issueRelayPass(managerKeys, account, pass) })
      if (kind === 'server') store.values.set('reach-settings', { sharingKey, sharedFolder: os.tmpdir(), actOnThis: true })
    }
    const Client = kind === 'phone' ? PhoneReach : Reach
    const reach = new Client({
      courier: relay.url, name: () => name, cloudflareOnly: true, kind, store, delays: [25, 50],
      hostedBeta: true, ...(kind !== 'server' ? { account: accountOptions } : {
        desktopActivity: true, phonePilot: true, phoneActivity: true, phoneMessages: true,
        tasks: {
          list: async () => [task],
          phoneMessage: async (...args) => { messages.push(args); return 'sent' },
          stop: async key => { stopped.push(key) },
          terminal: {},
          phone: {
            detail: async () => ({ task, log: [] }), history: async () => null,
            model: async () => null, usage: async () => ({ kind: 'unavailable', reason: 'temporary' }), limits: () => []
          }
        }
      })
    })
    devices.push(reach)
    return { reach, store, device: identity.device }
  }
  const manager = client(managerKeys, 'computer', 'Managing desktop')
  const source = client(desktopKeys, 'computer', 'Paired desktop')
  const host = client(hostKeys, 'server', 'Shared host')
  const other = client(otherKeys, 'server', 'View-only host')
  const phone = client(makeIdentity(), 'phone', 'New phone', false)
  const laptop = client(makeIdentity(), 'computer', 'New laptop', false)
  const viaServer = client(makeIdentity(), 'computer', 'Invited by server', false)
  t.after(async () => {
    held.resolve()
    await Promise.all(devices.map(device => device.stop()))
    await relay.close()
  })
  await Promise.all(devices.map(device => device.start()))
  await until(() => [manager, source, host, other].every(device => device.reach.state().link === 'member'), 'the existing members to connect')
  await host.reach.setChatAccess(source.device, true)
  await host.reach.setControlAccess(source.device, true)
  await host.reach.setTerminalAccess(source.device, true)

  const remote = (viewer, server = host) => viewer.reach.remoteTasks().find(device => device.device === server.device)
  const accessOn = (server, viewer) => server.reach.state().devices.find(peer => peer.device === viewer.device)
  async function reviewInvitation(from, next) {
    await from.reach.openInvite()
    const invitation = from.reach.state().invite
    assert.ok(invitation)
    await next.reach.joinInvitation(invitation.code)
    await until(() => from.reach.state().adding?.stage === 'confirm', 'the invited device to be reviewed')
    assert.equal(from.reach.state().adding.device, next.device)
  }
  await reviewInvitation(source, phone)
  const approvePhone = source.reach.confirmAdd(phone.device)
  await until(() => enrolled.length === 1, 'the managing desktop to request enrollment')
  assert.equal(enrolled[0].approvedBy, source.device)
  assert.equal(source.reach.state().adding.stage, 'adding')
  assert.equal(phone.reach.state().standing, 'alone')
  assert.equal(manager.store.values.get('reach-book').book.members.some(pass => pass.device === phone.device), false)
  held.resolve()
  await approvePhone
  await until(() => remote(phone)?.tasks[0]?.canSend === true && remote(phone, other)?.tasks.length, 'the phone to see both hosts')
  assert.equal(phone.store.values.get('reach-book').book.members.find(pass => pass.device === phone.device).pairedBy, source.device)
  assert.equal(remote(phone, other).canAct, false)
  source.reach.stop()
  await until(() => accessOn(host, source)?.online === false, 'the approving desktop to go offline')
  assert.equal(await phone.reach.sendReply(host.device, { what: 'send-message', task: task.key,
    id: randomBytes(12).toString('hex'), text: 'Continue the task.' }), 'sent')
  assert.equal(messages.length, 1)

  await reviewInvitation(phone, laptop)
  await phone.reach.confirmAdd(laptop.device)
  await until(() => remote(laptop)?.tasks[0]?.canSend === true, 'the laptop to inherit through the phone')
  assert.equal(enrolled[1].approvedBy, phone.device)
  assert.ok(host.reach.state().terminalPeers.includes(source.device))
  assert.equal(host.reach.state().terminalPeers.includes(laptop.device), false)
  assert.equal(remote(laptop).start, undefined)
  assert.equal(remote(laptop).tasks[0].canRefuse, false)
  assert.equal(remote(laptop).tasks[0].canEndCommands, false)
  await laptop.reach.act(host.device, { what: 'stop', task: task.key })
  assert.deepEqual(stopped, [task.key])
  await assert.rejects(laptop.reach.act(host.device, { what: 'end-commands', task: task.key }), /Ask the host/)

  await host.reach.setActOnThis(false)
  await until(() => remote(laptop)?.canAct === false, 'the host pause to apply')
  await host.reach.setActOnThis(true)
  await until(() => remote(laptop)?.tasks[0]?.canSend === true, 'the host to resume sharing')
  await host.reach.setControlAccess(source.device, false)
  await until(() => remote(laptop)?.canAct === false && remote(phone)?.canAct === false, 'source revocation to reach the invited devices')
  assert.equal(remote(laptop).tasks.length, 1)
  await host.reach.setControlAccess(source.device, true)
  await until(() => remote(laptop)?.canAct === true, 'source permission to return')
  await host.reach.setControlAccess(phone.device, false)
  await until(() => remote(laptop)?.canAct === false && remote(phone)?.canAct === false, 'an explicit phone revocation to stop its inherited access')
  await host.reach.setChatAccess(laptop.device, true)
  await host.reach.setControlAccess(laptop.device, true)
  await until(() => remote(laptop)?.tasks[0]?.canSend === true, 'an independent host grant to the laptop')

  await reviewInvitation(host, viaServer)
  await host.reach.confirmAdd(viaServer.device)
  await until(() => remote(viaServer)?.tasks[0]?.canSend === true && remote(viaServer, other)?.at > 0, 'the server to share its own access')
  assert.equal(remote(viaServer, other).tasks.length, 0)
  assert.equal(enrolled[2].approvedBy, host.device)
  assert.equal(accessOn(host, laptop).chatReplies, true)
  assert.equal(relay.deliveries.some(box => [box.from, box.to].includes(host.device) &&
    [box.from, box.to].includes(other.device)), false, 'server ancestors only travel in signed rosters')

  await manager.reach.remove(source.device)
  for (const device of [source, phone, laptop]) {
    assert.equal(manager.reach.state().devices.some(peer => peer.device === device.device), false)
  }
  await until(() => !accessOn(host, laptop), 'the signed group removal to propagate')
  assert.equal(remote(viaServer)?.tasks[0]?.canSend, true)
  assert.deepEqual(relay.errors, [])
})

test('Cloudflare confirms or updates cached tasks on reconnect and repairs missed reports', async t => {
  const manager = makeIdentity()
  const hostIdentity = makeIdentity()
  const { device, sign, agree } = hostIdentity
  const book = Book.start(manager, 'Managing PC')
  const hostPass = issuePass(manager, { device, sign, agree, name: 'Linux host', role: 'server' })
  assert.ok(book.add(hostPass))
  const key = pairKey(manager, hostPass)
  let previousSocket
  let observingTraffic = false
  let skipReport = false
  let reportDropped = false
  let acknowledgeChanges
  let heldConfirmation
  let waitingForFirstRetry = true
  let acknowledgeFirstList
  const held = []
  const frames = []
  const fast = await fastCourier(Date.now, (box, forward, reply) => {
    const socket = fast.members.get(manager.device)
    if (waitingForFirstRetry) {
      const note = unlock(key, box)
      if (box.from === manager.device && note.kind === 'want' && !note.greeting) waitingForFirstRetry = false
      if (box.from === device && (note.kind === 'tasks' || note.kind === 'task-changes')) {
        acknowledgeFirstList = reply
        return
      }
    }
    if (observingTraffic || (previousSocket && socket && socket !== previousSocket)) {
      const note = unlock(key, box)
      frames.push({ from: box.from, note })
      if (note.kind === 'book') { forward(); held.push(reply); return }
      if (note.kind === 'tasks-current' || (note.kind === 'task-changes' && note.resume)) {
        heldConfirmation = forward
        reply()
        return
      }
      if (skipReport && note.kind === 'tasks') { skipReport = false; reportDropped = true; reply(); return }
      if (reportDropped && note.kind === 'task-changes') { forward(); acknowledgeChanges = reply; return }
      if (note.kind === 'want' && !note.greeting && acknowledgeChanges) {
        forward()
        reply()
        acknowledgeChanges()
        acknowledgeChanges = undefined
        return
      }
    }
    forward()
    reply()
  })
  const desktopStore = memoryStore()
  desktopStore.values.set('reach-identity', manager)
  desktopStore.values.set('reach-book', { standing: 'member', book: book.data(), account })
  const desktop = new Reach({
    courier: fast.url, cloudflareOnly: true, deviceSessions: false, kind: 'computer', name: () => 'Managing PC', store: desktopStore, hostedBeta: true,
    account: { who: () => ({ user: account, email: 'test@example.test' }), token: async () => access }
  })
  // Exercise pre-Noise readers with different generations of task resume support.
  let resumeEnabled = false
  let resumeChangesEnabled = true
  const send = desktop.send.bind(desktop)
  desktop.send = (device, note, timeout) => {
    if (note.kind === 'book') {
      const { taskDelivery: _delivery, taskReportAck: _ack, ...legacy } = note
      return send(device, legacy, timeout)
    }
    if (note.kind !== 'want') return send(device, note, timeout)
    if (!resumeEnabled) {
      const { taskResume: _capability, resume: _request, ...legacy } = note
      return send(device, legacy, timeout)
    }
    if (note.resume && !resumeChangesEnabled) {
      const { changes: _unsupported, snapshotToken: _snapshotToken, ...resume } = note.resume
      return send(device, { ...note, resume }, timeout)
    }
    return send(device, note, timeout)
  }
  const hostStore = memoryStore()
  const sharingKey = 'fixture-sharing-key'
  const task = { key: 'codex:sample', id: 'sample', agent: 'Codex', runner: 'codex', title: 'Initial work', folder: os.tmpdir(), mine: true,
    state: 'working', commandsRunning: false, pending: [], line: 'Working', updatedAt: Date.now() }
  const quiet = { ...task, key: 'codex:quiet', id: 'quiet', title: 'Quiet task', updatedAt: task.updatedAt - 1 }
  hostStore.values.set('reach-identity', hostIdentity)
  hostStore.values.set('reach-book', { standing: 'member', book: book.for(hostPass), relayPass: issueRelayPass(manager, account, hostPass), sharingKey })
  hostStore.values.set('reach-settings', { sharingKey, sharedFolder: task.folder, actOnThis: true })
  const hostOptions = { courier: fast.url, cloudflareOnly: true, deviceSessions: false, kind: 'server', name: () => 'Linux host', store: hostStore, hostedBeta: true,
    tasks: { list: async () => [{ ...task }, quiet] } }
  let host = new Reach(hostOptions)
  t.after(async () => { desktop.stop(); host.stop(); await fast.close() })
  fast.allowServer()
  await host.start()
  await until(() => fast.members.has(device), 'the host to connect first')
  await desktop.start()
  const title = () => desktop.remoteTasks().find(row => row.device === device)?.tasks[0]?.title
  await until(() => title() === task.title, 'a replacement task list while the first acknowledgment is held')
  assert.ok(acknowledgeFirstList)
  acknowledgeFirstList()

  const notesFrom = sender => frames.filter(frame => frame.from === sender).map(frame => frame.note)
  const kinds = notes => notes.map(note => note.kind)
  const reconnect = async (nextTitle, missFirstReport) => {
    frames.length = 0
    skipReport = missFirstReport
    reportDropped = false
    previousSocket = fast.members.get(manager.device)
    task.title = nextTitle
    task.updatedAt = Date.now()
    previousSocket.terminate()
    try {
      await until(() => held.length === 2, 'both device lists to be sent after reconnecting')
      await until(() => title() === nextTitle && notesFrom(device).length >= 3, 'the updated list before either acknowledgement')
      assert.deepEqual(fast.errors, [])
      return { requests: notesFrom(manager.device), replies: notesFrom(device) }
    } finally {
      previousSocket = undefined
      held.splice(0).forEach(reply => reply())
      acknowledgeChanges?.()
      acknowledgeChanges = undefined
    }
  }

  const normal = await reconnect('Updated while reconnecting', false)
  assert.deepEqual(kinds(normal.requests), ['book', 'want'])
  assert.deepEqual(kinds(normal.replies), ['book', 'tasks', 'task-changes'])
  assert.equal(normal.replies[2].base, normal.replies[1].at)
  assert.deepEqual(normal.replies[2].changed, [])

  const repaired = await reconnect('Recovered after a missing report', true)
  assert.deepEqual(kinds(repaired.requests), ['book', 'want', 'want'])
  assert.equal(repaired.requests[2].greeting, undefined, 'recovery requests a full list')
  assert.deepEqual(kinds(repaired.replies), ['book', 'tasks', 'task-changes', 'tasks'])

  resumeEnabled = true
  const view = () => desktop.remoteTasks().find(row => row.device === device)
  await desktop.wantTasks(device)
  await until(() => host.taskPeers.get(manager.device)?.canResume && host.taskPeers.get(manager.device)?.sent?.at === view()?.at,
    'the negotiated task list to settle')

  const disconnect = () => {
    frames.length = 0
    heldConfirmation = undefined
    previousSocket = fast.members.get(manager.device)
    previousSocket.terminate()
  }
  const finish = () => {
    previousSocket = undefined
    observingTraffic = false
    held.splice(0).forEach(reply => reply())
  }
  const cached = view()
  disconnect()
  try {
    await until(() => heldConfirmation, 'the short confirmation on reconnect')
    assert.equal(view().online, false, 'the cached list is awaiting current sharing permissions')
    const want = notesFrom(manager.device).find(note => note.kind === 'want')
    const confirmation = notesFrom(device).find(note => note.kind === 'tasks-current')
    assert.equal(want.resume.base, cached.at)
    assert.deepEqual(confirmation.resume, { base: want.resume.base, nonce: want.resume.nonce })
    assert.deepEqual(kinds(notesFrom(device)), ['book', 'tasks-current'])
    const first = heldConfirmation
    await until(() => notesFrom(device).length >= 3, 'the host to retry the short confirmation')
    assert.deepEqual(notesFrom(device).slice(1), [confirmation, confirmation])
    assert.deepEqual(notesFrom(manager.device).filter(note => note.kind === 'want').map(note => note.resume), [want.resume, want.resume])
    first()
    heldConfirmation()
    await until(() => view().online && view().at === confirmation.at, 'the confirmed list to become current')
    assert.equal(view().tasks, cached.tasks)
  } finally { finish() }

  const beforeChange = view()
  disconnect()
  try {
    await until(() => !host.online.has(manager.device), 'the reader to go offline before a task changes')
    task.title = 'Work changed while offline'
    task.updatedAt = Date.now()
    await until(() => notesFrom(device).length >= 2, 'the host to reply to the reconnect')
    const [, change] = notesFrom(device)
    assert.equal(change.kind, 'task-changes')
    assert.equal(change.base, beforeChange.at)
    assert.equal(change.resume.base, beforeChange.at)
    assert.equal(change.resume.nonce, notesFrom(manager.device).find(note => note.kind === 'want').resume.nonce)
    assert.deepEqual(change.changed, [])
    assert.deepEqual(change.status, [{ key: task.key, title: task.title, updatedAt: task.updatedAt }])
    assert.equal(view().online, false, 'the reader waits for the changed list to arrive')
    await until(() => notesFrom(device).length >= 3, 'the host to retry the short change')
    assert.deepEqual(notesFrom(device).slice(1), [change, change])
    heldConfirmation()
    await until(() => view().online && title() === task.title, 'the change to make the cached list current')
    assert.equal(view().tasks.find(row => row.key === quiet.key), beforeChange.tasks.find(row => row.key === quiet.key))
  } finally { finish() }

  disconnect()
  try {
    await until(() => heldConfirmation, 'the next short confirmation to be sent')
    await until(() => view().online && notesFrom(device).some(note => note.kind === 'tasks'), 'a full list after both confirmations were lost')
    assert.deepEqual(kinds(notesFrom(device)), ['book', 'tasks-current', 'tasks-current', 'tasks'])
    assert.deepEqual(kinds(notesFrom(manager.device)), ['book', 'want', 'want', 'want'])
    assert.deepEqual(notesFrom(manager.device)[2].resume, notesFrom(manager.device)[1].resume)
    assert.equal(notesFrom(manager.device).at(-1).resume, undefined)
  } finally { finish() }

  disconnect()
  try {
    await until(() => !host.online.has(manager.device), 'the reader to go offline')
    await host.setActOnThis(false)
    await until(() => view().online && view().canAct === false, 'the changed access to reach the reader')
    assert.deepEqual(kinds(notesFrom(device)), ['book', 'tasks'])
  } finally { finish() }

  resumeChangesEnabled = false
  disconnect()
  try {
    await until(() => !host.online.has(manager.device), 'the confirmation-only reader to go offline')
    task.title = 'Full update for an older reader'
    task.updatedAt = Date.now()
    await until(() => view().online && title() === task.title, 'the full list to reach the older reader')
    assert.deepEqual(kinds(notesFrom(device)), ['book', 'tasks'])
    assert.ok(notesFrom(manager.device).find(note => note.kind === 'want')?.resume)
  } finally { finish() }

  resumeChangesEnabled = true
  await host.setActOnThis(true)
  await until(() => view().canAct === true, 'the latest sharing settings')
  task.title = 'Latest session status before restart'
  task.updatedAt = Date.now()
  host.tasksChanged()
  await until(() => title() === task.title, 'the latest session change')
  const beforeRestart = view()
  const restartHost = async () => {
    host.stop()
    await until(() => !view().online, 'the host to disconnect')
    frames.length = 0
    heldConfirmation = undefined
    observingTraffic = true
    host = new Reach(hostOptions)
    await host.start()
    await until(() => notesFrom(device).some(note => note.kind !== 'book'), 'the restarted host to report its tasks')
  }
  try {
    await restartHost()
    assert.deepEqual(kinds(notesFrom(device)), ['book', 'tasks-current'])
    assert.match(notesFrom(manager.device).find(note => note.kind === 'want').resume.snapshotToken, /^[A-Za-z0-9_-]{43}$/)
    assert.equal(view().online, false)
    heldConfirmation()
    await until(() => view().online && view().at > beforeRestart.at, 'the restarted host to confirm the cached tasks')
    assert.equal(view().tasks, beforeRestart.tasks)
  } finally { finish() }

  hostStore.values.set('reach-settings', { ...hostStore.values.get('reach-settings'), actOnThis: false })
  try {
    await restartHost()
    assert.deepEqual(kinds(notesFrom(device)), ['book', 'tasks'])
    await until(() => view().online && view().canAct === false, 'the changed sharing settings to reach the reader')
  } finally { finish() }

  await until(() => !host.sharing && !host.taskPeers.get(manager.device)?.sending, 'the restarted host to finish its first report')
  const beforeWake = view()
  const socket = fast.members.get(manager.device)
  const sendFrame = socket.send
  let releaseRoster
  socket.send = (data, ...args) => {
    const frame = JSON.parse(String(data))
    if (frame.t === 'ok' && Array.isArray(frame.devices)) {
      releaseRoster = () => sendFrame.call(socket, data, ...args)
      return
    }
    return sendFrame.call(socket, data, ...args)
  }
  frames.length = 0
  observingTraffic = true
  reportDropped = false
  try {
    task.title = 'Updated while the reader slept'
    task.updatedAt = Date.now()
    desktop.resumeConnection()
    desktop.resumeConnection('network')
    await until(() => releaseRoster && title() === task.title, 'a session update while the wake roster reply is held')
    assert.equal(fast.members.get(manager.device), socket)
    assert.deepEqual(kinds(notesFrom(manager.device)), ['want'])
    assert.equal(notesFrom(manager.device)[0].base, beforeWake.at)
    assert.equal(notesFrom(manager.device)[0].greeting, undefined)
    assert.deepEqual(kinds(notesFrom(device)), ['task-changes'])
  } finally {
    socket.send = sendFrame
    releaseRoster?.()
    finish()
  }
  assert.deepEqual(fast.errors, [])
})

test('live task changes combine edits after a receipt and recover when an update is lost', async t => {
  const manager = makeIdentity()
  const server = makeIdentity()
  const book = Book.start(manager, 'Managing PC')
  const pass = issuePass(manager, { device: server.device, sign: server.sign, agree: server.agree, name: 'Linux host', role: 'server' })
  assert.ok(book.add(pass))
  const readNote = observeCourierNotes(t, pairKey(manager, pass))
  let watching = false
  let heldReceipt
  let dropNextUpdate = false
  let dropped
  let droppedAttempts = 0
  const updates = new Map()
  const requests = []
  let greeted = false
  const fast = await fastCourier(Date.now, (box, forward, reply) => {
    const note = readNote(box)
    if (watching && box.from === server.device && (note.kind === 'tasks' || note.kind === 'task-changes')) {
      const id = note.delivery ? `${note.delivery.stream}:${note.delivery.sequence}` : note.at
      updates.set(id, note)
      if (dropNextUpdate) {
        dropped = id
        dropNextUpdate = false
      }
      if (id === dropped) {
        droppedAttempts++
        reply()
        return
      }
    }
    if (box.from === manager.device && note.kind === 'want') {
      if (note.greeting) greeted = true
      if (watching) requests.push(note)
    }
    if (watching && !heldReceipt && note.kind === 'task-delivery-ack' && box.from === manager.device) {
      heldReceipt = { note, forward }
      reply()
      return
    }
    forward()
    reply()
  })
  const desktopStore = memoryStore()
  desktopStore.values.set('reach-identity', manager)
  desktopStore.values.set('reach-book', { standing: 'member', book: book.data(), account })
  const desktop = new Reach({ courier: fast.url, cloudflareOnly: true, kind: 'computer', name: () => 'Managing PC', store: desktopStore,
    hostedBeta: true, account: { who: () => ({ user: account, email: 'test@example.test' }), token: async () => access } })
  const hostStore = memoryStore()
  const sharingKey = 'fixture-sharing-key'
  hostStore.values.set('reach-identity', server)
  hostStore.values.set('reach-book', { standing: 'member', book: book.for(pass), relayPass: issueRelayPass(manager, account, pass), sharingKey })
  hostStore.values.set('reach-settings', { sharingKey, sharedFolder: os.tmpdir(), actOnThis: true })
  const task = { key: 'codex:sample', id: 'sample', runner: 'codex', agent: 'Codex', title: 'Working', folder: os.tmpdir(),
    state: 'working', updatedAt: Date.now(), mine: true, pending: [], commandsRunning: false, line: 'Working' }
  const quiet = { ...task, key: 'codex:quiet', id: 'quiet', title: 'Unchanged task', updatedAt: task.updatedAt - 1 }
  const host = new Reach({ courier: fast.url, cloudflareOnly: true, kind: 'server', name: () => 'Linux host', store: hostStore,
    hostedBeta: true, tasks: { list: async () => [{ ...task }, quiet] } })
  t.after(async () => { desktop.stop(); host.stop(); await fast.close() })
  fast.allowServer()
  await host.start()
  await until(() => fast.members.has(server.device), 'the host to connect')
  await desktop.start()
  const view = () => desktop.remoteTasks().find(item => item.device === server.device)
  await until(() => greeted && view()?.online && view().tasks.length === 2 && !host.taskPeers.get(manager.device)?.sending,
    'the first task list to settle after the secure greeting')
  const change = title => {
    task.title = title
    task.updatedAt++
    host.tasksChanged()
  }
  watching = true
  change('First change')
  await until(() => heldReceipt && view().tasks[0].title === task.title, 'the reader to accept the first update while its receipt is held')
  const [first] = updates.values()
  change('Intermediate change')
  change('Latest change')
  await until(() => host.taskPeers.get(manager.device)?.updatePending || updates.size > 1, 'the host to process the newer edits')
  assert.equal(updates.size, 1, 'relay acceptance must not release another publication')
  assert.equal(heldReceipt.note.appliedAt, first.at)
  heldReceipt.forward()

  await until(() => view().tasks[0].title === task.title, 'the combined update to reach the reader')
  const [, combined] = updates.values()
  assert.equal(updates.size, 2)
  assert.equal(combined.kind, 'task-changes')
  assert.equal(combined.base, first.at)
  assert.deepEqual(combined.status, [{ key: task.key, title: 'Latest change', updatedAt: task.updatedAt }])

  await until(() => !host.taskPeers.get(manager.device)?.sending, 'the combined update to be confirmed')
  dropNextUpdate = true
  change('Lost on the way to the reader')
  await until(() => dropped, 'the relay to accept an update without forwarding it')
  change('Latest after the lost update')
  await until(() => view().tasks[0].title === task.title && host.taskPeers.get(manager.device)?.sent?.confirmed,
    'the latest list to become current when the receipt never comes')
  const recovered = [...updates.values()].at(-1)
  assert.equal(updates.size, 4, 'the host sends one replacement after losing the update')
  assert.equal(recovered.kind, 'tasks')
  assert.equal(recovered.at, view().at)
  assert.deepEqual(requests, [])

  const attemptsBeforeReconnect = droppedAttempts
  fast.members.get(manager.device).terminate()
  await until(() => view()?.online && view().at > recovered.at, 'the reader to resume the replacement list')
  assert.equal(droppedAttempts, attemptsBeforeReconnect, 'a confirmed replacement stops replaying the older packet')
  assert.deepEqual(fast.errors, [])
})

test('Cloudflare resends a live update with fresh encryption after the reader reconnects', async t => {
  const manager = makeIdentity()
  const server = makeIdentity()
  const book = Book.start(manager, 'Managing PC')
  const pass = issuePass(manager, { device: server.device, sign: server.sign, agree: server.agree, name: 'Linux host', role: 'server' })
  assert.ok(book.add(pass))
  const readNote = observeCourierNotes(t, pairKey(manager, pass))
  let dropUpdate = false
  let missed, replay, receipt
  const fast = await fastCourier(Date.now, (box, forward, reply) => {
    const note = readNote(box)
    const socket = fast.members.get(manager.device)
    if (dropUpdate && box.from === server.device && (note.kind === 'tasks' || note.kind === 'task-changes')) {
      missed ??= { box, socket, delivery: note.delivery }
      if (note.delivery && note.delivery.stream === missed.delivery?.stream && note.delivery.sequence === missed.delivery.sequence) {
        reply()
        if (socket === missed.socket) return
        replay = box
        forward()
        return
      }
    }
    if (box.from === manager.device && note.kind === 'task-delivery-ack' && note.delivery.sequence === missed?.delivery?.sequence)
      receipt = note.delivery
    forward()
    reply()
  })
  const desktopStore = memoryStore()
  desktopStore.values.set('reach-identity', manager)
  desktopStore.values.set('reach-book', { standing: 'member', book: book.data(), account })
  const desktop = new Reach({ courier: fast.url, cloudflareOnly: true, kind: 'computer', name: () => 'Managing PC', store: desktopStore,
    hostedBeta: true, account: { who: () => ({ user: account, email: 'test@example.test' }), token: async () => access } })
  const hostStore = memoryStore()
  const sharingKey = 'fixture-sharing-key'
  hostStore.values.set('reach-identity', server)
  hostStore.values.set('reach-book', { standing: 'member', book: book.for(pass), relayPass: issueRelayPass(manager, account, pass), sharingKey })
  hostStore.values.set('reach-settings', { sharingKey, sharedFolder: os.tmpdir(), actOnThis: true })
  const task = { key: 'codex:sample', id: 'sample', runner: 'codex', agent: 'Codex', title: 'Working', folder: os.tmpdir(),
    state: 'working', updatedAt: Date.now(), mine: true, pending: [], commandsRunning: false, line: 'Working' }
  const host = new Reach({ courier: fast.url, cloudflareOnly: true, kind: 'server', name: () => 'Linux host', store: hostStore,
    hostedBeta: true, tasks: { list: async () => [{ ...task }] } })
  t.after(async () => { desktop.stop(); host.stop(); await fast.close() })
  fast.allowServer()
  await host.start()
  await until(() => fast.members.has(server.device), 'the host to connect')
  await desktop.start()
  const view = () => desktop.remoteTasks().find(item => item.device === server.device)
  await until(() => view()?.online && !host.taskPeers.get(manager.device)?.sending, 'the first task list to settle')
  dropUpdate = true
  task.title = 'Changed before reconnect'
  task.updatedAt = Date.now()
  host.tasksChanged()
  await until(() => missed, 'the relay to accept and drop the update')
  assert.ok(missed.delivery, 'the live update is sequenced')
  assert.equal(view().tasks[0].title, 'Working')
  missed.socket.terminate()

  await until(() => replay && receipt && view()?.tasks[0]?.title === task.title && view().online, 'the encrypted packet to be replayed and acknowledged')
  assert.notEqual(replay.box, missed.box.box, 'the original ciphertext cannot be reused after reconnecting')
  assert.equal(replay.box.slice(0, 16), host.deviceSessions.channel(manager.device).id)
  assert.deepEqual(receipt, missed.delivery)
  assert.deepEqual(fast.errors, [])
})

test('a Cloudflare task refresh confirms a delivered reply without sending its text again', async t => {
  const manager = makeIdentity()
  const server = makeIdentity()
  const book = Book.start(manager, 'Managing PC')
  const { device, sign, agree } = server
  const pass = issuePass(manager, { device, sign, agree, name: 'Linux host', role: 'server' })
  assert.ok(book.add(pass))
  const readNote = observeCourierNotes(t, pairKey(manager, pass))
  const attempts = []
  let heldReceipt
  const fast = await fastCourier(Date.now, (box, forward, reply) => {
    const note = readNote(box)
    if (box.from === manager.device && note.kind === 'act' && note.act.what === 'send-message') attempts.push(note.act)
    if (box.from === device && note.kind === 'acted' && note.delivery === 'sent' && !heldReceipt) {
      heldReceipt = note
    } else forward()
    reply()
  })
  const desktopStore = memoryStore()
  desktopStore.values.set('reach-identity', manager)
  desktopStore.values.set('reach-book', { standing: 'member', book: book.data(), account })
  const desktop = new Reach({ courier: fast.url, cloudflareOnly: true, kind: 'computer', name: () => 'Managing PC', store: desktopStore,
    hostedBeta: true, account: { who: () => ({ user: account, email: 'test@example.test' }), token: async () => access } })
  const hostStore = memoryStore()
  const sharingKey = 'fixture-sharing-key'
  hostStore.values.set('reach-identity', server)
  hostStore.values.set('reach-book', { standing: 'member', book: book.for(pass), relayPass: issueRelayPass(manager, account, pass), sharingKey })
  hostStore.values.set('reach-settings', { sharingKey, sharedFolder: os.tmpdir(), actOnThis: true })
  const task = { key: 'codex:sample', id: 'sample', runner: 'codex', agent: 'Codex', title: 'Review', folder: os.tmpdir(),
    state: 'working', updatedAt: Date.now(), mine: true, pending: [], commandsRunning: false, line: 'Working' }
  const delivered = []
  const hostOptions = { courier: fast.url, cloudflareOnly: true, kind: 'server', name: () => 'Linux host', store: hostStore,
    hostedBeta: true, desktopActivity: true, phoneActivity: true, phonePilot: true, phoneMessages: true,
    tasks: { list: async () => [task], phone: {}, phoneMessage: async (_task, text) => { delivered.push(text); return 'sent' } } }
  let host = new Reach(hostOptions)
  t.after(async () => { desktop.stop(); host.stop(); await fast.close() })
  fast.allowServer()
  await desktop.start()
  await host.start()
  const shared = () => desktop.remoteTasks().find(item => item.device === device)
  await until(() => shared()?.online && shared().tasks.some(item => item.canSend), 'the live shared session')
  const message = { what: 'send-message', task: task.key, id: 'a'.repeat(24), createdAt: Date.now(), text: 'Review both changes' }
  const result = desktop.sendReply(device, message).then(value => ({ value }), error => ({ error }))
  await until(() => heldReceipt, 'the relay to hold the host confirmation')
  host.stop()
  assert.deepEqual(await result, { value: 'waiting' })

  host = new Reach(hostOptions)
  await host.start()
  await until(() => shared()?.online && !desktop.queuedReplies(device).length, 'the host to confirm the saved reply during reconnect')
  assert.deepEqual(attempts, [message], 'the original message is the only one that carries the reply text')
  assert.deepEqual(delivered, [message.text])
  assert.equal(desktop.replyOutbox().confirmations[0]?.id, message.id)
  assert.deepEqual(fast.errors, [])
})

test('a phone follows an external conversation and opens only its shared pictures', async t => {
  const root = await realpath(await mkdtemp(path.join(os.tmpdir(), 'togle-phone-pictures-')))
  t.after(() => rm(root, { recursive: true, force: true }))
  const folder = path.join(root, 'project'), profile = path.join(root, 'profile')
  const pasted = path.join(folder, 'pasted'), privatePastes = path.join(root, 'pasted')
  await Promise.all([mkdir(pasted, { recursive: true }), mkdir(privatePastes), mkdir(profile)])
  const shared = path.join(pasted, 'paste-share.png')
  const outside = path.join(privatePastes, 'paste-private.png')
  const invalid = path.join(pasted, 'paste-text.png')
  const image = Buffer.concat([Buffer.from('89504e470d0a1a0a', 'hex'), randomBytes(300_000)])
  await Promise.all([writeFile(shared, image), writeFile(outside, image), writeFile(invalid, 'Not an image')])

  const manager = makeIdentity(), viewer = makeIdentity()
  const book = Book.start(manager, 'Desktop')
  const phonePass = issuePass(manager, { ...publicKeys(viewer), name: 'Phone', role: 'phone' })
  assert.ok(book.add(phonePass))
  const relay = await fastCourier()
  const options = (identity, pass) => {
    const store = memoryStore()
    store.values.set('reach-identity', identity)
    store.values.set('reach-book', { standing: 'member', book: book.for(pass), account, relayPass: issueRelayPass(manager, account, pass) })
    return { courier: relay.url, cloudflareOnly: true, hostedBeta: true, kind: pass.role, name: () => pass.name, store,
      account: { who: () => ({ user: account }), token: async () => access } }
  }
  const task = { key: 'codex:external', id: 'external', runner: 'codex', agent: 'Codex', title: 'Read-only chat', folder,
    state: 'idle', updatedAt: Date.now(), mine: false, pending: [], commandsRunning: false, line: '' }
  const log = [{ kind: 'you', id: 1, at: Date.now(), text: `Screenshots "${shared}" "${outside}" "${invalid}"` }]
  let historyReads = 0
  const host = new Reach({ ...options(manager, book.get(manager.device)), phonePilot: true, phoneActivity: true, attachmentFolder: profile,
    tasks: { list: async () => [task], phone: { detail: async () => ({ task, log: [] }),
      history: async () => { historyReads++; return { entries: [...log] } }, model: async () => null,
      usage: async () => ({ kind: 'unavailable', reason: 'unsupported' }), limits: () => [] } } })
  const phone = new PhoneReach(options(viewer, phonePass))
  t.after(async () => { host.stop(); await phone.stop(); await relay.close() })
  await host.start()
  await host.shareRecentSessions(folder)
  await phone.start()
  const view = () => phone.remoteTasks().find(item => item.device === manager.device)
  await until(() => view()?.chatFollow && view().tasks.some(row => row.key === task.key && row.canRead && !row.canSend), 'the read-only task')

  const events = []
  const close = phone.followChat(manager.device, task.key, undefined, event => { if (event.report) events.push(event.report) })
  assert.ok(close)
  await until(() => events.length > 0, 'the first Chat page')
  const first = events[0].activity[0]
  assert.equal(first.text, 'Screenshots')
  assert.ok(!JSON.stringify(first).includes(root))
  const [screenshot, unshared, disguised] = first.attachments
  assert.equal(screenshot.name, 'paste-share.png')
  assert.ok(await phone.readPicture(manager.device, task.key, screenshot.picture) === 'data:image/png;base64,' + image.toString('base64'))
  assert.equal(await phone.readPicture(manager.device, task.key, unshared.picture), null)
  assert.equal(await phone.readPicture(manager.device, task.key, disguised.picture), null)
  assert.equal(await phone.readPicture(manager.device, 'codex:another', screenshot.picture), null)

  const reads = historyReads
  await until(() => historyReads > reads, 'the open transcript to be checked again')
  assert.equal(events.length, 1, 'an unchanged transcript does not send another page')
  log.push({ kind: 'agent', id: 2, at: Date.now(), text: 'An answer written outside Togle.' })
  await until(() => events.at(-1)?.activity.at(-1)?.id === 2, 'an external message without a Togle task event')
  assert.deepEqual(events.at(-1).activity.map(row => row.id), [1, 2])
  close()
  await until(() => !host.chatHost.viewers.has(viewer.device), 'the closed conversation to stop refreshing')

  const firstChunk = Promise.withResolvers(), release = Promise.withResolvers()
  const readChunk = host.pictureChunk.bind(host)
  host.pictureChunk = async (pass, action) => {
    const reply = await readChunk(pass, action)
    firstChunk.resolve()
    await release.promise
    return reply
  }
  const loading = phone.readPicture(manager.device, task.key, screenshot.picture)
  try {
    await firstChunk.promise
    await host.setSharedFolder(null)
    await until(() => !view()?.tasks.some(row => row.key === task.key), 'the phone to lose view access')
  } finally {
    release.resolve()
    await loading
  }
  assert.equal(await loading, null)
})

test('an open remote Chat follows only new rows and resumes its cursor after a socket drop', async t => {
  const manager = makeIdentity()
  const server = makeIdentity()
  const book = Book.start(manager, 'Managing PC')
  const pass = issuePass(manager, { device: server.device, sign: server.sign, agree: server.agree, name: 'Linux host', role: 'server' })
  assert.ok(book.add(pass))
  const readNote = observeCourierNotes(t, pairKey(manager, pass))
  const requests = []
  const updates = []
  const received = []
  const legacyReads = []
  let holdFirst = true
  let release
  let replayOpen
  let heldRead
  const reading = Promise.withResolvers()
  const fast = await fastCourier(Date.now, (box, forward, reply) => {
    const note = readNote(box)
    if (note.kind === 'follow-chat') { requests.push(note); replayOpen = forward }
    if (note.kind === 'chat-update') updates.push(note)
    if (note.kind === 'phone-read') legacyReads.push(note)
    if (note.kind === 'chat-receipt' && holdFirst) {
      release = forward
      reply()
      return
    }
    forward()
    reply()
  })
  const desktopStore = memoryStore()
  desktopStore.values.set('reach-identity', manager)
  desktopStore.values.set('reach-book', { standing: 'member', book: book.data(), account })
  const desktop = new Reach({ courier: fast.url, cloudflareOnly: true, kind: 'computer', name: () => 'Managing PC', store: desktopStore,
    hostedBeta: true, account: { who: () => ({ user: account, email: 'test@example.test' }), token: async () => access } })
  desktop.on('chatUpdate', (token, event) => { if (event.report) received.push({ token, report: event.report }) })
  const hostStore = memoryStore()
  const sharingKey = 'fixture-sharing-key'
  hostStore.values.set('reach-identity', server)
  hostStore.values.set('reach-book', { standing: 'member', book: book.for(pass), relayPass: issueRelayPass(manager, account, pass), sharingKey })
  hostStore.values.set('reach-settings', { sharingKey, sharedFolder: os.tmpdir() })
  const task = { key: 'codex:sample', id: 'sample', runner: 'codex', agent: 'Codex', title: 'Review', folder: os.tmpdir(),
    state: 'working', updatedAt: Date.now(), mine: true, pending: [], commandsRunning: false, line: 'Working' }
  const log = [{ kind: 'agent', id: 1, at: Date.now(), text: 'First message' }]
  const host = new Reach({ courier: fast.url, cloudflareOnly: true, kind: 'server', name: () => 'Linux host', store: hostStore,
    hostedBeta: true, desktopActivity: true, tasks: { list: async () => [{ ...task }], phone: {
      detail: async () => {
        if (heldRead) { reading.resolve(); await heldRead.promise }
        return { task: { ...task }, log: [...log] }
      }, history: async () => null, model: async () => null,
      usage: async () => ({ kind: 'unavailable', reason: 'unsupported' }), limits: () => []
    } } })
  t.after(async () => { desktop.stop(); host.stop(); await fast.close() })
  fast.allowServer()
  await host.start()
  await until(() => fast.members.has(server.device), 'the host to connect')
  await desktop.start()
  const view = () => desktop.remoteTasks().find(item => item.device === server.device)
  await until(() => view()?.online && view().chatFollow, 'live Chat support in the host report')

  assert.equal(desktop.followChat('first-view', server.device, task.key), true)
  await until(() => received.length === 1 && release, 'the first report with its reader receipt held')
  const add = text => {
    log.push({ kind: 'agent', id: log.length + 1, at: Date.now(), text })
    task.updatedAt++
    host.tasksChanged()
  }
  add('Second message')
  await wait(100)
  assert.deepEqual(updates.map(note => note.sequence), [1])
  holdFirst = false
  release()
  await until(() => received.at(-1)?.report.activity.length === 2, 'the host to send the next row without a read request')
  assert.deepEqual(updates.at(-1).report.activity.map(row => row.text), ['Second message'])
  const cached = received.at(-1).report

  const socket = fast.members.get(manager.device)
  socket.terminate()
  await until(() => !host.online.has(manager.device), 'the viewer to disconnect')
  add('Message during disconnect')
  await until(() => fast.members.get(manager.device) !== socket && view()?.online, 'the reader to return with a current task report')
  assert.equal(desktop.followChat('second-view', server.device, task.key, cached), true)
  await until(() => received.at(-1)?.token === 'second-view', 'the reconnected reader to receive its missing row')
  assert.deepEqual(requests.at(-1).query.since.entries, cached.history.cursor)
  assert.deepEqual(updates.at(-1).report.activity.map(row => row.text), ['Message during disconnect'])
  assert.equal(received.at(-1).report.activity.length, 3)
  assert.deepEqual(legacyReads, [])

  desktop.unfollowChat('second-view')
  await until(() => !host.chatHost.viewers.has(manager.device), 'the host to release the closed conversation')
  const count = updates.length
  replayOpen()
  add('Message after close')
  await wait(100)
  assert.equal(updates.length, count)

  heldRead = Promise.withResolvers()
  t.after(() => heldRead.resolve())
  assert.equal(desktop.followChat('revoked-view', server.device, task.key), true)
  await reading.promise
  await host.setSharedFolder(null)
  heldRead.resolve()
  await until(() => !view()?.tasks.some(row => row.key === task.key), 'the host to withdraw the conversation')
  assert.equal(updates.length, count, 'revoking sharing with a read in progress cannot publish the conversation')
  assert.deepEqual(fast.errors, [])
})

test('the paired PC and headless client admit, send updates through Cloudflare, and resume after a socket drop', async t => {
  const legacy = await fakeCourier({ tokens: new Map([[access, account]]) })
  const fast = await fastCourier()
  const store = memoryStore()
  const desktop = new Reach({
    courier: legacy.url, cloudflareRelay: fast.url, name: () => 'Managing PC', kind: 'computer',
    store: memoryStore(), hostedBeta: true, delays: [50, 100],
    account: { who: () => ({ user: account, email: 'test@example.test' }), token: async () => access }
  })
  const task = { key: 'codex:sample', id: 'sample', agent: 'Codex', runner: 'codex', title: 'Initial work', folder: os.tmpdir(), mine: true,
    state: 'working', commandsRunning: false, pending: [], line: 'Working', updatedAt: Date.now() }
  let reportGate
  let receiptGate
  const dispatched = []
  const hostOptions = {
    courier: legacy.url, cloudflareRelay: fast.url, name: () => 'Linux host', kind: 'server', hostedBeta: true, store, delays: [50, 100],
    desktopActivity: true, phonePilot: true, phoneActivity: true, phoneMessages: true,
    tasks: {
      list: async () => { await reportGate; return [{ ...task }] },
      answer() {}, replyChoice() {}, stop: async () => {}, endCommands: async () => 0,
      phoneMessage: async (...args) => { dispatched.push(args); await receiptGate; return 'queued' },
      phone: {
        detail: async () => ({ task: { ...task }, log: [{ id: 1, kind: 'agent', at: Date.now(), text: task.title }] }),
        history: async () => null, model: async () => null, usage: async () => ({ kind: 'unavailable', reason: 'temporary' }),
        limits: () => []
      }
    }
  }
  const host = new Reach(hostOptions)
  t.after(async () => { desktop.stop(); host.stop(); await Promise.all([legacy.close(), fast.close()]) })

  await Promise.all([desktop.start(), host.start()])
  await desktop.connectAccount()
  await until(() => desktop.state().standing === 'member', 'the PC to establish the group')
  await host.showCode()
  await desktop.addByCode(host.state().code.code, 'server')
  await until(() => desktop.state().adding?.stage === 'confirm', 'the PC to approve the server')
  await desktop.confirmAdd()
  await until(() => host.state().standing === 'member', 'legacy enrollment of the server')
  await until(() => fast.attempted.includes('server'), 'the server to request Cloudflare admission')
  const hostId = host.state().me.device
  const desktopId = desktop.state().me.device
  assert.ok(store.values.get('reach-book').relayPass)
  assert.equal(fast.members.has(hostId), false)

  const title = () => desktop.remoteTasks().find(device => device.device === hostId)?.tasks[0]?.title
  await host.setSharedFolder(task.folder, { actOnThis: true, managingControl: desktopId })
  await until(() => title() === task.title, 'sharing through the current relay while admission is pending')

  fast.allowServer()
  await until(() => fast.members.has(hostId) && fast.members.has(desktopId), 'both early handshakes')
  const sendUpdate = async (newTitle, cloudflare) => {
    const before = fast.deliveries.filter(box => box.from === hostId).length
    task.title = newTitle
    task.updatedAt = Date.now()
    host.tasksChanged()
    await until(() => title() === newTitle, 'the new shared task title')
    const after = fast.deliveries.filter(box => box.from === hostId).length
    assert.equal(after > before, cloudflare)
  }
  await sendUpdate('Cloudflare update', true)

  fast.pauseServer()
  const firstSocket = fast.members.get(hostId)
  const requests = fast.attempted.length
  firstSocket.terminate()
  await until(() => fast.attempted.length > requests && !fast.members.has(hostId), 'a new admission after the interrupted socket')
  await sendUpdate('Update while reconnecting', false)
  fast.allowServer()
  await until(() => fast.members.has(hostId) && fast.members.get(hostId) !== firstSocket, 'the new Cloudflare socket')

  await sendUpdate('Cloudflare update after reconnect', true)
  const beforeRead = fast.deliveries.length
  const report = await desktop.readSession(hostId, task.key)
  assert.equal(report.activity[0].text, task.title)
  assert.deepEqual(new Set(fast.deliveries.slice(beforeRead).map(box => box.from)), new Set([desktopId, hostId]))

  const summary = () => desktop.remoteTasks().find(device => device.device === hostId)
  assert.equal(summary().tasks[0].canSend, true)
  host.stop()
  await until(() => summary()?.online === false, 'the server to go offline')
  const message = { what: 'send-message', id: 'd'.repeat(24), task: task.key, text: 'Report the checks', quote: 'Ready' }
  await desktop.queueReply(hostId, message)
  assert.equal(desktop.queuedReplies(hostId, task.key)[0].state, 'waiting')

  const reportReady = Promise.withResolvers()
  reportGate = reportReady.promise
  const accepted = Promise.withResolvers()
  receiptGate = accepted.promise
  const restarted = new Reach(hostOptions)
  t.after(() => { reportReady.resolve(); accepted.resolve(); restarted.stop() })
  await restarted.start()
  await until(() => fast.members.has(hostId) && summary()?.online, 'the new server socket')
  assert.equal(desktop.queuedReplies(hostId, task.key)[0].state, 'waiting')
  assert.deepEqual(dispatched, [], 'presence alone cannot release the reply')
  reportReady.resolve()
  await until(() => dispatched.length === 1, 'the queued reply to reach the runner after a fresh report')
  assert.deepEqual(dispatched, [[task.key, message.text, message.quote]])
  assert.equal(desktop.queuedReplies(hostId, task.key)[0].state, 'sending')
  accepted.resolve()
  await until(() => !desktop.queuedReplies(hostId, task.key).length, 'the runner acknowledgement to clear the outbox')
  assert.deepEqual(fast.errors, [])
})
