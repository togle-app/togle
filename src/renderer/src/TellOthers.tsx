import { ScreenPicker } from './geni/Live'
import { Toggle } from './geni/Common'
import { useGeni, type StartOptions } from './geni/desktop'
import { useEffect, useState } from 'react'
import { tellOthersLine } from '@shared/meeting'
import { FormOver } from './Rows'

// How long Copy says "Copied".
const COPIED_MS = 1500

/**
 * During a call, until the person says they did: the line to tell the others that the call is being written down.
 * The notes record whether it was ticked. The line says what is done with the sound: it stays on this computer.
 */
export function TellOthers({ onTold }: { onTold: () => void }) {
  const line = tellOthersLine()
  const [copied, setCopied] = useState(false)
  return (
    <div className="tell-others" role="group" aria-label="Tell the others" title={line}>
      <strong>Tell the others</strong>
      <q className="tell-line">{line}</q>
      <span className="tell-actions">
        <label className="tell-tick"><input type="checkbox" onChange={(event) => { if (event.target.checked) onTold() }} />I told them</label>
        <button
          className="primary small"
          onClick={() => void navigator.clipboard.writeText(line).then(() => {
            setCopied(true)
            setTimeout(() => setCopied(false), COPIED_MS)
          }, () => undefined)}
        >
          {copied ? 'Copied' : 'Copy the line'}
        </button>
      </span>
    </div>
  )
}

const askBeforeNotes = 'Is everyone okay with Togle transcribing this call? The audio stays on my computer. The transcript may go to my connected AI service to prepare the notes.'

/** The person asks the other participants before Togle opens either audio input. */
export function MeetingConsent({ onClose, onStart, event }: { onClose: () => void; onStart: (options: StartOptions) => void; event?: string }) {
  const { status, view } = useGeni()
  const [copied, setCopied] = useState(false)
  const [screen, setScreen] = useState<string>()
  const [selected, select] = useState(event || '')
  const usual = view?.memory?.meetings[selected || 'quick']
  const [override, setReplies] = useState<boolean>()
  const replies = override ?? usual?.replies ?? false
  const available = status === 'online'
  const choices = view?.events.filter(e => !e.endedAt || e.id === event) || []
  const start = () => onStart({ event: selected || undefined, replies: available && replies, screen: available ? screen : undefined })
  const message = askBeforeNotes +
    (available && (replies || screen) ? ' I’d also like my AI to help during the call using the transcript' + (screen ? ' and snapshots of the screen I choose.' : '.') : '')
  useEffect(() => { setCopied(false) }, [message])
  return (
    <FormOver label="Before taking notes" className="meeting-consent g-dialog" onClose={onClose} onSubmit={start}>
      <h2>Before taking notes</h2>
      <p>Ask everyone before Togle starts transcribing. You can say this or paste it into the call chat.</p>
      <p className="hint">{message}</p>
      {available && <>
        {!!choices.length && <label>Meeting prep<select value={selected} onChange={e => { select(e.target.value); setReplies(undefined); setScreen(undefined) }}>
          <option value="">No linked preparation</option>
          {choices.map(e => <option key={e.id} value={e.id}>{e.title}</option>)}
        </select></label>}
        <ScreenPicker value={screen} usual={usual?.screen} onChange={setScreen} />
        {screen && <small>Screen questions use {view?.connection.routes?.vision?.name ?? view?.connection.name}.</small>}
        <Toggle title="Suggest reply" detail={(usual?.replies && override === undefined ? 'On for your last two meetings. ' : '') + 'Draft privately after questions using ' + ((screen ? view?.connection.routes?.vision : view?.connection.routes?.quick)?.name || view?.connection.name) + '.'} checked={replies} onChange={setReplies} />
      </>}
      <div className="row">
        <button type="button" className="ghost" onClick={() => void navigator.clipboard.writeText(message).then(() => setCopied(true), () => undefined)}>
          {copied ? 'Copied' : 'Copy message'}
        </button>
        <span className="spacer" />
        <button type="button" className="ghost" onClick={onClose}>Cancel</button>
        <button type="submit" className="primary">Everyone agreed · Start notes</button>
      </div>
    </FormOver>
  )
}
