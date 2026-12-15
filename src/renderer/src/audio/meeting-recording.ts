import type { TogleApi } from '@shared/api'
import type { CallCapture } from './capture'

export type ClipRecorder = { stop(): Promise<void> }

/** Serialize blob reads as well as writes. Opus chunks are a single WebM
 * stream. The last dataavailable event precedes stop and must be saved first. */
export async function recordClip(call: string, session: CallCapture, api: Pick<TogleApi, 'meetingMedia'>,
  onEnded: (error?: unknown) => void): Promise<ClipRecorder> {
  const mimeType = 'audio/webm;codecs=opus'
  if (!globalThis.MediaRecorder?.isTypeSupported(mimeType)) throw new Error('Audio recording is unavailable on this device.')
  const { recording: id } = await api.meetingMedia({ op: 'record', call, consent: true })
  if (!id) throw new Error('Couldn’t start recording.')
  try {
    const recorder = new MediaRecorder(session.recordStream(), { mimeType, audioBitsPerSecond: 64_000 })
    let writing = Promise.resolve()
    let failed: unknown
    let saved!: () => void
    const settled = new Promise<void>(resolve => { saved = resolve })
    function stop() {
      if (recorder.state !== 'inactive') recorder.stop()
      return settled
    }
    recorder.ondataavailable = event => {
      if (!event.data.size || failed) return
      writing = writing.then(async () => {
        if (failed) return
        const data = new Uint8Array(await event.data.arrayBuffer())
        await api.meetingMedia({ op: 'append', id: id!, data })
      }).catch(error => { failed = error; void stop() })
    }
    recorder.onerror = () => { failed = new Error('Audio capture stopped. Check the saved recording.'); void stop() }
    recorder.onstop = async () => {
      session.releaseRecording()
      try {
        await writing
        await api.meetingMedia({ op: 'stop', id })
      } catch (error) { failed = error }
      finally { saved(); onEnded(failed) }
    }
    recorder.start(2000)
    return { stop }
  } catch (error) {
    session.releaseRecording()
    await api.meetingMedia({ op: 'stop', id }).catch(() => {})
    throw error
  }
}
