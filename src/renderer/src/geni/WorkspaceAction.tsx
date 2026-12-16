import { useState } from 'react'
import type { GeniTodo } from '@shared/geni'
import type { GeniPage } from '@shared/geni-client'
import { useGeni } from './desktop'
import { Heading, Links } from './Common'
import { Spaces, SpaceForm } from './Spaces'
import { Memory } from './Memory'
import { GoalEditor } from './Goal'
import { Checks, Models } from './ChatActions'
import { Activity, AnswerTogether, DecisionReview, Decisions, Insight, LatestUpdates, SessionDetail, Sessions } from './Agents'
import { Delegate, Profiles, Report, Usage, WorkerForm, Workers } from './Work'
import { Preferences, SkillForm, Skills } from './Preferences'
import { Calendars, EventForm, MeetingHome, Sources } from './Meetings'
import { Recordings, MeetingSources, LiveHome, FollowUpHome } from './Live'
import { NativeReview } from './Native'

function TodoReview({ change, epoch }: { change: GeniTodo; epoch: string }) {
  const { client, state, view, nav, setOpen } = useGeni()
  const [text, setText] = useState('text' in change ? change.text.replace(/\s+/g, ' ').slice(0, 1000) : '')
  const label = change.action === 'add' ? 'Add to-do' : change.action === 'edit' ? 'Edit to-do' : change.action === 'remove' ?
    'Remove to-do' : change.action === 'done' ? change.done ? 'Mark done' : 'Mark incomplete' : change.task ? 'Link session' : 'Unlink session'
  const current = 'ref' in change ? view!.todos.find(t => t.line === change.ref.line && t.text === change.ref.text) : undefined
  const stale = 'ref' in change && !current || epoch !== view!.epoch
  const apply = async () => {
    if (await client.change({ op: 'todo', change: 'text' in change ? { ...change, text: text.trim() } : change }, epoch)) client.home()
  }
  return <><Heading>{label}</Heading>
    {'ref' in change && <p>{change.ref.text}</p>}
    {change.action === 'link' && change.task && <Links ids={[change.task]} />}
    {'text' in change && <label>To-do<input value={text} maxLength={1000} onChange={e => setText(e.target.value)} /></label>}
    {stale || !view!.connection.tools ? <button onClick={() => { setOpen(false); nav.openTodo() }}>Open To-do</button> :
      <button className={'primary' + (change.action === 'remove' ? ' stop' : '')}
        disabled={state.busy || 'text' in change && !text.trim()} onClick={() => void apply()}>{label}</button>}
  </>
}

function Page({ page }: { page: GeniPage }) {
  const { view, state, status } = useGeni()
  if (!view || state.offline) return <p>Reconnect this desktop to continue.</p>
  const missing = <p className="g-sub">This item is no longer available. Go back to see the latest changes.</p>
  switch (page.page) {
    case 'home': case 'calls': return null
    case 'meeting-list': return state.live ? <LiveHome /> : state.after ? <FollowUpHome /> : <MeetingHome />
    case 'spaces': return <Spaces />
    case 'models': return <Models />
    case 'checks': return view.checks ? <Checks initial={page.frequency} /> : missing
    case 'goal': return status === 'online' ? <GoalEditor initial={page.initial} /> : missing
    case 'space': return view.setup ? <SpaceForm id={page.id} /> : missing
    case 'memory': return <Memory initial={page.initial} edit={page.edit} />
    case 'settings': return <Preferences />
    case 'skills': return <Skills />
    case 'skill': {
      const skill = view.skills.find(s => s.id === page.id)
      return page.id && !skill ? missing : <SkillForm skill={skill} initial={page.name} draft={page.instructions} />
    }
    case 'updates': return status === 'online' ? <LatestUpdates /> : missing
    case 'sessions': return <Sessions />
    case 'pick': return <Sessions action={page.action} ids={page.ids} />
    case 'session': {
      const item = view.sessions.find(s => s.id === page.id)
      return item ? <SessionDetail session={item} /> : missing
    }
    case 'review': {
      const p = page.proposal
      if (p.kind === 'session') return <DecisionReview decision={p.decision} epoch={page.epoch} />
      if (p.kind === 'todo') return <TodoReview change={p.change} epoch={page.epoch} />
      if (p.kind === 'native') return <NativeReview proposal={p} epoch={page.epoch} />
      if (p.kind === 'open') return <Links ids={[p.id]} />
      return missing
    }
    case 'decisions': return <Decisions />
    case 'answers': return <AnswerTogether ids={page.ids} />
    case 'activity': return <Activity />
    case 'insight': {
      const item = view.insights.find(i => i.id === page.id)
      return item ? <Insight item={item} full /> : missing
    }
    case 'usage': return <Usage />
    case 'profiles': return <Profiles focus={page.focus} />
    case 'workers': return <Workers />
    case 'worker': {
      const item = view.workers.find(w => w.id === page.id)
      return item ? <WorkerForm worker={item} /> : missing
    }
    case 'delegate': return <Delegate initial={page.call} edit={page.edit} />
    case 'report': {
      const run = view.runs.find(r => r.id === page.id)
      return run ? <Report run={run} /> : missing
    }
    case 'event': {
      const event = view.events.find(e => e.id === page.id)
      return page.id && !event ? missing : <EventForm initial={page.draft} event={event} />
    }
    case 'sources': {
      const event = view.events.find(e => e.id === page.id)
      return event ? <Sources event={event} /> : missing
    }
    case 'call-sources': return page.call === (state.live ?? state.after) ? <MeetingSources hint={page.hint} /> : missing
    case 'recordings': return <Recordings play={page.play} />
    case 'calendars': return <Calendars />
  }
}

/** A requested action belongs to its normal tab. The conversation stays mounted. */
export function WorkspaceAction({hidden}: {hidden?: boolean}) {
  const {client, state, open} = useGeni()
  const page = client.page
  return <section hidden={hidden} className="workspace-action" aria-label="Task details">
    <button className="link g-back" aria-label="Back" onClick={client.back}>← Back</button>
    {state.stack.slice(1).map((entry, i) => {
      if (entry !== page && !['event','delegate','worker','skill','calendars'].includes(entry.page)) return null
      return <div key={i + '/' + entry.page + ('id' in entry ? entry.id : '')}
        className="g-page" hidden={entry !== page}><Page page={entry} /></div>
    })}
    {!open && (state.error || state.notice) && <p role={state.error ? 'alert' : 'status'}>{state.error || state.notice}</p>}
  </section>
}
