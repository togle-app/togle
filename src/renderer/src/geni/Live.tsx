import { useEffect, useRef, useState } from 'react'
import { CallAgentsRow } from '../CallAgents'
import { assistantName } from '@shared/geni-presence'
import { geniDate, geniError, geniTarget, geniTaskName, type GeniSession } from '@shared/geni'
import type { MeetingClip, MeetingPicture, MeetingScreen } from '@shared/geni-media'
import { Icon } from '../Icon'
import { MeetingConsent } from '../TellOthers'
import { FormOver } from '../Rows'
import { Copy, Heading, Links, Section, Toggle, ToolButton } from './Common'
import { SourcesSheet } from '../MeetingSources'
import { meetingSources, authorizedSources } from '@shared/meeting-sources'
import { useGeni } from './desktop'

const api = window.togle

export function ScreenPicker({ value, onChange, usual, capture = false }: {
  value?: string; onChange(id?: string): void; usual?: string; capture?: boolean
}) {
  const [screens, setScreens] = useState<MeetingScreen[]>()
  const [error, setError] = useState('')
  const [version, reload] = useState(0)
  useEffect(() => {
    let ignore = false
    setError('')
    void api.meetingMedia({ op: 'screens', preview: true }).then(data => {
      if (!ignore) setScreens(data.screens || [])
    }, error => { if (!ignore) setError(geniError(error)) })
    return () => { ignore = true }
  }, [version])
  return <section className="g-screen-options" aria-label="Choose a screen">
    <div className="g-line">
      <b>{capture ? 'Capture from' : 'Screen for Geni'}</b>
      <ToolButton icon="refresh" title="Refresh screens" onClick={() => reload(v => v + 1)} />
    </div>
    <div className="g-screens">
      {!capture && <button type="button" aria-pressed={!value} onClick={() => onChange()}>
        <span><Icon name="eyeOff" size={20} /></span><b>No screen</b>
      </button>}
      {screens?.map(display => <button type="button" key={display.id} aria-pressed={value === display.id}
        title={display.name + ' · ' + display.width + ' × ' + display.height} onClick={() => onChange(display.id)}>
        <span>{display.preview ? <img src={display.preview} alt="" /> : <Icon name="monitor" size={20} />}</span>
        <b>{display.name}{usual === display.id ? ' · Usual' : ''}</b>
      </button>)}
      {!screens && !error && <small>Finding displays…</small>}
    </div>
    {error && <small role="alert">{error}</small>}
    {screens && !!value && !screens.some(d => d.id === value) && <small role="alert">That screen is disconnected. Select another screen.</small>}
    {!capture && <small>{value ? 'Your connected AI will see a snapshot when you ask for help or Geni suggests a reply. Close private windows on this display.' :
      'No screen is shared. You can still review and attach individual screenshots.'}</small>}
  </section>
}

function ScreenDialog({ capture }: { capture: boolean }) {
  const { monitor, capture: take, setScreen, setDialog } = useGeni()
  const [selection, select] = useState(monitor?.id)
  const title = capture ? 'Take a screenshot' : 'Screen access'
  const close = () => setDialog(undefined)
  const submit = () => {
    if (capture) void take(true, selection)
    else { void setScreen(selection); close() }
  }
  return <FormOver label={title} className="g-dialog" onClose={close} onSubmit={submit}>
    <h2>{title}</h2>
    <ScreenPicker value={selection} onChange={select} capture={capture} />
    {capture && <small>Review the picture before sending. Select a screen above for a full screenshot.</small>}
    <div className="g-actions">
      <button type="button" className="ghost" onClick={close}>Cancel</button>
      {capture && <button type="button" disabled={!selection} onClick={() => void take(false, selection)}>Full screen</button>}
      <button className="primary" type="submit">{capture ? 'Select area' : selection ? 'Use screen' : 'Keep screen off'}</button>
    </div>
  </FormOver>
}

