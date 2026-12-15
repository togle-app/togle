import { remoteTaskKey } from '@shared/reach'
import { hideCommandSecrets } from '@shared/secret-redaction'
import type { Reach } from '../reach/reach'
import type { RunnerHub } from '../runners/hub'
import { readPastedPicture } from '../pasted-pictures'
import type { NativeReader } from './tools'

/** The model can identify an attachment by its media type and size. A person
 * still chooses the image and confirms its recipient in the picture preview. */
function pictureInfo(value?: string | null) {
  if (!value) return
  const match = /^data:(image\/(?:png|jpeg|gif|webp));base64,/.exec(value)
  if (match) return { type: match[1], bytes: Buffer.byteLength(value.slice(match[0].length), 'base64') }
}

/** Native reads are explicit projections. In particular no sign-in challenge,
 * terminal stream, raw screenshot, secret, device grant or local path crosses
 * over just because a model wants to know what is available. */
export function nativeReader(hub: RunnerHub, getReach: () => Reach | undefined, other: NativeReader): NativeReader {
  return async (op, fields) => {
    const id = String(fields.id)
    const reach = getReach()
    const hosts = reach?.remoteTasks() ?? []
    const peer = hosts.find(h => h.device === fields.host || h.name === fields.host)
    const remote = hosts.find(h => h.tasks.some(t => remoteTaskKey(h.device, t.key) === id))
    const key = remote?.tasks.find(t => remoteTaskKey(remote.device, t.key) === id)?.key
    const report = async () => remote && key ? reach?.readSession(remote.device, key) : undefined
    switch (op) {
      case 'session.startStatus': {
        if (!peer?.online || !reach) return
        const task = await reach.checkRemoteStart(peer.device, String(fields.startId))
        return { host: peer.name, status: task ? 'started' : 'unconfirmed', task }
      }

      case 'session.steps':
      case 'session.step': {
        if (remote) return
        const log = hub.activity(id)
        const entries = log.length ? log : (await hub.history(id, false))?.entries ?? []
        const steps = entries.filter(item => item.kind === 'command' || item.kind === 'files' || item.kind === 'step' && item.step !== 'think')
        if (op === 'session.steps') return steps.slice(-16).map(item => ({ step: String(item.id),
          kind: item.step ?? item.kind, status: item.status, at: item.at, text: hideCommandSecrets(item.text).slice(0, 130) }))
        const row = steps.find(item => String(item.id) === fields.step)
        if (row) return { kind: row.step ?? row.kind, status: row.status, at: row.at, text: hideCommandSecrets(row.text).slice(0, 800),
          checklist: row.plan?.slice(0, 12), duration: row.took }
        return
      }
      case 'attachment.read': {
        if (remote && key) return pictureInfo(await reach?.readPicture(remote.device, key, String(fields.image)))
        const image = await hub.picture(id, String(fields.image))
        return image && { type: image.type, bytes: Buffer.byteLength(image.data, 'base64') }
      }
      case 'attachment.preview': return pictureInfo(await readPastedPicture(String(fields.imageRef)))
      case 'terminal.read': {
        // A remote terminal always needs the user's interactive lease. A
        // passive read must not open one or interrupt the current viewer.
        if (remote) return { interactiveOnly: true, available: !!remote.online }
        return hub.terminalSummary(id, Number(fields.cursor ?? 0))
      }
      case 'session.model': return remote ? (await report())?.model : hub.model(id)
      case 'session.offers': return remote ? undefined : hub.offers(id)
      case 'session.files':
      case 'session.commands': {
        if (remote) return (await report())?.activity.filter(item => item.kind === 'work').slice(-8)
        const log = hub.activity(id)
        const items = log.length ? log : (await hub.history(id, false))?.entries ?? []
        return items.filter(item => item.kind === (op === 'session.files' ? 'files' : 'command')).slice(-8)
          .map(({ text, status, at }) => ({ at, status, text: hideCommandSecrets(text).slice(0, 250) }))
      }

      case 'queue.list':
      case 'session.queue': {
        const queue = remote ? (await report())?.queue : hub.phoneQueue(id)
        return queue && { canSend: queue.canSend, note: queue.note,
          messages: queue.messages.map((text, index) => ({ index, text: text.slice(0, 300) })) }
      }
      case 'outbox.list': return reach?.queuedReplies().map(({ device, task, id }) => ({ device, task, id }))
      case 'outbox.available': return remote && key ? reach?.queuedReplies(remote.device, key).length : 0
      case 'agent.signInOptions': return peer ? undefined : hub.signInChoices(String(fields.runner))
      case 'agents.catalog': return (await hub.status()).map(({ runner, name, installed, removed }) => ({ runner, name, installed, removed }))
      case 'folders.list': return peer?.start?.browseFolders && reach?.readRemoteFolders(peer.device, peer.start.token,
        fields.parent === '.' ? '' : String(fields.parent), Number(fields.offset ?? 0))
      case 'groups.list':
        if (peer) return peer.groups?.map(({ id, kind, name, tasks }) => ({ group: id, kind, name, tasks: tasks.length }))
        break
      case 'devices.list': return reach?.state().devices.map(({ name, role, online, me, updateRequired }) =>
        ({ host: name, role, online, thisDevice: me, updateRequired }))
      case 'device.capabilities': {
        const state = reach?.state()
        const found = state?.devices.filter(d => d.name === fields.host || d.device === fields.host)
        if (!state || !found || found.length !== 1) return
        const device = found[0]
        return { host: device.name, role: device.role, online: device.online, controlHere: device.remoteControl,
          chatHere: device.chatReplies, terminalHere: state.terminalPeers?.includes(device.device), notifications: device.notifications,
          update: device.update?.canUpdate ? device.update.available : undefined, act: peer?.canAct,
          agentUsage: peer?.agentUsage, start: !!peer?.start, attachments: peer?.attachments,
          phones: device.phoneAccess?.map(row => ({ name: state.devices.find(d => d.device === row.device)?.name, access: row.access })) }
      }
      case 'device.recoveryList': return (await reach?.recoveryRequests())?.map(({ name, role }) => ({ host: name, role }))
      case 'device.activity': return reach?.state().acted.slice(0, 16)
    }
    return other(op, fields)
  }
}
