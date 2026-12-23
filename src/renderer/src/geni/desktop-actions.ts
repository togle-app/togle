import { onBehalf } from '@shared/geni-presence'
import { GENI_LOCAL, geniDate, geniRequestId, geniTaskName, type GeniSession, type GeniSnapshot } from '@shared/geni'
import { commonReview, type GeniNative } from '@shared/geni-review'
import { isGeniOperation, GENI_OPERATIONS } from '@shared/geni-operations'
import { callAppName } from '@shared/call-apps'
import { tellOthersLine } from '@shared/meeting'
import { studioReview } from '@shared/microphone-link'
import { desktopHandoff } from '@shared/reach'
import { readSetting, settingPatch } from '@shared/geni-settings'
import { externalUrl } from '@shared/links'
import { taskAssignment } from '@shared/task-list'
import { speakerReview } from './speaker-review'
import { playVoiceClip } from '../audio/playback'
import { deviceReview } from './device-review'
import { restoreTaskDraft } from '../kept'
import type { DesktopGeni } from './desktop'

const api = window.togle
export type ReviewPlan = { title: string; detail?: string; target?: GeniSession; label: string; danger?: boolean
  run?: (context: DesktopGeni) => Promise<unknown> | unknown; refreshed?: boolean }

const required = (ok: unknown): void => { if (!ok) throw new Error('The item or its permissions changed. Review it again.') }

export function resolveDevice(view: GeniSnapshot, host: string): string {
  if (!host || host === view.host || host === GENI_LOCAL) return GENI_LOCAL
  const ids = new Set([...view.workers, ...view.sessions].filter(row => row.host === host || row.device === host).map(row => row.device))
  if (ids.size !== 1) throw new Error('Choose a single shared device in Agents.')
  return [...ids][0]
}


/** A review is a single action on a captured target. Sensitive tasks use
 * Togle's native consent, folder review, pairing and sign-in surfaces. */