function PictureDialog({ picture }: { picture: MeetingPicture }) {
  const { view, call, attach, discard, client, status, setProblem } = useGeni()
  const [toAgent, setAgent] = useState(false)
  const [session, choose] = useState<GeniSession>()
  const [text, setText] = useState('')
  const [busy, setBusy] = useState(false)
  const sessions = (view?.sessions ?? []).filter(s => s.files && s.online)
  const current = sessions.find(s => s.id === session?.id)
  const changed = !!session && current?.version !== session.version
  const submit = async () => {
    if (busy || status !== 'online' || !view) return
    if (!toAgent) return attach()
    if (!session || changed || !view.connection.tools) return
    setBusy(true)
    try {
      const result = await api.meetingMedia({ op: 'send', call: call.callKey, picture: picture.id,
        target: geniTarget(session), text: text.trim(), epoch: view.epoch })
      setProblem(result.message || 'Screenshot sent.')
      client.tell(result.message)
    } catch (error) { setProblem(geniError(error)) }
    finally { discard() }
  }
  return <FormOver label="Review screenshot" busy={busy} className="g-dialog" onClose={discard} onSubmit={() => void submit()}>
    <Heading action={<ToolButton icon="close" title="Discard screenshot" onClick={discard} disabled={busy} />}>Review screenshot</Heading>
    <img className="g-picture" alt={'Screenshot from ' + picture.screen} src={picture.preview} />
    <div className="g-segments">
      <button type="button" disabled={busy} aria-pressed={!toAgent} onClick={() => setAgent(false)}>Meeting chat</button>
      <button type="button" disabled={busy} aria-pressed={toAgent} onClick={() => setAgent(true)}>Agent session</button>
    </div>
    {toAgent ? <>
      {sessions.length && view?.connection.tools ? <>
        <label>Send to<select disabled={busy} value={current?.id ?? ''} onChange={e => choose(sessions.find(s => s.id === e.target.value))}>
          <option value="">Choose a session</option>
          {sessions.map(s => <option value={s.id} key={s.id}>{geniTaskName(s)} · {s.title}</option>)}
        </select></label>
        <label>Message (optional)<textarea disabled={busy} rows={2} maxLength={4000} value={text} onChange={e => setText(e.target.value)} /></label>
        {changed && <button type="button" onClick={() => choose(current)}>Session changed · Review again</button>}
      </> : <p>No available session can receive a picture.</p>}
    </> : <p>Attach to your next question. Geni receives the picture when you send it.</p>}
    <div className="g-actions"><button type="button" disabled={busy} onClick={discard}>Discard</button>
      <button className="primary" type="submit" disabled={busy || status !== 'online' || toAgent && (!session || changed || !view?.connection.tools)}>
        {toAgent ? busy ? 'Sending…' : 'Send screenshot' : 'Attach to question'}</button>
    </div>
  </FormOver>
}

export function MeetingDialogs() {
  const { call, dialog, setDialog, picture } = useGeni()
  if (!call.listening) return null
  const close = () => setDialog(undefined)
  if (dialog === 'record') return <FormOver label="Record audio" className="g-dialog" onClose={close}
    onSubmit={() => { close(); void call.beginClip() }}>
    <h2>Record audio</h2>
    <p>Ask everyone for permission to save audio, including the call and your microphone when active.
      Togle stores the recording on this computer. Stopping a recording keeps your notes going.</p>
    <div className="g-actions">
      <button type="button" onClick={close}>Cancel</button>
      <button type="submit" className="primary"><Icon name="record" />Everyone agreed · Record</button>
    </div>
  </FormOver>
  if (dialog === 'monitor' || dialog === 'capture') return <ScreenDialog capture={dialog === 'capture'} key={dialog} />
  if (dialog === 'picture' && picture) return <PictureDialog picture={picture} />
  return null
}

function Recording({ clip, removed, autoplay, visible }: { clip: MeetingClip; removed(): void; autoplay: boolean; visible: boolean }) {
  const { view } = useGeni()
  const [url, setUrl] = useState('')
  const [error, setError] = useState('')
  const [loading, setLoading] = useState(false)
  const [deleting, setDelete] = useState(false)
  const [listen, setListen] = useState(autoplay && visible)
  useEffect(() => { if (!visible) setListen(false) }, [visible])
  useEffect(() => {
    if (!listen) { setUrl(''); return }
    let source = ''
    let closed = false
    setError('')
    setLoading(true)
    void api.meetingMedia({ op: 'audio', id: clip.id }).then(({ audio }) => {
      if (closed) return
      if (!audio) throw new Error('The recording is no longer available.')
      source = URL.createObjectURL(new Blob([new Uint8Array(audio)], { type: 'audio/webm' }))
      setUrl(source)
    }).catch(error => { if (!closed) { setError(geniError(error)); setListen(false) } })
      .finally(() => { if (!closed) setLoading(false) })
    return () => { closed = true; if (source) URL.revokeObjectURL(source) }
  }, [clip.id, listen])
  const seconds = Math.ceil(clip.duration / 1000)
  return <div className="g-clip">
    <div className="g-line">
      <ToolButton icon={listen ? 'close' : 'play'} title={listen ? 'Close player' : 'Play recording'} onClick={() => setListen(!listen)} disabled={loading} />
      <span className="g-grow"><b>{clip.title}</b><small>{geniDate(clip.at, view?.zone)} · {Math.floor(seconds / 60)}:{String(seconds % 60).padStart(2, '0')}</small></span>
      <ToolButton icon="trash" title="Remove recording" disabled={loading} onClick={() => setDelete(true)} />
    </div>
    {!!url && <audio autoPlay controls src={url} controlsList="nodownload" onError={() => setError('Couldn’t play this recording.')} />}
    {error && <small role="alert">{error}</small>}
    {deleting && <div className="g-actions">
      <button onClick={() => setDelete(false)}>Keep</button>
      <button className="g-danger" disabled={loading} onClick={() => {
        setLoading(true)
        void api.meetingMedia({ op: 'delete', id: clip.id }).then(removed, e => { setError(geniError(e)); setLoading(false) })
      }}>Delete recording</button>
    </div>}
  </div>
}

