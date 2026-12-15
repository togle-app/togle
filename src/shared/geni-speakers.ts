import { speakerLabel } from './meeting'
import type { CallSession } from './types'

/** Give a review the same labels as the transcript. No audio, identity vectors,
 * transcript text or guessed names are needed to locate a pending clip. */
export function geniSpeakers(call: Pick<CallSession, 'transcript' | 'confirm'>, now = Date.now()) {
  const confirm = call.confirm
  const pending = confirm && !confirm.closed && confirm.until > now ?
    confirm.voices.filter(v => v.answered === undefined) : []
  const rows = new Map<string, { id: string; label: string; pending: boolean; clip?: string }>()
  for (const line of call.transcript) {
    if (line.speaker !== 'them' || !line.voiceId) continue
    const id = line.voiceId
    if (rows.has(id) && !line.voiceName) continue
    const item = pending.find(p => p.id === id)
    rows.set(id, { id, label: speakerLabel(line), pending: !!item, clip: item?.clip })
  }
  return [...rows.values()]
}
