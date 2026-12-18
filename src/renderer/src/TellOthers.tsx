import { visibleEvents } from '@shared/calendar'
import { asTargets, authorizedSources, chosenSources, meetingSources, sourceCount, sourceIds } from '@shared/meeting-sources'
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
export function MeetingConsent({ onClose, onStart, event, ongoing = false }: {
  onClose: () => void; onStart: (options: StartOptions) => void; event?: string; ongoing?: boolean
}) {
  const { status, view, call } = useGeni()
  const [copied, setCopied] = useState(false)
  const [screen, setScreen] = useState<string>()
  const [advanced, setAdvanced] = useState(false)
  const [selected, select] = useState(event || '')
  const item = view?.events.find(row => row.id === selected)
  const [version, setVersion] = useState(item?.version)
  const [owner] = useState(view?.epoch)
  const available = !!view && status === 'online' && owner === view.epoch
  const [useAI, setAI] = useState(available)
  const enabled = available && (useAI || ongoing)
  const usual = view?.memory?.meetings[selected || 'quick']
  const [override, setReplies] = useState<boolean>()
  const replies = override ?? usual?.replies ?? false
  const choices = view ? visibleEvents(view).filter(e => !e.endedAt && !e.live && !e.cancelled && !e.past) : []
  const expired = !!selected && (!item || item.version !== version || view?.epoch !== owner ||
    (ongoing ? item.call !== call.callKey : !choices.includes(item)))
  const options = item && view ? chosenSources(meetingSources(view,item),item) : []
  const [include, setInclude] = useState(() => ongoing ? [] : asTargets(options))
  const checked = authorizedSources(options,include)
  const start = () => {
    if (expired || ongoing && !enabled) return
    onStart({event:selected || undefined, epoch:enabled ? owner : undefined, replies:enabled && replies,
      screen:enabled ? screen : undefined, selected:enabled ? asTargets(checked) : []})
  }
  const message = (ongoing ? 'Is everyone okay with my AI using this call’s transcript to help me during the meeting?' : askBeforeNotes) +
    (enabled && !ongoing ? ' I’d also like to use my AI for live answers.' : '') +
    (enabled && screen ? ' This includes snapshots of the screen I choose.' : '')
  const title = ongoing ? 'Use Geni for live answers' : 'Before taking notes'
  useEffect(() => { setCopied(false) }, [message])
  return (
    <FormOver label={title} className="meeting-consent g-dialog meeting-permission" onClose={onClose} onSubmit={start}>
      <h2>{title}</h2>
      <p>{ongoing ? 'Ask everyone before sharing this call with Geni.' : 'Ask everyone before Togle starts transcribing.'} You can say this or paste it into the call chat.</p>
      <p className="hint">{message}</p>
      {!ongoing && !!choices.length && <label>Meeting prep<select value={selected} onChange={e => {
        const next = choices.find(row => row.id === e.target.value)
        select(e.target.value)
        setVersion(next?.version)
        setInclude(next?.approved ?? [])
        setReplies(undefined)
        setScreen(undefined)
      }}>
        <option value="">No linked preparation</option>
        {choices.map(e => <option key={e.id} value={e.id}>{e.title}</option>)}
      </select></label>}
      {available ? <>
        {!ongoing && <Toggle title="Use Geni for live answers" checked={enabled} onChange={setAI}
          detail={view.connection.name + ' can use the live transcript. Private replies stay on this computer.'}/>}
        {enabled && <>
          {!!options.length && <details className="meeting-consent-sources">
            <summary>{checked.length ? 'Include '+sourceCount(checked.length) : 'Transcript only · Add sources'}</summary>
            <button type="button" className="link" onClick={() => setInclude(checked.length ? [] : asTargets(options))}>
              {checked.length ? 'Clear all' : 'Select all'}</button>
            <div className="meeting-included">{options.map(s => <label key={s.id}>
              <input type="checkbox" aria-label={'Include '+s.title} checked={checked.includes(s)} onChange={e =>
                setInclude(asTargets(e.target.checked ? [...checked,s] : checked.filter(row => row.id !== s.id)))}/>
              <span>{s.title}<small>{s.detail}</small><small>{s.summary}</small></span>
            </label>)}</div>
          </details>}
          {(sourceIds(item).length > options.length || item?.brief?.stale) &&
            <small role="status">A source changed. Review it before adding it to this call.</small>}
          <details className="meeting-consent-options" open={advanced} onToggle={e => setAdvanced(e.currentTarget.open)}>
            <summary>Screen and reply options{screen && ' · Screen selected'}{replies && ' · Suggestions on'}</summary>
            {advanced && <>
              <ScreenPicker value={screen} usual={usual?.screen} onChange={setScreen} />
              {screen && <small>Screen questions use {view.connection.routes?.vision?.name ?? view.connection.name}.</small>}
              <Toggle title="Suggest reply" detail={(usual?.replies && override === undefined ? 'On for your last two meetings. ' : '') + 'Draft privately after questions using ' + ((screen ? view.connection.routes?.vision : view.connection.routes?.quick)?.name || view.connection.name) + '.'} checked={replies} onChange={setReplies} />
            </>}
          </details>
        </>}
      </> : <p className="hint">Notes only. Connect AI to Geni for live answers.</p>}
      {expired && <p role="alert">This invitation changed. Reopen it to confirm the latest details.</p>}
      <div className="row">
        <button type="button" className="ghost" onClick={() => void navigator.clipboard.writeText(message).then(() => setCopied(true), () => undefined)}>
          {copied ? 'Copied' : 'Copy message'}
        </button>
        <span className="spacer" />
        <button type="button" className="ghost" onClick={onClose}>Cancel</button>
        <button type="submit" className="primary" disabled={expired || ongoing && !enabled}>
          {ongoing ? 'Everyone agreed · Enable Geni' : 'Everyone agreed · Start notes'}</button>
      </div>
    </FormOver>
  )
}