export function Recordings({ id, play }: { id?: string; play?: string }) {
  const { call, client, nav } = useGeni()
  const [clips, setClips] = useState<MeetingClip[]>()
  const [error, setError] = useState('')
  useEffect(() => {
    let ignore = false
    void api.meetingMedia({ op: 'clips', call: id }).then(result => {
      if (ignore) return
      const rows = result.clips || []
      setClips(play ? rows.filter(row => row.id === play) : rows)
      setError(play && !rows.some(row => row.id === play) ? 'This recording is no longer available.' : '')
    }, error => { if (!ignore) setError(geniError(error)) })
    return () => { ignore = true }
  }, [id, play, call.clipsRevision])
  if (id && !clips?.length && !error) return null
  return <div className="g-recordings">
    {id ? <b>Recordings</b> : <Heading>Recordings</Heading>}
    {error ? <small role="alert">{error}</small> : !clips ? <p>Loading…</p> : !clips.length ?
      <p className="g-sub">No recordings yet. Choose Record audio during a meeting after everyone agrees.</p> :
      clips.map(clip => <Recording key={clip.id} clip={clip} autoplay={clip.id === play} visible={id ? nav.inMeetings : client.page.page === 'recordings'}
        removed={() => { setClips(old => old?.filter(c => c.id !== clip.id)); call.clipsChanged() }} />)}
  </div>
}

export function AfterMeeting({ id }: { id: string }) {
  const { view, summary, status, state, open, show, client } = useGeni()
  const reviewing = open && state.mode === 'meeting' && state.after === id
  const changes = summary?.call === id ? summary.changes : []
  const event = view?.events.find(e => e.call === id)
  return <div className="g-after">
    {!reviewing && status === 'online' && !state.live && <div className="g-actions">
      <button className="small" onClick={() => { client.followUp(id, event?.id); show() }}>
        <Icon name="sparkle" size={14} />Follow up with {assistantName(view)}</button>
      {!!changes.length && <small>{changes.length === 1 ? '1 session changed' : changes.length + ' sessions changed'} during this call</small>}
    </div>}
    {(!open || client.page.page !== 'recordings') && <Recordings id={id} />}
  </div>
}

function useSelectedSessions() {
  const { view, state, client } = useGeni()
  const available = meetingSources(view!,view!.events.find(e => e.id === state.event))
  const selected = authorizedSources(available, client.callSources() ?? [])
  return { selected, hasSources: !!selected.length }
}

export function MeetingSources({ hint = '' }: { hint?: string }) {
  const { state, view, client } = useGeni()
  return <SourcesSheet row={view?.events.find(e => e.id === state.event)} initialSearch={hint} live
    done={client.back} close={client.back} />
}

function SelectedSessions() {
  const { client, state, view } = useGeni()
  const { selected } = useSelectedSessions()
  const ids = selected.filter(s => s.kind === 'coding').map(s => s.id)
  const call = state.live ?? state.after!
  return <Section title={'Context for ' + assistantName(view)} detail={
    <button className="link" onClick={() => client.push({ page: 'call-sources', call })}>
      {selected.length ? 'Edit selection' : 'Add sources'}</button>}>
    {selected.length ? <>{!!ids.length && <Links ids={ids} />}
      {selected.filter(s => s.kind !== 'coding').map(s => <small key={s.id}>{s.title}</small>)}</> :
      <p className="g-sub">Only this meeting and its transcript.</p>}
    {ids.length > 0 && view!.connection.tools &&
      <button className="link" onClick={() => client.messageSession(ids)}>Message an agent</button>}
  </Section>
}

