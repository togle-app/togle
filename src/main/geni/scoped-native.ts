import type { NativeReader } from './tools'

/** Session IDs have already been resolved against the active view in tools.
 * A named workspace never passes installation-wide lists of unrelated
 * conversations, contacts, accounts, folders or activity to a provider. */
export function scopedNative(read: NativeReader, owns: (id: string) => boolean,
  live: () => string | undefined, source?: string): NativeReader {
  return async (operation, fields) => {
    // Even a desktop without named workspaces can switch its default AI.
    if (!source && !operation.startsWith('call.') && !operation.startsWith('calls.') &&
        !operation.startsWith('meeting.') && operation !== 'speaker.list') return read(operation, fields)
    switch (operation) {
      case 'session.steps': case 'session.step': case 'attachment.read': case 'terminal.read':
      case 'session.model': case 'session.offers': case 'session.files': case 'session.commands':
      case 'queue.list': case 'session.queue': case 'outbox.available':
        return fields.id ? read(operation, fields) : undefined
      case 'agent.models': return read(operation, source ? { ...fields, source } : fields)
      case 'meeting.state': case 'meeting.context': case 'meeting.transcript':
      case 'meeting.lastShared': case 'meeting.screens':
        return owns(live() || '') ? read(operation, fields) : undefined
      case 'calls.list': case 'calls.search': case 'call.recordings': {
        const records = await read(operation, fields)
        return Array.isArray(records) ? records.filter(r => owns(String(r.call ?? r.id))) : []
      }
      case 'call.read': case 'speaker.list': case 'call.offers':
        return fields.callId && owns(String(fields.callId)) ? read(operation, fields) : undefined
      case 'dictation.vocabulary': case 'dictation.history':
        return fields.account === source ? read(operation, fields) : undefined
      case 'app.version': case 'meeting.access': case 'window.state':
      case 'shortcuts.list': case 'dictation.status': case 'meeting.notice':
      case 'speech.local': case 'speech.status':
        return read(operation, fields)
    }
  }
}
