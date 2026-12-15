import { geniSpeakers } from '@shared/geni-speakers'
import { operationTitle, type GeniOperation, type GeniFields } from '@shared/geni-operations'
import type { ReviewPlan } from './desktop-actions'

type Controls = Pick<typeof window.togle, 'rememberedVoices' | 'currentCall' | 'callSession' | 'renameVoice' |
  'mergeVoices' | 'forgetVoice' | 'renameCallSpeaker' | 'mergeCallSpeakers' | 'confirmAnswer' | 'confirmSound' | 'confirmFinish'>

function current<T>(value: T | undefined | null | false): T {
  if (!value) throw new Error('The speaker or meeting changed. Check the names in Meetings.')
  return value
}

/** Rebuild the human-readable review at approval. No sample leaves this desktop. */
export async function speakerReview(api: Controls, op: GeniOperation, f: GeniFields, meeting: string,
  play: (data: Float32Array) => void): Promise<ReviewPlan> {
  const field = (key: string) => String(f[key] ?? '')
  const id = field('callId')
  const name = field('name').replace(/[\r\n\[\]<>]/g, '').trim().slice(0, 60)
  const title = operationTitle(op)
  const inspect = async () => {
    const identity = field('identity')
    const person = identity && current((await api.rememberedVoices()).find(v => v.id === identity))
    if (op === 'voice.forget') {
      const remembered = current(person || undefined)
      return { detail: 'Forget the voice profile for ' + remembered.name + '? Previously named transcripts stay as they are.',
        fingerprint: remembered.updatedAt, danger: true, commit: () => api.forgetVoice(remembered.id) }
    }
    const live = op === 'voice.rename' || op === 'voice.merge'
    const call = live ? await api.currentCall() : undefined
    const saved = live ? undefined : await api.callSession(id)
    if (live) current(meeting && call?.key === id && id === meeting && call.session?.status === 'live')
    else current(saved && saved.status !== 'live' && saved.id === id)
    const rows = geniSpeakers(current(call ?? saved))
    const speaker = (key: string) => current(rows.find(row => row.id === field(key)))
    const detail = (saved?.title || call?.session?.meeting?.title || 'Current meeting') + '\n'
    if (op === 'voice.merge' || op === 'speaker.merge') {
      const from = speaker('from')
      const into = speaker('into')
      current(from !== into)
      return { detail: detail + 'Merge ' + from.label + ' into ' + into.label + ' in this meeting?', danger: true,
        commit: () => live ? api.mergeVoices(from.id, into.id) : api.mergeCallSpeakers(id, from.id, into.id) }
    }
    if (op === 'speaker.finish') {
      const waiting = rows.filter(r => r.pending)
      current(waiting.length)
      return { detail: detail + 'Skip the remaining names and delete the confirmation clips for ' +
        waiting.map(r => r.label).join(', ') + '?', fingerprint: waiting, danger: true, commit: () => api.confirmFinish(id) }
    }
    if (op === 'speaker.sample') {
      const row = current(rows.find(r => r.clip && r.clip === field('clip')))
      return { detail: detail + 'Play the confirmation clip for ' + row.label + ' on this computer.', commit: async () => {
        const pcm = await api.confirmSound(id, row.clip!)
        play(current(pcm))
      } }
    }
    const who = speaker(op === 'speaker.rename' ? 'speaker' : 'voice')
    if (op === 'speaker.confirm') {
      current(who.pending)
      return { detail: detail + (name ? 'Confirm ' + who.label + ' as ' + name + '.' : 'Skip ' + who.label + ' and discard this confirmation clip.'),
        commit: () => api.confirmAnswer(id, who.id, name || null) }
    }
    current(name)
    return { detail: detail + who.label + ' → ' + (person ? person.name + ' (remembered voice)' : name),
      commit: () => live ? api.renameVoice(who.id, name, identity || undefined) : api.renameCallSpeaker(id, who.id, name) }
  }
  const review = await inspect()
  return { title, detail: review.detail, label: title, danger: 'danger' in review && review.danger, refreshed: true,
    run: async () => {
      const latest = await inspect()
      current(JSON.stringify(review) === JSON.stringify(latest))
      return latest.commit()
    } }
}