export function FollowUpHome() {
  const { view, summary, state, client, endedTitle, nav, setOpen, call } = useGeni()
  const temporary = call.temporary && call.temporary.id === state.after
  const event = view!.events.find(e => e.id === state.event)
  const changes = summary && summary.call === state.after ? summary.changes : undefined
  const { hasSources } = useSelectedSessions()
  return <>
    <button className="g-back link" onClick={() => client.meeting()}><Icon name="back" />All meetings</button>
    <div className="g-line"><span className="g-chip">Ended</span><b className="g-grow">{event?.title || endedTitle || 'Meeting follow-up'}</b></div>
    <p className="g-sub">{temporary ? 'This transcript is available until your next meeting.' : 'Use the saved notes and the end of the transcript to plan next steps.'} You review every message before it goes to an agent.</p>
    <div className="g-actions">
      <button onClick={() => { nav.openCall(state.after!); if (window.innerWidth < 1100) setOpen(false) }}>{temporary ? 'View transcript' : 'View notes'}</button>
      {event && <button onClick={() => client.meeting(event.id)}>Open prep</button>}
    </div>
    {changes && changes.length > 0 && <Section title={changes.length === 1 ? '1 session changed during the call' : changes.length + ' sessions changed during the call'}>
      <Links ids={changes.map(s => s.id)} />
    </Section>}
    <SelectedSessions />
    <div className="g-actions">
      <button className="primary" disabled={!!state.pending} onClick={() => void client.ask('List agreed next steps and owners. Propose a to-do for each concrete action I own.')}>Find next steps</button>
      {hasSources && <button disabled={!!state.pending} onClick={() => void client.run('/compare')}>Check for gaps</button>}
      <button disabled={!!state.pending} onClick={() => void client.run('/recap')}>Recap</button>
    </div>
  </>
}
export function SuggestedReply() {
  const { suggesting, reply, dismissReply, editReply, next } = useGeni()
  if (!reply) return suggesting ? <div className="g-suggesting" role="status">Drafting a private reply…</div> : null
  return <section className="g-reply" aria-label="Private reply suggestion">
    <div className="g-line"><b>Suggested reply</b><small title={reply.model}>Private{reply.model && ' · ' + reply.model}</small>
      <ToolButton icon="close" title="Dismiss suggestion" onClick={dismissReply} /></div>
    <small role="status" title={reply.question}>{reply.question}</small>
    <textarea rows={3} aria-label="Private reply" value={reply.text} onChange={e => editReply(e.target.value)} />
    <div className="g-actions"><Copy value={reply.text} label="Copy reply" />
      {next && <button onClick={dismissReply}>Next suggestion</button>}
      {suggesting && <small>Drafting…</small>}
    </div>
  </section>
}

export function CallAudioControl() {
  const { call } = useGeni()
  const system = call.inputs.them.state
  return <button className="small" onClick={call.toggleSystemAudio} disabled={system === 'unavailable'} title="Control the sound of the call in notes and recordings">
    {system === 'paused' ? 'Resume call audio' : 'Pause call audio'}
  </button>
}

