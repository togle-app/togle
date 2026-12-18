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

export function createPhoneClient({ relay, name, email, userId, accessToken, store, onChange, timing }) {
  const phone = new Reach({
    kind: 'phone', courier: relay, name: () => name, store, timing,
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
    const outbox = !blocked && !state.needsInvitation ? phone.replyOutbox() : undefined
    onChange({
      standing: state.standing, link: state.link, connection: state.connection,
      invitation: state.invitation, needsInvitation: state.needsInvitation, problem: state.problem,
      canPairDevices: state.canPairDevices,
      outgoingInvite: state.invite, adding: state.adding,
      ...(outbox?.queued.length ? { queuedReplies: outbox.queued } : {}),
      ...(outbox?.confirmations.length ? { replyConfirmations: outbox.confirmations } : {}),
      devices: state.standing === 'member' && !blocked ? state.devices.filter(device => !device.me && device.role !== 'phone').map(device => {
        const report = reports.get(device.device)
        const online = state.link === 'member' && device.online && !device.updateRequired
        const canAct = online && state.connection === 'on' && mayAnswer(report)
        const phoneReports = online && state.connection === 'on' && report?.phoneReports === true
        const geni = online && state.connection === 'on' && device.role === 'computer' ? phone.geniState?.(device.device) : undefined
        return { ...device, online, canAct, phoneReports,
          ...(geni ? { geni } : {}),
          ...(phoneReports && typeof report?.agentUsage === 'boolean' ? { agentUsage: report.agentUsage } : {}),
          ...(phoneReports && report?.phoneAccessViaManager ? { phoneAccessViaManager: report.phoneAccessViaManager,
            ...(state.manager ? { phoneManager: state.manager } : {}) } : {}),
          ...(phoneReports && report?.chatFollow === true ? { chatFollow: true } : {}),
          ...(phoneReports && report?.sessionCatalog?.more ? { moreSessions: true } : {}),
          ...(online && state.connection === 'on' && !report ? { tasksPending: true } : {}),
          tasks: online && state.connection === 'on' ? report?.tasks ?? [] : [] }
      }) : []
    })
  }
  phone.on('changed', publish)
  const closing = userId && closingOutboxes.get(userId)
  const ready = closing ? closing.then(() => { if (!closed) return phone.start() }) : phone.start()

  return {
    ready,
    refreshSessions(scheduled) {
      if (!closed) void phone.refreshSessionSummaries(scheduled)
    },
    async joinInvitation(invitation) {
      const generation = pairingGeneration
      await ready
      if (closed) throw new Error('The device connection is closed.')
      if (generation === pairingGeneration) await phone.joinInvitation(invitation)
    },
    cancelPair() { pairingGeneration++; if (!closed) phone.cancelInvitation() },
    async openInvite() {
      await ready
      if (closed) throw new Error('The device connection is closed.')
      await phone.openInvite()
    },
    async confirmAdd(device) {
      if (!closed) await phone.confirmAdd(device)
    },
    cancelAdd() { if (!closed) phone.cancelAdd() },
    refreshGeni(device) { if (!closed) phone.refreshGeni(device) },
    async queryGeni(device, query) {
      await ready
      if (closed) throw new Error('The device connection is closed.')
      return phone.queryGeni(device, query)
    },
    queuesReports(device) { return !closed && phone.queuesPhoneReports(device) },
    async readReport(device, query, recent) {
      await ready
      if (closed) throw new Error('The device connection is closed.')
      return phone.readPhoneReport(device, query, recent)
    },
    async loadMoreSessions(device) {
      await ready
      if (!closed) await phone.loadMoreSessions(device)
    },
    async readPicture(device, task, picture, signal, maxBytes) {
      await ready
      return closed ? null : phone.readPicture(device, task, picture, signal, maxBytes)
    },
    followChat(device, task, recent, update) {
      if (!closed) return phone.followChat(device, task, recent, update)
    },
    watchTerminal(device, task, size, viewer, pane) {
      if (!closed) return phone.watchTerminal(device, task, size, viewer, pane)
    },
    canQueueReply(device, task) { return !closed && phone.canQueueReply(device, task) },
    async queueReply(device, task, message) {
      await ready
      if (closed) throw new Error('The device connection is closed.')
      const origin = phone.remoteTasks().find(peer => peer.device === device)?.tasks.find(t => t.key === task)?.origin
      await phone.queueReply(device, { ...(origin ? { ifLogin: origin } : {}), ...message, task })
    },
    async cancelQueuedReply(device, id) {
      await ready
      if (closed) throw new Error('The device connection is closed.')
      await phone.cancelQueuedReply(device, id)
    },
    async chat(device, key, action) {
      await ready
      const state = phone.state()
      const report = phone.remoteTasks().find(entry => entry.device === device)
      const host = report?.online && report.phoneReports === true ? report : undefined
      const task = report?.tasks.find(item => item.key === key)
      if (action.what === 'send-message' && task?.origin) action = { ifLogin: task.origin, ...action }
      if (closed || state.standing !== 'member' || state.link !== 'member' || state.connection !== 'on' ||
          host?.canAct !== true || !canUsePhoneChat(task, action)) {
        if (!closed && action.what === 'send-message' && phone.canQueueReply(device, key)) {
          await phone.queueReply(device, { ...action, task: key })
          return 'waiting'
        }
        throw new Error('Continue this conversation on its computer.')
      }
      const pending = JSON.stringify([device, key])
      if (chatPending.has(pending)) throw new Error('A chat action is already being sent.')
      chatPending.add(pending)
      try {
        if (action.what === 'send-message') return await phone.sendReply(device, { ...action, task: key })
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
      if (userId) {
        // A newer client must read the queue after this client's last write finishes.
        const pending = Promise.all([closingOutboxes.get(userId), saved])
        closingOutboxes.set(userId, pending)
        pending.then(() => {
          if (closingOutboxes.get(userId) === pending) closingOutboxes.delete(userId)
        })
      }
    }
  }
}
