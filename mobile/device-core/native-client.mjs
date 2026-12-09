import { Reach } from './reach'
import { canUsePhoneChat } from './task-summaries'

const closingOutboxes = new Map()

function mayAnswer(host) {
  if (!host?.online || (host.role !== 'computer' && host.role !== 'server')) return false
  if (host.canAct !== undefined) return host.canAct === true
  // Older hosts share only an explicitly offered Codex choice, without a canAct bit.
  return host.role === 'computer' && !host.phoneReports && host.tasks.some(task => task.mine && task.agent === 'Codex' &&
    task.state === 'waiting' && task.pending.some(request => request.kind === 'question' && request.choices?.length))
}

export function createPhoneClient({ relay, name, email, userId, cloudflareOnly, accessToken, store, onChange, timing }) {
  const phone = new Reach({
    kind: 'phone', courier: relay, cloudflareOnly, name: () => name, store, timing,
    account: { who: () => ({ email, user: userId }), token: accessToken }
  })
  let closed = false
  let pairingGeneration = 0
  const active = new Set()
  const answered = new Set()
  const chatPending = new Set()
  const publish = () => {
    if (closed) return
    const state = phone.state()
    const reports = new Map(phone.remoteTasks().map(device => [device.device, device]))
    const blocked = state.link === 'refused' || state.connection === 'needs-pro' || state.connection === 'off'
    const outbox = cloudflareOnly && !blocked && !state.needsInvitation ? phone.replyOutbox() : undefined
    onChange({
      standing: state.standing, link: state.link, connection: state.connection,
      code: state.code, invitation: state.invitation, needsInvitation: state.needsInvitation, problem: state.problem,
      canPairDevices: state.canPairDevices,
      outgoingInvite: state.invite, adding: state.adding,
      ...(outbox?.queued.length ? { queuedReplies: outbox.queued } : {}),
      ...(outbox?.confirmations.length ? { replyConfirmations: outbox.confirmations } : {}),
      devices: state.standing === 'member' && !blocked ? state.devices.filter(device => !device.me && device.role !== 'phone').map(device => {
        const report = reports.get(device.device)
        const online = state.link === 'member' && device.online && !device.updateRequired
        const canAct = online && state.connection === 'on' && mayAnswer(report)
        const phoneReports = online && state.connection === 'on' && report?.phoneReports === true
        return { ...device, online, canAct, phoneReports,
          ...(phoneReports && typeof report?.agentUsage === 'boolean' ? { agentUsage: report.agentUsage } : {}),
          ...(phoneReports && report?.phoneAccessViaManager ? { phoneAccessViaManager: report.phoneAccessViaManager } : {}),
          ...(phoneReports && report?.chatFollow === true ? { chatFollow: true } : {}),
          ...(online && state.connection === 'on' && !report ? { tasksPending: true } : {}),
          tasks: online && state.connection === 'on' ? report?.tasks ?? [] : [] }
      }) : []
    })
  }
  phone.on('changed', publish)
  const queueAccount = cloudflareOnly ? userId : undefined
  const closing = queueAccount && closingOutboxes.get(queueAccount)
  const ready = closing ? closing.then(() => { if (!closed) return phone.start() }) : phone.start()

  return {
    ready,
    refreshSessions(scheduled) {
      if (!closed) void phone.refreshSessionSummaries(scheduled)
    },
    async pair() {
      const generation = pairingGeneration
      await ready
      if (!closed && generation === pairingGeneration) await phone.showCode()
    },
    async joinInvitation(invitation) {
      const generation = pairingGeneration
      await ready
      if (closed) throw new Error('The device connection is closed.')
      if (generation === pairingGeneration) await phone.joinInvitation(invitation)
    },
    cancelPair() { pairingGeneration++; if (!closed) phone.cancelCode() },
    async openInvite() {
      await ready
      if (closed) throw new Error('The device connection is closed.')
      await phone.openInvite()
    },
    async confirmAdd(device) {
      if (!closed) await phone.confirmAdd(device)
    },
    cancelAdd() { if (!closed) phone.cancelAdd() },
    queuesReports(device) { return !closed && phone.queuesPhoneReports(device) },
    async readReport(device, query, recent) {
      await ready
      if (closed) throw new Error('The device connection is closed.')
      return phone.readPhoneReport(device, query, recent)
    },
    async readPicture(device, task, picture, signal) {
      await ready
      return closed ? null : phone.readPicture(device, task, picture, signal)
    },
    followChat(device, task, recent, update) {
      if (!closed) return phone.followChat(device, task, recent, update)
    },
    canQueueReply(device, task) { return !closed && phone.canQueueReply(device, task) },
    async queueReply(device, task, message) {
      await ready
      if (closed) throw new Error('The device connection is closed.')
      await phone.queueReply(device, { ...message, task })
    },
    async cancelQueuedReply(device, id) {
      await ready
      if (closed) throw new Error('The device connection is closed.')
      await phone.cancelQueuedReply(device, id)
    },
    async chat(device, key, action) {
      await ready
      const state = phone.state()
      const host = phone.remoteTasks().find(entry => entry.device === device && entry.online && entry.phoneReports === true)
      const task = host?.tasks.find(item => item.key === key)
      if (closed || state.standing !== 'member' || state.link !== 'member' || state.connection !== 'on' ||
          host?.canAct !== true || !canUsePhoneChat(task, action)) {
        if (!closed && cloudflareOnly && action.what === 'send-message' && phone.canQueueReply(device, key)) {
          await phone.queueReply(device, { ...action, task: key })
          return 'waiting'
        }
        throw new Error('Continue this conversation on its computer.')
      }
      const pending = JSON.stringify([device, key])
      if (chatPending.has(pending)) throw new Error('A chat action is already being sent.')
      chatPending.add(pending)
      try {
        if (cloudflareOnly && action.what === 'send-message') return await phone.sendReply(device, { ...action, task: key })
        const delivery = await phone.act(device, { ...action, task: key })
        if (action.what === 'take-over') void phone.refreshSessionSummaries()
        if (action.what === 'send-message' && delivery !== 'sent' && delivery !== 'queued') throw new Error('Check the conversation for your message.')
        return delivery
      } finally { chatPending.delete(pending) }
    },
    async answer(deviceId, taskId, requestId, choice) {
      await ready
      const state = phone.state()
      const host = phone.remoteTasks().find(entry => entry.device === deviceId && entry.online)
      const task = host?.tasks.find(item => item.key === taskId && item.mine && item.state === 'waiting')
      const request = task?.pending.find(item => item.id === requestId && item.kind === 'question')
      const id = JSON.stringify([deviceId, taskId, requestId])
      if (closed || state.standing !== 'member' || state.link !== 'member' || state.connection !== 'on' || !mayAnswer(host) ||
          (host.canAct === undefined && task?.agent !== 'Codex') ||
          !Number.isSafeInteger(choice) || choice < 0 || choice >= (request?.choices?.length ?? 0) || answered.has(id)) {
        throw new Error('This question is no longer available.')
      }
      if (active.has(id)) throw new Error('Your answer is already being sent.')
      active.add(id)
      try {
        await phone.act(deviceId, { what: 'reply-choice', task: taskId, request: requestId, choice })
        answered.add(id)
        if (answered.size > 80) answered.delete(answered.values().next().value)
      } finally { active.delete(id) }
    },
    close() {
      if (closed) return
      closed = true
      phone.removeAllListeners()
      const saved = phone.stop()
      if (queueAccount) {
        // A newer client must read the queue after this client's last write finishes.
        const pending = Promise.all([closingOutboxes.get(queueAccount), saved])
        closingOutboxes.set(queueAccount, pending)
        pending.then(() => {
          if (closingOutboxes.get(queueAccount) === pending) closingOutboxes.delete(queueAccount)
        })
      }
    }
  }
}
