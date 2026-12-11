// A stand-in for the hosted Cloudflare relay, for Togle's tests: it checks signed admission, group setup, invitations, recovery and
// reconnect the way the Worker does, then carries sealed boxes between the members of its groups. Accounts are named by the bearer
// token a device presents (`accounts`: token to account id).
import assert from 'node:assert/strict'
import { createPublicKey, randomBytes, verify } from 'node:crypto'
import { createServer } from 'node:http'
import { once } from 'node:events'
import { WebSocketServer } from 'ws'
import { groupRecoveryText } from './.build/togle.mjs'

export const ACCOUNT = 'aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee'
export const ACCESS = 'fixture-account-token'
const keyPrefix = Buffer.from('302a300506032b6570032100', 'hex')

function signed(key, text, signature) {
  const publicKey = createPublicKey({ key: Buffer.concat([keyPrefix, Buffer.from(key, 'base64url')]), type: 'spki', format: 'der' })
  return verify(null, Buffer.from(text), publicKey, Buffer.from(signature, 'base64url'))
}

export const fixtureServerRegistration = `enrolled.${'s'.repeat(86)}`
export const fixtureRecoveryGrant = `recovery.${'r'.repeat(86)}`

export async function fastCourier(now = Date.now, deliver = (_box, forward, reply) => { forward(); reply() }, reconnect = false, registerServers = false,
  { restore, guest, recoveryConfigured, recover, decline, handoff, enroll, devices, readiness, accounts = new Map([[ACCESS, ACCOUNT]]) } = {}) {
  const sockets = new WebSocketServer({ noServer: true })
  const members = new Map()
  const memberKinds = new Map()
  const memberOwners = new Map()
  // The groups this relay set up (owner device to account and public recovery key) and the ones a recovery has replaced.
  const groups = new Map()
  const replaced = new Set()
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
      const who = accounts.get((request.headers.authorization ?? '').replace(/^Bearer /, ''))
      if (request.url === '/v1/invitations/admission' && enroll) {
        const invite = invitations.get(body.invitation)
        assert.ok(invite)
        if (!who || who !== invite.account) return response.writeHead(403).end()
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
        // A test may name the group and key to recover; otherwise the group this relay set up is recovered with its own key.
        const expected = recover ?? (groups.has(body.previousOwner) ? { owner: body.previousOwner, key: groups.get(body.previousOwner).recovery } : undefined)
        if (!expected) return response.writeHead(404).end()
        assert.ok(who, 'the account token is known')
        assert.equal(body.account, who)
        assert.equal(body.previousOwner, expected.owner)
        const message = groupRecoveryText({ origin, ...body })
        assert.ok(signed(body.owner.sign, message, body.signature))
        assert.ok(signed(expected.key, message, body.recoveryProof))
        if (!recover) {
          // The old group is gone: its devices are refused from now on, and the ones online are cut off.
          replaced.add(body.previousOwner)
          groups.set(body.owner.device, { account: who, recovery: body.recovery })
          for (const [device, socket] of members) if (memberOwners.get(device) === body.previousOwner) socket.close()
        }
        return response.writeHead(201, { 'Content-Type': 'application/json' }).end(JSON.stringify({ owner: body.owner.device, recoveryConfigured: true }))
      }
      if (request.url === '/v1/groups') {
        const { owner, recovery, at, signature } = body
        assert.ok(who, 'the account token is known')
        assert.equal(body.account, who)
        assert.ok(signed(owner.sign, 'togle-courier-group-setup-v1\n' + JSON.stringify({ origin, account: who, owner, recovery, at }), signature))
        setups.push(owner.device)
        groups.set(owner.device, { account: who, recovery })
        return response.writeHead(201, { 'Content-Type': 'application/json' }).end(JSON.stringify({ owner: owner.device, recoveryConfigured: true }))
      }
      const { owner, pass, deviceProof } = body
      const [payload, signature] = pass.split('.')
      const member = JSON.parse(Buffer.from(payload, 'base64url').toString())
      assert.equal(member.owner, owner.device)
      assert.equal('name' in member, false)
      assert.equal('presence' in member, false)
      assert.ok(signed(owner.sign, 'togle-courier-roster-pass-v1\n' + payload, signature))
      // As the Worker does: the clock that issued the pass may run up to a minute ahead of the relay's.
      assert.ok(member.issuedAt <= now() + 60_000 && member.expiresAt > now(), 'the presented pass is current')
      attempted.push(member.kind)
      if (member.kind === 'server') {
        serverRegistrations.push(body.serverRegistration)
        assert.equal(request.headers.authorization, undefined)
        assert.equal(deviceProof.account, member.account)
        assert.ok(signed(member.sign,
          'togle-courier-device-admission-v1\n' + JSON.stringify({ origin, pass, at: deviceProof.at }), deviceProof.signature))
        await holdServer.promise
      } else {
        assert.ok(who, 'the account token is known')
        assert.equal(member.account, who)
        assert.equal(deviceProof, undefined)
      }
      if (response.destroyed) return
      const refused = replaced.has(member.owner) ? { error: 'This group was replaced.' } : decline?.(member, origin)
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
                ...(readiness && member.kind !== 'server' ? { taskReadiness: true } : {}),
                ...(restore && member.device === member.owner ? { restoreRoster: true } : {}),
                ...(recoveryConfigured && member.device === member.owner ? { recoveryConfigured: true } : {}) })
              for (const peer of members.values()) peer.send(JSON.stringify({ t: 'online', device: member.device, online: true }))
              // As the hosted relay does: a device that connects again refuses its earlier connection.
              const earlier = members.get(member.device)
              if (earlier && earlier !== ws && earlier.readyState === 1) {
                earlier.send(JSON.stringify({ t: 'refused', code: 'elsewhere', message: 'This device connected again.' }))
                earlier.close()
              }
              members.set(member.device, ws)
              memberKinds.set(member.device, member.kind)
              memberOwners.set(member.device, member.owner)
              return
            }
            if (readiness && frame.t === 'tasks-ready') {
              readiness(frame, member.kind)
              return
            }
            if (enroll && frame.t === 'invite-open') {
              const room = randomBytes(16).toString('base64url') + '.' + 's'.repeat(86)
              const expiresAt = now() + 60_000
              invitations.set(room, { opener: ws, inviter: member.device, owner: member.owner, account: member.account, session: frame.session, expiresAt })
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
              // As the hosted relay does: the removed device's open connection is told, then closed.
              const removed = members.get(frame.device)
              if (removed?.readyState === 1) removed.send(JSON.stringify({ t: 'refused', code: 'account', message: 'The managing computer removed this device.' }))
              removed?.close()
              send({ t: 'ok', id: frame.id })
              return
            }
            if (frame.t === 'devices') {
              const answer = (listed = [...members.keys()].filter(device => !frame.device || frame.device === device)
                .map(device => ({ device, kind: memberKinds.get(device), online: true }))) => send({ t: 'ok', id: frame.id, devices: listed })
              // `devices(frame, answer, member)`: a test may hold the answer (return false and call `answer(list?)` later) or answer itself.
              if (devices?.(frame, answer, member) === false) return
              answer()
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
    url: origin.replace('http:', 'ws:') + '/v1', members, kinds: memberKinds, attempted, serverRegistrations, setups, deliveries, errors,
    /** Hangs up on every device, as a relay that restarts does. */
    dropAll: () => { for (const socket of sockets.clients) socket.terminate() },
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
