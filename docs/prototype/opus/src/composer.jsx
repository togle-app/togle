import { useState } from 'react'
import { ACCOUNTS } from './data'
import { Agent, Geni, Icon, Mark } from './icons'
import { Btn, Segmented } from './parts'
import { follow, send, unhold, useStore } from './store'

/** Where a draft's claims come from. A session shows its live state. */
export function Facts({ thread, where }) {
  const s = useStore()
  if (!thread.facts?.length) return null
  return (
    <div className="facts">
      <span>Based on</span>
      {thread.facts.map((fact, i) => {
        if (fact.session) {
          const session = s.sessions[fact.session]
          return <button type="button" key={i} onClick={() => follow(where, 'session', session.id)}><Mark kind={session.state} />{session.tests.pass} of {session.tests.total} tests pass</button>
        }
        if (fact.event) return <button type="button" key={i} onClick={() => follow(where, 'calendar', fact.event)}><Icon name="calendar" size={14} />{fact.text}</button>
        if (fact.file) return <button type="button" key={i} onClick={() => follow(where, 'session', 'exports', { tab: 'changes' })}><Icon name="file" size={14} /><code>{fact.file.split('/').at(-1)}</code></button>
        return <span className="fact" key={i}><Icon name={fact.icon} size={14} />{fact.text}</span>
      })}
    </div>
  )
}

export function Composer({ thread, where, compact }) {
  const s = useStore()
  const tested = s.sessions.exports.tests.pass === 48
  const waits = thread.waits && !tested
  const [when, setWhen] = useState(waits ? 'tests' : 'now')
  const how = waits ? when : 'now'
  const base = thread.waits && tested ? thread.drafts.tests : thread.drafts?.[how] ?? thread.drafts?.now
  const [edits, setEdits] = useState({})
  const key = thread.waits && tested ? 'done' : how
  const text = edits[key] ?? base
  if (!base) return null
  return (
    <div className="composer">
      <div className="composer-head">
        <Geni size={18} />
        <b>{thread.nudge ? 'Reminder' : 'Draft'}</b>
        <span className="from">From {ACCOUNTS[thread.account].name}</span>
        {waits && <Segmented small label="When to send" value={how} onChange={setWhen} options={[['tests', 'When the tests pass'], ['now', 'Now']]} />}
      </div>
      <textarea aria-label={`Reply to ${thread.from}`} value={text} rows={compact ? 4 : 6} onChange={e => setEdits({ ...edits, [key]: e.target.value })} />
      <Facts thread={thread} where={where} />
      <div className="actions">
        {how === 'tests'
          ? <Btn kind="primary" data-main icon="clock" onClick={() => send(thread.id, 'tests', text)}>Send when the tests pass</Btn>
          : <Btn kind="primary" data-main icon="send" onClick={() => send(thread.id, 'now', text)}>{thread.nudge ? 'Send reminder' : 'Send'}</Btn>}
        {compact && <Btn kind="quiet push" onClick={() => follow(where, 'inbox', thread.id)}>Open conversation</Btn>}
        {how === 'tests' && !compact && <p className="fine">If a test fails, nothing is sent and Geni asks you.</p>}
      </div>
    </div>
  )
}

/** A reply the person approved, waiting for its condition. */
export function Held({ thread, where }) {
  const s = useStore()
  const words = { tests: 'when the tests pass', review: 'after the 10:00 review', tomorrow: 'tomorrow at 9:00 AM' }[thread.when]
  const session = s.sessions.exports
  return (
    <div className="held">
      <div className="held-head"><Icon name="clock" size={16} /><b>Goes out {words}</b></div>
      <p>{thread.held}</p>
      {thread.when === 'tests' && (
        <button type="button" className="held-live" onClick={() => follow(where, 'session', 'exports')}>
          <Mark kind={session.state} /><Agent id="claude" />{session.tests.pass} of {session.tests.total} tests pass
          <span className="track"><i style={{ width: `${session.tests.pass / session.tests.total * 100}%` }} /></span>
        </button>
      )}
      <div className="actions"><Btn onClick={() => unhold(thread.id)}>Don’t send yet</Btn><p className="fine">If a test fails, Geni asks you first.</p></div>
    </div>
  )
}