export function LiveTools() {
  const { status, call, setDialog, monitor, problem, setProblem, auto, setReplies, open, setOpen, client, state, view, enableLive, show } = useGeni()
  const [consent, confirm] = useState(false)
  const linked = view?.events.find(e => e.call === call.callKey)
  const [now, setNow] = useState(Date.now)
  const recording = call.recordingSince > 0
  useEffect(() => {
    if (!recording) return
    setNow(Date.now())
    const clock = setInterval(() => setNow(Date.now()), 1000)
    return () => clearInterval(clock)
  }, [recording])
  const seconds = Math.max(0, Math.floor((now - call.recordingSince) / 1000))
  const enabled = status === 'online' && !!state.live && state.live === call.callKey
  const panel = open && state.mode === 'meeting' && client.page.page === 'home' && enabled
  const [more, setMore] = useState(false)
  const [sharing, setSharing] = useState(false)
  const options = useRef<HTMLDivElement>(null)
  const toggle = useRef<HTMLButtonElement>(null)
  useEffect(() => { setSharing(false); setMore(false) }, [enabled])
  useEffect(() => {
    if (!more) return
    const dismiss = (event: Event) => {
      if (!options.current?.contains(event.target as Node)) setMore(false)
    }
    document.addEventListener('pointerdown', dismiss)
    document.addEventListener('focusin', dismiss)
    return () => {
      document.removeEventListener('pointerdown', dismiss)
      document.removeEventListener('focusin', dismiss)
    }
  }, [more])
  const record = <button aria-pressed={recording} aria-label={recording ? 'Stop recording' : 'Record audio'}
    disabled={call.savingClip} className="g-record" onClick={() => recording ? void call.endClip() : setDialog('record')}>
    <Icon name={recording ? 'stop' : 'record'} size={14} />{call.savingClip ? 'Working…' :
      recording ? 'Stop · ' + Math.floor(seconds / 60) + ':' + String(seconds % 60).padStart(2, '0') : 'Record audio'}
  </button>
  return <>
    <div className="g-live-tools" role="group" aria-label="Meeting controls">
      {enabled ? <button className="g-live-toggle" aria-expanded={panel} onClick={() => {
        if (!panel) client.mode('meeting')
        setOpen(!panel)
      }}><Icon name="sparkle" size={14}/>Geni live</button> : <>
        <small>{view?.paused ? 'Geni is paused' : 'Taking notes · Geni live is off'}</small>
        {status === 'online' ? <button onClick={() => confirm(true)}>Enable Geni live</button> :
          <button onClick={() => show()}>{view?.paused ? 'Open Geni' : 'Set up Geni'}</button>}
      </>}
      {(recording || call.savingClip) && record}
      {enabled && monitor && <button aria-pressed="true" onClick={() => setDialog('monitor')}
        title={'Screen visible to Geni on request · ' + monitor.name}>
        <Icon name="monitor" size={14} /><span>{monitor.name}</span></button>}
      {sharing && !enabled && <button onClick={() => setSharing(false)}>Close sharing</button>}
      <div className="g-live-options" ref={options} onKeyDown={event => {
        if (event.key !== 'Escape' || !more) return
        event.preventDefault()
        setMore(false)
        toggle.current?.focus()
      }}>
        <button ref={toggle} aria-label="More meeting controls" title="More meeting controls" aria-expanded={more}
          onClick={() => setMore(!more)}><Icon name="more" size={16}/></button>
        {more && <div className="g-live-menu" role="group" aria-label="Additional meeting controls"
          onClick={e => { if ((e.target as Element).closest('button')) setMore(false) }}>
          {!recording && !call.savingClip && record}
          {enabled ? <>
            <button onClick={() => setDialog('monitor')}><Icon name="monitor" size={14}/>{monitor ? 'Change screen' : 'Choose screen'}</button>
            <button onClick={() => setDialog('capture')}><Icon name="camera" size={14}/>Screenshot</button>
            <button aria-pressed={auto} onClick={() => setReplies(!auto)}
              title="Automatically draft a private response to questions on this call">
              <Icon name="sparkle" size={14}/>Suggest reply{auto && <Icon name="check" size={14}/>}</button>
          </> : call.callKey && <button onClick={() => setSharing(!sharing)}>
            <Icon name="agents" size={14}/>{sharing ? 'Close sharing' : 'Share transcript with agents'}</button>}
        </div>}
      </div>
    </div>
    {!enabled && sharing && call.callKey && <CallAgentsRow call={call.callKey} live />}
    {consent && !enabled && <MeetingConsent ongoing event={linked?.id} onClose={() => confirm(false)}
      onStart={plan => {confirm(false);void enableLive(plan)}}/>}
    {!!problem && <div className="g-note g-line" role="status">{problem}<ToolButton icon="close" title="Dismiss message" onClick={() => setProblem('')} /></div>}
    {enabled && auto && !panel && <SuggestedReply />}
  </>
}

export function LiveHome() {
  const { hasSources } = useSelectedSessions()
  const { view, state, client, nav, brief, auto, reply, suggesting, setReplies, status, monitor, setDialog } = useGeni()
  const event = view!.events.find(e => e.id === state.event)
  return <>
    <div className="g-line"><span className="g-chip" data-tone="ok">Live</span>
      <b className="g-grow">{event?.title || 'Meeting help'}</b>
      {!nav.viewingLive && <button className="link" onClick={nav.showLive}>Return to call</button>}</div>
    {monitor && !nav.viewingLive && <button className="g-back link" onClick={() => setDialog('monitor')}><Icon name="monitor" />Using {monitor.name} on request</button>}
    {!nav.viewingLive && <Toggle title="Suggest reply" checked={auto} onChange={setReplies} disabled={status !== 'online'} />}
    {auto && !reply && !suggesting && <small>Geni will suggest a private reply after the next question.</small>}
    {brief && <details className="g-detail"><summary>Meeting brief</summary><p className="g-body">{brief}</p></details>}
    <SelectedSessions />
    <div className="g-actions">
      {!auto && <button onClick={() => void client.run('/reply')}>Draft a reply</button>}
      <button onClick={() => void client.run('/recap')}>Catch up</button>
      {hasSources && <button onClick={() => void client.run('/compare')}>Compare work</button>}
    </div>
  </>
}
