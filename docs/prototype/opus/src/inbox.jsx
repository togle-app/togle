import { FYI_MORE, GROUPS, PEOPLE, plural } from './data'
import { Agent, Icon, Mark } from './icons'
import { Account, Avatar, Btn, Segmented } from './parts'
import { Composer, Held } from './composer'
import { ask } from './geni'
import { follow, inGroup, moveThread, openView, put, useStore } from './store'

const VIA = { email: 'Email', slack: 'Slack', github: 'GitHub', jira: 'Jira' }

export function ThreadRow({ thread, current, onOpen }) {
  return (
    <li>
      <button type="button" className="thread-row" aria-current={current || undefined} onClick={onOpen}>
        <Avatar name={thread.from} via={thread.via} account={thread.account} />
        <span><span className="thread-top"><b>{thread.from}</b><small>{thread.at}</small></span>
          <span className="thread-subject">{thread.subject}</span>
          <span className="thread-gist">{thread.gist}</span></span>
        {thread.group === 'you' && thread.due && <span className="due">{thread.due.replace('by', 'Answer by')}</span>}
      </button>
    </li>
  )
}
export function ThreadGroups({ current, onOpen }) {
  const s = useStore()
  return GROUPS.map(group => {
    const list = inGroup(s, group.id)
    const quiet = group.id === 'fyi'
    const total = quiet ? list.length + (s.filter === 'all' ? FYI_MORE : 0) : list.length
    if (!total) return group.id === 'you' ? <section key={group.id} className="thread-group"><h2>{group.name}</h2><p className="none">Nobody is waiting for you.</p></section> : null
    return (
      <section key={group.id} className="thread-group">
        {quiet
          ? <h2><button type="button" aria-expanded={s.fyi} onClick={() => put({ fyi: !s.fyi })}>{group.name}<small>{total}</small><Icon name={s.fyi ? 'down' : 'chevron'} size={14} /></button></h2>
          : <h2>{group.name}<small>{total}</small></h2>}
        {(!quiet || s.fyi) && <ul>{list.map(t => <ThreadRow key={t.id} thread={t} current={current === t.id} onOpen={() => onOpen(t.id)} />)}</ul>}
        {quiet && s.fyi && s.filter === 'all' && <p className="none">And {FYI_MORE} more newsletters and alerts.</p>}
      </section>
    )
  })
}

export function Thread({ thread, where }) {
  const s = useStore()
  return (
    <article className="thread">
      <header>
        <h1>{thread.subject}</h1>
        <p><Account id={thread.account} /><i>·</i>{thread.from}, {VIA[thread.via]}{thread.also.length > 0 && <><i>·</i>also on {thread.also.map((a, i) => <span key={a.name} className="also">{i > 0 && ' and '}<Icon name={a.via} size={13} />{a.name}</span>)}</>}</p>
      </header>
      <div className="messages">
        {thread.messages.map((m, i) => (
          <div className="message" key={i} data-mine={m.from.startsWith('You') || undefined} data-note={m.note || undefined}>
            <p className="message-by"><b>{m.from}</b><span>{m.at}{m.via && m.via !== thread.via ? `, ${VIA[m.via]}` : ''}</span></p>
            <p>{m.text}</p>
          </div>
        ))}
      </div>
      {thread.status && !thread.sent && (
        <div className="working-on"><Mark kind="working" /><p>{thread.status}</p><Btn onClick={() => follow(where, 'session', thread.session)}><Agent id="claude" />Watch</Btn></div>
      )}
      {thread.when ? <Held thread={thread} where={where} /> : thread.drafts && !thread.sent ? <Composer key={thread.id} thread={thread} where={where} /> : null}
      {thread.sent && <p className="good"><Icon name="check" size={15} />Sent from {thread.account === 'work' ? 'Work' : 'Personal'}.</p>}
      <div className="thread-foot">
        {thread.group === 'you' && <Btn kind="quiet" onClick={() => moveThread(thread.id, 'fyi')}>Doesn’t need me</Btn>}
        {thread.group === 'fyi' && <Btn onClick={() => moveThread(thread.id, 'you')}>This needs me</Btn>}
        {PEOPLE[thread.from] && <Btn kind="quiet" icon="calendar" onClick={() => ask(`Find 30 min with ${thread.from}`, where)}>Find a time with {thread.from}</Btn>}
      </div>
    </article>
  )
}

export function Inbox() {
  const s = useStore()
  const thread = s.threads[s.thread]
  const mine = Object.values(s.threads).filter(t => t.group === 'you').length
  return (
    <div className="inbox">
      <div className="inbox-list">
        <header>
          <h1>Inbox</h1>
          <p className="lead">{mine ? `${plural(mine, 'person is', 'people are')} waiting for you.` : 'Nobody is waiting for you.'} Checked at 9:00 AM.</p>
          <Segmented small label="Accounts" value={s.filter} onChange={filter => put({ filter })} options={[['all', 'All'], ['work', <Account key="w" id="work" />], ['personal', <Account key="p" id="personal" />]]} />
        </header>
        <ThreadGroups current={s.thread} onOpen={id => openView('inbox', id)} />
      </div>
      {thread && <Thread thread={thread} where="desktop" />}
    </div>
  )
}
