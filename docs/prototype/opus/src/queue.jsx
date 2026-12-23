// One item that needs a person. The desktop list and the phone show the same parts.
import { useState } from 'react'
import { APPROVALS, NOW, ago, plural } from './data'
import { Agent, Icon, Mark, agentName } from './icons'
import { Account, Avatar, Btn, Diff } from './parts'
import { answer, follow, useStore } from './store'
import { Composer } from './composer'

/** Title, place and urgency for a row. */
export function describe(item, s) {
  if (item.kind === 'approval') {
    const session = s.sessions[item.session]
    const ask = APPROVALS[item.id]
    return {
      title: ask.title, icon: <Mark kind="waiting" />, risk: ask.risk,
      place: <>{s.devices[session.device].name}<i>·</i>{session.title}</>,
      when: `Stopped ${ago(NOW - session.stopped)} ago`, quick: !ask.risk && { label: 'Allow', run: () => answer(item.id, 'allow') }
    }
  }
  if (item.kind === 'review') {
    const session = s.sessions[item.session]
    const tests = session.tests
    return {
      title: `“${session.title}” is ready to review`, icon: <Mark kind="review" />,
      place: <>{s.devices[session.device].name}<i>·</i>{tests ? `${tests.pass} of ${tests.total} tests pass` : session.line}</>,
      when: session.ended === NOW ? 'Finished now' : `Finished ${ago(NOW - session.ended)} ago`
    }
  }
  if (item.kind === 'overlap') return {
    title: 'Release sync overlaps Volunteer planning', icon: <span className="qicon"><Icon name="calendar" size={16} /></span>,
    place: <>Leo moved it to 6:00 PM<i>·</i>Work and Personal</>, when: 'Today, 6 PM'
  }
  const thread = s.threads[item.thread]
  return {
    title: `${thread.from}: ${thread.subject}`, icon: <Avatar name={thread.from} via={thread.via} account={thread.account} />,
    place: <><Account id={thread.account} /><i>·</i>{thread.gist}</>, when: thread.due ? `Answer ${thread.due}` : thread.at
  }
}

export function QueueBody({ item, where }) {
  const s = useStore()
  if (item.kind === 'approval') return <Approval item={item} s={s} where={where} />
  if (item.kind === 'review') return <Review item={item} s={s} where={where} />
  if (item.kind === 'overlap') return <Overlap item={item} where={where} />
  const thread = s.threads[item.thread]
  return (
    <div className="qbody">
      <blockquote>{thread.messages.map((m, i) => <p key={i}>{m.text}</p>)}</blockquote>
      <Composer key={thread.id + (thread.nudge ? 'n' : '')} thread={thread} where={where} compact />
    </div>
  )
}

function Approval({ item, s, where }) {
  const ask = APPROVALS[item.id]
  const session = s.sessions[item.session]
  const [sure, setSure] = useState(false)
  const choices = sure ? [] : ask.choices
  return (
    <div className="qbody">
      <pre className="command"><span>$</span> {ask.command}</pre>
      <p className={ask.risk ? 'means risk' : 'means'}>{ask.risk && <Icon name="warning" size={16} />}<span>{ask.means}</span></p>
      {ask.commits && (
        <ul className="commits" aria-label="Commits this deletes">
          {ask.commits.map(([hash, text, who]) => <li key={hash}><code>{hash}</code><span>{text}</span><small>{who}</small></li>)}
        </ul>
      )}
      {sure ? (
        <div className="sure" role="alertdialog" aria-label="Confirm">
          <span>This can’t be undone from Togle.</span>
          <Btn onClick={() => setSure(false)}>Go back</Btn>
          <Btn kind="danger solid" onClick={() => answer(item.id, 'allow')}>{ask.choices.find(c => c.sure).sure}</Btn>
        </div>
      ) : (
        <div className="actions">
          {choices.map(c => <Btn key={c.id} kind={c.main ? 'primary' : c.danger ? 'danger' : ''} title={c.hint} data-main={c.main || undefined} onClick={() => c.sure ? setSure(true) : answer(item.id, c.id)}>{c.label}</Btn>)}
          <Btn kind="quiet push" onClick={() => follow(where, 'session', session.id)}><Agent id={session.agent} />Open {agentName(session.agent)}</Btn>
        </div>
      )}
    </div>
  )
}

function Review({ item, s, where }) {
  const session = s.sessions[item.session]
  const add = session.diff.reduce((n, f) => n + f.add, 0)
  const cut = session.diff.reduce((n, f) => n + f.cut, 0)
  return (
    <div className="qbody">
      <p className="means"><span>{session.log.findLast(row => row[0] === 'say')[1]}</span></p>
      <div className="peek">
        <div className="peek-head"><code>{session.diff[0].file}</code><small>{plural(session.diff.length, 'file')}, <b className="add">+{add}</b> <b className="cut">−{cut}</b></small></div>
        <Diff lines={session.diff[0].lines.slice(0, 4)} />
      </div>
      <div className="actions">
        <Btn kind="primary" data-main onClick={() => follow(where, 'session', session.id, { tab: 'changes' })}>Review the changes</Btn>
        <Btn onClick={() => answer(item.id, 'merge')}>Merge</Btn>
        <Btn kind="quiet push" onClick={() => follow(where, 'session', session.id)}><Agent id={session.agent} />Open {agentName(session.agent)}</Btn>
      </div>
    </div>
  )
}

function Overlap({ item, where }) {
  return (
    <div className="qbody">
      <div className="clash" aria-hidden="true">
        {['4 PM', '5 PM', '6 PM'].map((t, i) => <span key={t} style={{ left: `${i / 3 * 100}%` }}>{t}</span>)}
        <i className="ghost" style={{ left: `${.5 / 3 * 100}%`, width: `${.5 / 3 * 100}%` }}>4:30</i>
        <i data-account="work" style={{ left: `${2 / 3 * 100}%`, width: `${.5 / 3 * 100}%` }}>Release sync</i>
        <i data-account="personal" style={{ left: `${2 / 3 * 100}%`, width: `${.42 / 3 * 100}%`, top: 56 }}>Volunteer planning</i>
      </div>
      <p className="means"><span>You, Leo and Nina are all free at 4:30 PM. Leo sees that you’re busy at 6, without the reason.</span></p>
      <div className="actions">
        <Btn kind="primary" data-main onClick={() => answer(item.id, 'ask')}>Ask Leo for 4:30 PM</Btn>
        <Btn onClick={() => answer(item.id, 'keep')}>Keep both</Btn>
        <Btn kind="quiet push" icon="calendar" onClick={() => follow(where, 'calendar', 'release-sync')}>Open calendar</Btn>
      </div>
    </div>
  )
}