export async function desktopPlan(view: GeniSnapshot, p: GeniNative, meeting: string): Promise<ReviewPlan> {
  const { operation: op, fields: f } = p
  if (!isGeniOperation(op) || GENI_OPERATIONS[op][1] === 'read') throw new Error('This action is unavailable.')
  const [area, , title] = GENI_OPERATIONS[op]
  const common = commonReview(view, p)
  if (common) {
    const { route, ...details } = common
    if (route.kind === 'missing') return { ...details, label: 'Unavailable' }
    if (route.kind === 'change') return { ...details, label: details.title, refreshed: true, run: async ({ client }) => {
      if (await client.change(route.value, view.epoch)) client.home()
    } }
    return { ...details, label: 'Continue', run: ({ client, nav, setOpen }) => {
      if (route.kind === 'page') client.replace(route.value)
      else if (route.kind === 'meeting') client.meeting(route.id)
      else { client.back(); setOpen(false); if (route.kind === 'agents') nav.openTask('', {view:'session'}); else nav.openTodo() }
    } }
  }
  const value = (key: string) => String(f[key] ?? '')
  const id = value('id')
  const name = value('name')
  const host = value('host')
  const group = value('group')
  const subject = value('subject')
  const runner = value('runner')
  const text = value('text')
  const callId = value('callId')
  const account = value('account')
  const target = f.version ? view.sessions.find(s => s.id === id && s.version === f.version) : undefined
  if (f.version && !target && area !== 'Devices') throw new Error('The session changed. Review it again.')
  const parts = Object.entries(f).filter(([key]) => !['version', 'revision', 'listRevision', 'request', 'review', 'subscription', 'fileRef', 'capture', 'id', 'imageRef', 'callId'].includes(key))
  const detail = [target ? target.title + ' · ' + geniTaskName(target) : '',
    ...parts.map(([key, val]) => key === 'text' ? String(val) : key.replace(/([A-Z])/g, ' $1').toLowerCase() + ' · ' + val)].filter(Boolean).join('\n')
  const apply = (run: NonNullable<ReviewPlan['run']>, label: string = title, danger = false, description = detail): ReviewPlan =>
    ({ title, target, detail: description, label, danger, run, refreshed: true })
  const go = (run: NonNullable<ReviewPlan['run']>, label = 'Continue in Togle', description = detail): ReviewPlan =>
    ({ title, target, detail: description, label, run })
  const openSession = () => go(({ openTask }) => openTask(target?.id || '', target ? undefined : {view:'session'}), target ? 'Open session' : 'Open Agents')
  const openCall = () => go(({ nav, setOpen }) => {
    setOpen(false)
    if (callId) nav.openCall(callId)
    else nav.showLive()
  }, callId ? 'Open meeting' : 'Return to live meeting')
  const settings = (section?: Parameters<DesktopGeni['settings']>[0]) => go(m => m.settings(section), 'Open settings')
  const local = target?.device === GENI_LOCAL
  const key = target?.key || ''
  const folder = value('project')
  if (area === 'Meeting' && !['meeting.start', 'meeting.requestAccess', 'meeting.answerNotice'].includes(op))
    required(meeting)
  switch (op) {
    case 'session.start':
    case 'session.reviewFolder':
    case 'assignment.open':
    case 'folder.pickTask': {
      const device = resolveDevice(view, host)
      const worker = view.workers.find(w => w.runner === runner && w.device === device)
      const project = worker?.folder && [worker.folder, 'default', ''].includes(folder) ? worker.folder : undefined
      const todo = view.todos.find(item => String(item.line) === f.todo)
      if (op === 'session.start' && !worker) throw new Error('This agent is no longer available.')
      if (f.todo && !todo) throw new Error('This to-do is no longer available.')
      if (callId && device === GENI_LOCAL) {
        const call = await api.callSession(callId)
        if (!call || !project || !worker || !text) return openCall()
        return apply(async m => {
          const [sent] = await api.giveCall({ call: callId, tasks: [], prompt: onBehalf(view.assistant) + '\n' + text,
            start: { runner: worker.runner, folder: project } })
          if (!sent?.ok) throw new Error(sent?.problem || 'Unable to start the task.')
          m.openTask(sent.key)
        }, 'Start task with meeting', true, 'Give the full notes and transcript of “' + call.title + '” to ' +
          worker.name + ' in ' + project + '?\n\n' + text)
      }
      return go(() => api.openTaskBox({ prompt: text ? onBehalf(view.assistant) + '\n' + text : undefined, runner: worker?.runner,
        title: value('title') || undefined, asks: f.asks ? true : undefined, newTask: op === 'session.start' ? true : undefined,
        device: device === GENI_LOCAL ? undefined : device, folder: project, group: group || undefined,
        todo: todo && { text: todo.text, line: todo.line }, remoteCall: callId || undefined }), 'Review in New task',
        [detail, f.fileRef ? 'Choose the file in New task.' : '', folder && !project ? 'Choose the project folder in New task.' : '',
          callId ? 'Include this meeting excerpt with the new task.' : ''].filter(Boolean).join('\n'))
    }
    case 'assignment.close':
    case 'session.cancelReview':
    case 'session.startReviewed':
    case 'terminal.review': {
      const closing = op === 'assignment.close' || op === 'session.cancelReview'
      return go(({ client }) => client.change({ op: 'assignment', action: closing ? 'close' : 'focus' }, view.epoch),
        closing ? 'Close New task' : 'Continue in New task',
        closing ? 'Close the task window and cancel any pending folder review.' : 'Finish the folder review directly in the task window.')
    }
    case 'session.interrupt':
      if (local && target?.send && text.trim() && !text.trim().startsWith('/'))
        return apply(() => api.interruptRunnerTask(key, onBehalf(view.assistant) + '\n' + text), 'Interrupt & send', true)
      return openSession()
    case 'session.endCommands':
      if (!target?.online || target.terminal) return openSession()
      return apply(() => local ? api.endRunnerCommands(key) :
        api.reachAct(target.device, { what: 'end-commands', task: key, ifUpdatedAt: target.at }), 'End running commands', true)
    case 'session.takeOver':
      if (!target) return openSession()
      if (local) return apply(async m => { await api.takeOverRunnerTask(key); m.openTask(id) }, title, true)
      return apply(async m => {
        const device = (await api.reachRemoteTasks()).find(d => d.device === target.device)
        const task = device?.tasks.find(t => t.key === key && t.updatedAt === target.at)
        const offer = device && task && desktopHandoff(device, task)
        if (!offer?.token) throw new Error('Takeover is no longer available.')
        await api.reachAct(target.device, { what: 'take-over', task: key, ifUpdatedAt: target.at, token: offer.token })
        m.openTask(target.id)
      }, title, true)
    case 'session.close':
      return local ? apply(() => api.closeRunnerTask(key), title, true) : openSession()
    case 'session.visibility': {
      const visibility = f.visibility
      if (!local || visibility !== 'active' && visibility !== 'archived' && visibility !== 'removed') return openSession()
      return apply(() => api.changeTaskGroups({ kind: 'session-visibility', task: key, visibility }), title, visibility === 'removed')
    }
    case 'session.allowAlways': {
      if (!local) return openSession()
      const request = (await api.runnerDetail(key)).task.pending.find(q => q.id === value('request'))
      if (!request?.always || request.danger) return openSession()
      return go(m => m.openTask(id, { view: 'cards', request: request.id }), 'Review in session',
        'Review the agent’s ongoing permission in the original request.\n' + request.always)
    }
    case 'session.handBack': {
      if (!local) return openSession()
      const task = (await api.runnerDetail(key)).task
      if (!task.mine || !task.screen) return openSession()
      return apply(async m => {
        const handoff = await api.handBackRunnerTask(key)
        m.openTask(id, { view: 'cards', handoff })
      }, 'Hand back', true, detail + '\nClose the agent screen here and show the command to continue in your terminal.')
    }
    case 'session.subscribe': return go(m => m.openTask(id, { view: 'cards' }), 'Follow in Chat', detail)
    case 'session.unsubscribe': return go(m => m.openTask('', { view: 'list' }), 'Leave conversation',
      detail + '\nReturn to the task list. The agent will keep working.')
    case 'session.open':
    case 'assignment.send': return openSession()
    case 'outbox.enqueue':
      if (!target || local || !text || text.trim().startsWith('/')) return openSession()
      return apply(() => api.queueReachReply(target.device, { what: 'send-message', task: key, id: geniRequestId(),
        ifLogin: target.origin ?? view.workers.find(w => w.device === target.device && w.runner === target.runner)?.login?.tag,
        createdAt: Date.now(), text: onBehalf(view.assistant) + '\n' + text }), 'Queue for delivery')
    case 'outbox.cancel': return apply(() => api.cancelQueuedReachReply(resolveDevice(view, host), value('replyId')), title, true)
    case 'queue.send':
    case 'queue.remove':
    case 'queue.interrupt': {
      if (!target) return openSession()
      const index = Number(f.index)
      if (local) {
        const queued = (await api.runnerTasks()).find(s => s.key === key)?.held
        if (!queued?.[index]) return openSession()
        return apply(async () => {
          const fresh = (await api.runnerTasks()).find(s => s.key === key)?.held
          required(JSON.stringify(queued) === JSON.stringify(fresh))
          await api.heldRunnerReply(key, op === 'queue.send' ? 'send' : op === 'queue.interrupt' ? 'interrupt' : 'drop', index)
        }, op === 'queue.remove' ? title : op === 'queue.send' ? 'Send queued messages' : 'Interrupt & send queue',
        op !== 'queue.send', detail + '\n' + (op === 'queue.remove' ? queued[index] : queued.join('\n')))
      }
      if (op === 'queue.interrupt') return openSession()
      const queue = (await api.reachSession(target.device, key)).report.queue
      if (!queue?.messages[index]) return openSession()
      return apply(() => api.reachAct(target.device, { what: 'manage-queue', action: op === 'queue.send' ? 'send' : 'remove',
        index, task: key, revision: queue.revision, ifUpdatedAt: target.at }), op === 'queue.send' ? 'Send queued messages' : title, op === 'queue.remove',
        detail + '\n' + (op === 'queue.send' ? queue.messages.join('\n') : queue.messages[index]))
    }
    case 'queue.takeBack': {
      if (!local || !target?.online || target.runner !== 'claude' || target.requests.length || target.state === 'waiting') return openSession()
      // A queue may only be removed if the session has a task composer to receive it.
      const canRestore = async () => (await api.todoList()).items.some(item =>
        !item.done && taskAssignment(item, view.work?.links) === key)
      if (!await canRestore()) return openSession()
      return apply(async m => {
        required(await canRestore())
        const words = await api.takeBackRunnerQueue(key)
        restoreTaskDraft(key, words)
        m.openTask(id, { view: 'cards' })
      }, 'Return queue to Chat', false, detail + '\nTake back the pending messages from Claude and append them to this session’s draft.')
    }

    case 'folder.pick': return go(() => api.openTaskBox({}), 'Choose folder for a task')
    case 'folder.create': {
      const device = resolveDevice(view, host)
      const peer = (await api.reachRemoteTasks()).find(d => d.device === device)
      const workspace = peer?.start?.workspace
      if (!peer?.online || !peer.start?.createFolders || !workspace) return go(() => api.openTaskBox({ device }), 'Review folders in New task')
      const parent = value('parent') === '.' ? '' : value('parent')
      return go(({ client }) => client.change({ op: 'create-folder', device, workspace, parent, name }, view.epoch), 'Create folder',
        peer.name + ' · ' + [peer.start.folder, parent, name].filter(Boolean).join('/'))
    }
    case 'group.create':
    case 'group.rename':
    case 'group.remove': {
      const device = resolveDevice(view, host)
      const change = op === 'group.create' ? { kind: 'make', name, id: geniRequestId() } as const :
        op === 'group.rename' ? { kind: 'rename', group, name } as const : { kind: 'remove', group } as const
      return apply(() => device !== GENI_LOCAL ? api.reachChangeGroup(device, change) :
        api.changeTaskGroups(change.kind === 'make' && f.workspace ? { ...change, workspace: value('workspace') } : change),
        title, op === 'group.remove')
    }
    case 'group.place':
      return target ? apply(() => local ? api.changeTaskGroups({ kind: 'place', task: key, group, subject: subject || undefined }) :
        api.reachChangeGroup(target.device, { kind: 'place', task: key, group })) : openSession()
    case 'group.reset': return local ? apply(() => api.changeTaskGroups({ kind: 'put-back', task: key })) : openSession()
    case 'subject.rename': return apply(() => api.changeTaskGroups({ kind: 'rename-subject', group, from: subject, to: name }))
    case 'subject.fold': return apply(() => api.changeTaskGroups({ kind: 'fold-subject', group, subject, folded: f.folded === true }))
    case 'agent.restore':
    case 'agent.signIn': {
      if (resolveDevice(view, host) !== GENI_LOCAL) return openSession()
      if (op === 'agent.restore') return apply(() => api.restoreCodingAgent(runner))
      return go(() => api.signInAgent(runner, value('method')), 'Continue to sign-in')
    }
    case 'agent.add':
    case 'agent.remove':
    case 'agent.edit': return settings('agents')
    case 'terminal.resize':
      if (target?.terminal && local && Number(f.columns) >= 20 && Number(f.columns) <= 500 && Number(f.rows) >= 4 && Number(f.rows) <= 200)
        return apply(() => api.terminalResize(key, Number(f.columns), Number(f.rows)))
      return openSession()
    // Terminal prompts, file selections and pasted bytes always use the visible
    // session. Never interpret model text as a path, keystroke or clipboard.
    case 'attachment.open':
    case 'attachment.pick':
    case 'attachment.paste':
    case 'attachment.send':
      return go(m => m.openTask(id, { view: 'cards' }), 'Review files in Chat')
    case 'attachment.toTerminal':
    case 'terminal.open':
    case 'terminal.input':
    case 'terminal.paste':
    case 'terminal.copy':
    case 'terminal.dictate':
    case 'terminal.subscribe':
      return go(m => m.openTask(id, { view: 'session' }), 'Open terminal',
        detail + (op === 'terminal.input' ? '\nReview and enter the command on the agent’s own screen.' : ''))
    case 'terminal.close': return go(m => m.openTask(id, { view: 'cards' }), 'Return to Chat')
    case 'todo.clear': {
      const rows = view.todos.map(({ line, text }) => ({ line, text }))
      return apply(() => api.clearTodos(rows), 'Clear ' + rows.length + ' to-dos', true, rows.map(row => row.text).join('\n'))
    }
    case 'todo.reveal': return go(() => api.showTodoFile(), 'Show file')
    case 'meeting.requestAccess': return settings('speech')
    case 'meeting.start': return go(m => m.nav.start(), 'Review meeting')
    case 'meeting.end': return apply(m => m.call.stop(), 'Stop taking notes', true)
    case 'meeting.mic':
      return apply(m => {
        required(m.call.manualMic && m.call.inputs.me.state !== 'unavailable')
        if (f.enabled === (m.call.inputs.me.state === 'paused')) m.call.toggleMic()
      }, f.enabled ? 'Include my mic' : 'Pause my mic')
    case 'meeting.systemAudio':
      return apply(m => {
        required(m.call.inputs.them.state !== 'unavailable')
        if (f.enabled === (m.call.inputs.them.state === 'paused')) m.call.toggleSystemAudio()
      }, f.enabled ? 'Include call audio' : 'Pause call audio')
    case 'meeting.mark': {
      const call = await api.currentCall()
      const turn = call.transcript.find(row => row.id === f.turn)
      if (!turn || call.key !== meeting) throw new Error('This line is no longer in the active transcript.')
      return apply(() => api.markCall({ call: meeting, turn: turn.id, enabled: f.enabled === true }),
        f.enabled ? 'Mark this line' : 'Remove mark', false, turn.text)
    }
    case 'meeting.copy': return apply(m => navigator.clipboard.writeText(m.call.transcript
      .map(row => (row.speaker === 'me' ? 'You' : 'Them') + ' · ' + row.text).join('\n')), 'Copy transcript')
    case 'meeting.clear': return apply(async m => {
      await api.clearTranscript(meeting)
      m.client.startLive(meeting, m.state.event)
      m.setReplies(false)
    }, 'Clear transcript', true, 'Remove all transcript lines, bookmarks and private Geni replies so far. Notes will continue. Audio recordings are kept.')
    case 'meeting.link': {
      required(meeting === callId)
      const hint = /^(choose|current|S\d+)$/i.test(id) ? '' : id
      return go(m => m.client.replace({ page: 'call-sources', call: meeting, hint }), 'Choose sessions',
        'Choose what Geni can read for this meeting. This sends nothing to the agents.')
    }
    case 'meeting.unlink': {
      const { keys } = await api.callAgents(meeting)
      const prep = view.events.find(e => e.call === meeting && e.sources.includes(id))
      if (prep) return go(m => m.client.replace({ page: 'sources', id: prep.id }), 'Edit preparation sources', prep.title + '\n' + detail)
      if (!local || !keys.includes(key)) return apply(m => {
        const list = m.client.callSources() ?? []
        required(list.some(row => row.id === id))
        m.client.selectCallSources(list.filter(row => row.id !== id))
      }, 'Remove from Geni context')
      return apply(async () => {
        const updated = await api.callAgents(meeting)
        required(updated.keys.includes(key))
        await api.setCallAgents(meeting, updated.keys.filter(k => k !== key))
      }, 'Unlink from meeting')
    }
    case 'meeting.share': {
      if (!local || !target?.send) return openSession()
      return apply(async () => {
        const [result] = await api.giveCall({ call: meeting, tasks: [key], prompt: '' })
        if (!result?.ok) throw new Error(result?.problem || 'The session did not accept this meeting.')
      }, 'Give meeting to agent', true, 'This agent will receive the meeting so far, including the transcript.\n' + detail)
    }
    case 'meeting.screen': return go(m => m.setDialog('monitor'), 'Choose a display')
    case 'meeting.unmonitor': return apply(m => m.setScreen(), 'Turn off screen')
    case 'capture.open':
    case 'meeting.screenshot': return meeting ? go(m => m.setDialog('capture'), 'Choose a screenshot') : settings('keys')
    case 'capture.cancel':
    case 'meeting.detachImage': return apply(m => m.discard())
    case 'meeting.attachImage':
    case 'meeting.sendImage': return go(m => m.setDialog(m.picture ? 'picture' : 'capture'), 'Review picture')
    case 'meeting.record': return meeting ? go(m => m.setDialog('record'), 'Review recording') : go(m => m.nav.start(), 'Review meeting')
    case 'meeting.stopRecording': return apply(m => m.call.endClip(), 'Stop recording')
    case 'meeting.auto': return apply(m => m.setReplies(f.enabled === true), f.enabled ? 'Suggest replies' : 'Stop suggestions')
    case 'meeting.reply':
    case 'meeting.recap':
    case 'meeting.compare': return go(({ client }) => { client.mode('meeting'); return client.run('/' + op.slice(8)) }, 'Ask in this meeting')
    case 'meeting.follow':
    case 'meeting.unfollow': {
      const current = await api.currentCall()
      const source = current.source
      if (!source || current.key !== meeting) throw new Error('No supported meeting is currently detected.')
      const app = callAppName(source.app)
      const enabled = op === 'meeting.follow'
      if (enabled && !['current', 'detected', source.app, app.toLowerCase()].includes(value('source').toLowerCase()))
        throw new Error('The detected meeting is in ' + app + '. Choose that meeting again.')
      if (!enabled && !source.following) throw new Error('You already control the microphone manually.')
      return apply(async m => {
        const now = await api.currentCall()
        required(now.key === meeting && now.source?.id === source.id && now.source.following === source.following)
        await m.call.follow(enabled ? source.id : false)
      }, enabled ? 'Follow ' + app : 'Stop following', false, enabled ?
        'Let ' + app + ' control when your microphone contributes to notes and recordings. Notes stop when you leave that meeting.' :
        'Your microphone will be paused. Use the meeting controls to enable it manually. Notes keep running until you stop them.')
    }
    case 'meeting.notify': return apply(() => api.setToldOthers(true), 'I told everyone', false,
      'Tell everyone on the call before confirming.\n\n' + tellOthersLine())
    case 'meeting.answerNotice': return f.choice === 'later' ? apply(() => api.answerCallNotice('later')) : go(m => m.nav.start(), 'Review meeting')
    case 'call.rename':
    case 'call.export': {
      const row = await api.callSession(callId)
      if (!row || row.status === 'live') throw new Error('Choose a saved meeting.')
      if (op === 'call.export') return go(() => api.exportCallSession(callId), 'Choose save location', row.title)
      return apply(async () => {
        required((await api.callSession(callId))?.title === row.title)
        return api.renameCallSession(callId, value('title'))
      }, 'Rename meeting', false, row.title + ' → ' + value('title'))
    }
    case 'call.playRecording':
    case 'call.deleteRecording': {
      const find = async () => (await api.meetingMedia({ op: 'clips', call: callId })).clips
        ?.find(clip => clip.call === callId && clip.id === f.recording)
      const clip = await find()
      if (!clip) throw new Error('That meeting recording is no longer available.')
      const description = clip.title + ' · ' + geniDate(clip.at, view.zone) + ' · ' + Math.ceil(clip.duration / 1000) + 's'
      if (op === 'call.playRecording') return go(async m => {
        required(await find())
        m.client.replace({ page: 'recordings', play: clip.id })
      }, 'Play on this computer', description)
      return apply(async m => {
        required(await find())
        await api.meetingMedia({ op: 'delete', id: clip.id })
        m.call.clipsChanged()
      }, 'Delete recording', true, description + '\nPermanently delete this audio clip? Your notes and other recordings will stay.')
    }
    case 'call.open': return openCall()
    case 'call.delete': {
      const row = await api.callSession(callId)
      if (!row || callId === meeting || row.status === 'live') throw new Error('End the meeting before deleting its record.')
      return apply(async m => {
        await api.deleteCallSession(callId)
        m.nav.meetingList()
      }, 'Delete meeting', true, 'Permanently delete “' + row.title + '”, its notes, transcript and recordings from this desktop?')
    }
    case 'call.acceptTodo':
    case 'call.dismissTodo': {
      const offer = (await api.meetingOffers(callId)).items.find(item => item.callId === callId && item.text === value('offer'))
      if (!offer) throw new Error('This suggestion changed. Check the meeting notes.')
      const action = op === 'call.acceptTodo' ? 'add' : 'dismiss'
      return apply(() => api.reviewMeetingTodo(callId, offer.text, action), action === 'add' ? 'Add to-do' : 'Dismiss suggestion',
        action === 'dismiss', offer.title + '\n' + offer.text)
    }
    case 'call.generateNotes':
    case 'call.saveNotes':
    case 'call.savePersonal': {
      const row = await api.callSession(callId)
      if (!row) throw new Error('This meeting is no longer available.')
      const description = row.title + '\n' + detail
      if (op === 'call.saveNotes') return apply(() => api.saveCallNotes(callId, row.minutes?.revision, text), 'Replace notes', true, description)
      if (op === 'call.savePersonal') return apply(() => api.savePersonalCallNotes(callId, row.personalNotes ?? '', text), 'Replace my notes', true, description)
      const template = f.template
      if (template !== 'concise' && template !== 'detailed' && template !== 'action-items') return openCall()
      return apply(() => api.generateCallNotes(callId, template, row.minutes?.revision, value('source') || undefined), title, false, description)
    }
    case 'call.shareNotes':
    case 'call.shareExcerpt': {
      const row = await api.callSession(callId)
      if (!target?.send || !row) return openCall()
      const body = op === 'call.shareNotes' ? row.summary || row.notes : value('excerpt')
      if (!body.trim() || body.length > 4000 || op === 'call.shareExcerpt' && ![row.summary, row.notes, ...row.transcript.map(t => t.text)].some(t => t.includes(body)))
        return openCall()
      return go(m => m.client.review({ kind: 'session', decision: { action: 'send', id, version: target.version, text: body } }),
        'Review exact message', row.title + '\n' + target.title)
    }
    case 'voice.rename':
    case 'voice.forget':
    case 'voice.merge':
    case 'speaker.rename':
    case 'speaker.merge':
    case 'speaker.confirm':
    case 'speaker.sample':
    case 'speaker.finish':
      return speakerReview(api, op, f, meeting, pcm => playVoiceClip(pcm, 16_000, () => {}))
    case 'device.notifications':
    case 'device.update':
    case 'device.remove':
    case 'device.terminalAccess':
    case 'device.controlAccess':
    case 'device.phoneAccess': return deviceReview(api, op, f)
    case 'device.connect': return go(async m => { await api.reachConnect(); m.settings('devices') }, 'Connect this computer')
    case 'device.cancelJoin': return apply(() => api.reachCancelAdd())
    case 'device.cancelInvite': return apply(() => api.reachCancelInvitation())
    case 'device.invite': return go(async m => { await api.reachInvite(); m.settings('devices') }, 'Review invitation')
    case 'devices.open':
    case 'device.join':
    case 'device.confirm':
    case 'device.requestCode':
    case 'device.signIn':
    case 'device.signOut':
    case 'device.restart':
    case 'device.recoveryCopy':
    case 'device.recoveryApprove': return settings('devices')
    case 'ai.cancelSignIn': return apply(() => api.cancelAccountSignIn(account))
    case 'ai.addAccount':
    case 'ai.removeAccount':
    case 'ai.connectionModel':
    case 'ai.signIn':
    case 'ai.signOut':
    case 'ai.addConnection':
    case 'ai.removeConnection':
    case 'ai.select': return settings('connections')
    case 'account.sendCode':
    case 'account.signIn':
    case 'account.signOut':
    case 'account.joinWaitlist':
    case 'account.leaveWaitlist': return settings('ai')
    case 'microphone.prepare': return apply(() => api.prepareCallMicrophone())
    case 'microphone.enable': return apply(() => api.turnOnMicrophone())
    case 'microphone.show':
    case 'microphone.settings': return go(() => api.showMicrophone(f.page === 'calibrate' ? 'calibrate' : 'settings'), 'Open Togle Studio')
    case 'account.provider':
    case 'account.cancel':
    case 'plan.startTrial':
    case 'mic.calibrate':
    case 'mic.refresh':
    case 'mic.unmute':
    case 'mic.system':
    case 'mic.cancelCalibration':
    case 'mic.resetCalibration':
    case 'mic.meter':
    case 'recording.request':
    case 'recording.consent':
    case 'recording.cancel':
    case 'recording.mark':
    case 'recording.stop':
    case 'recording.delete':
    case 'recording.play': {
      const page = studioReview({ ...f, operation: op })
      if (!page) throw new Error('Select the current item in Togle Studio.')
      return go(() => api.showMicrophone(page), 'Review in Togle Studio',
        'Studio will show the control for your review. ' + (op.startsWith('recording.') ? 'This is a Studio Replay recording.' : detail))
    }
    case 'speech.cancel': return apply(() => api.cancelLocalSpeech())
    case 'speech.install': return settings('speech')
    case 'dictation.agent': return apply(() => api.setDictationAgent(runner || undefined))
    case 'dictation.word': return apply(() => api.editDictationVocabulary(account,
      { kind: 'word', word: value('word'), heardAs: value('pronunciation'), id: id || undefined }))
    case 'dictation.snippet': return apply(() => api.editDictationVocabulary(account,
      { kind: 'snippet', phrase: value('phrase'), text, id: id || undefined }))
    case 'dictation.remove': return apply(() => api.editDictationVocabulary(account, { kind: 'remove', id }), title, true)
    case 'dictation.keep': return apply(() => api.keepDictationHistory(account, f.enabled === true), title, !f.enabled)
    case 'dictation.expand': return apply(() => api.expandDictation(f.expanded === true, true))
    case 'dictation.start':
    case 'dictation.stop': return apply(async () => {
      const state = await api.dictationStatus()
      required(op === 'dictation.stop' ? state.phase === 'recording' : ['idle', 'ready', 'done', 'error'].includes(state.phase))
      await api.toggleDictation()
    })
    case 'dictation.cancel': return apply(() => api.cancelDictation(id || undefined))
    case 'dictation.copy': return apply(() => api.copyDictationText(id || undefined))
    case 'dictation.settings': return settings('dictation')
    case 'settings.set': {
      const field = value('field')
      const next = value('value')
      const patch = settingPatch(field, next)
      if (!patch) return settings()
      const previous = readSetting(await api.getSettings(), field)
      return apply(async () => {
        required(readSetting(await api.getSettings(), field) === previous)
        await api.updateSettings(patch)
      }, 'Apply change', false, field + ' · ' + String(previous) + ' → ' + next)
    }
    case 'shortcut.set': {
      const key = (await api.listHotkeys()).find(k => k.id === id)
      if (!key) return settings('keys')
      return apply(() => api.setHotkey(key.id, value('keys')), title, false, key.label + ' · ' + key.keys + ' → ' + value('keys'))
    }
    case 'shortcuts.pause': return apply(() => api.pauseHotkeys(f.paused === true),
      f.paused ? 'Pause shortcuts' : 'Resume shortcuts', false,
      f.paused ? 'Pause Togle shortcuts on this desktop for 30 seconds.' : 'Turn Togle shortcuts back on now.')
    case 'shortcut.answer': return f.choice === 'change' || f.choice === 'keep' ?
      apply(() => api.answerKeysNotice(f.choice === 'change' ? 'change' : 'keep')) : settings('keys')
    case 'notice.open': return go(() => api.openTaskFromNotice(id), 'Open in Tasks')
    case 'notice.dismiss': return apply(() => api.dismissTaskNotice(id), 'Dismiss notice', false, id)
    case 'app.checkUpdate': return apply(() => api.checkForUpdates())
    case 'app.install': {
      const current = await api.updateStatus()
      if (current.phase !== 'ready' || !current.version) return settings()
      return apply(async () => {
        const next = await api.updateStatus()
        required(next.phase === 'ready' && next.version === current.version && next.channel === current.channel)
        return api.installUpdate()
      }, 'Install update', true, 'Togle ' + current.current + ' → ' + current.version + '. Togle may restart to finish installing.')
    }
    case 'app.openLink': {
      const url = externalUrl(value('link'))
      if (!url?.startsWith('https://')) throw new Error('Choose a secure web link.')
      return go(() => api.openExternal(url), 'Open in browser', url)
    }
    case 'window.minimize': return apply(() => api.minimize())
    case 'window.maximize': return apply(async () => { if ((await api.isMaximized()) !== f.enabled) api.maximize() })
    case 'window.close': return apply(() => api.close(), 'Close to tray')
    default: throw new Error('Ask for a fresh suggestion to review this action.')
  }
}
