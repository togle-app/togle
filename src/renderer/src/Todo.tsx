import { useTaskFeed } from './ScheduledJobs'
import { taskAge, type TaskRow } from '@shared/task-list'
import { TaskList } from './TaskList'
import { Menu } from './Menu'
import { TaskSources } from './WorkLinks'
import { useGeni } from './geni/desktop'
import { backgroundKeys, linkSource, taskLinks } from '@shared/work'
import { useCallback, useEffect, useRef, useState, type FormEvent, type ReactNode } from 'react'
import { isFresh, needsYou, type TaskView, type ViewRequest } from '@shared/runner'
import { canAllowHere, shownPart } from '@shared/runner-command'
import { projectFolderOf } from '@shared/task-groups'
import type { TodoItem, TodoList } from '@shared/todo'
import { remoteTaskKey } from '@shared/reach'
import type { CallOffer, TodoOffer } from '@shared/call-todo'
import { meetingTitle } from './MeetingsPage'
import { keepAnswer, keptAnswer, TASKS_LISTED, useKeptState } from './kept'
import { AgentLead, agentOf } from './AgentMark'
import { StateMark, type MarkKind } from './StateMark'
import { MeetingTodo } from './MeetingTodo'
import { Icon } from './Icon'
import { useAssignmentDevices } from './AssignmentDevices'

const api = window.togle

// How often the tasks are asked for again: what runs in a terminal of its own sends no message when it changes.
const REFRESH_MS = 4_000

const errorText = (error: unknown): string => (error as Error).message.replace(/^Error invoking remote method '[^']+': (Error: )?/, '')
const baseName = (folder: string): string => folder.replace(/[\\/]+$/, '').split(/[\\/]/).pop() || folder

/** A chip's tone as the mark in it. */
const TONE_MARK: Record<'work' | 'wait' | 'done' | 'fail' | 'gone', MarkKind> = { work: 'working', wait: 'waiting', done: 'done', fail: 'failed', gone: 'stopped' }

/** What the task an item was given to is doing, as a short chip: its agent's mark, then these words. */
function chipOf(task: Pick<TaskView, 'state' | 'fresh' | 'signedOut'> | undefined): { words: string; tone: 'work' | 'wait' | 'done' | 'fail' | 'gone' } {
  if (!task) return { words: 'Task not found', tone: 'gone' }
  switch (task.state) {
    case 'working':
      return { words: 'working', tone: 'work' }
    case 'waiting':
      return { words: 'waiting for you', tone: 'wait' }
    case 'idle':
      return { words: isFresh(task) ? 'idle · new' : 'idle', tone: 'done' }
    case 'failed':
      return { words: task.signedOut ? 'signed out' : 'stopped by an error', tone: 'fail' }
    default:
      return { words: 'stopped', tone: 'gone' }
  }
}

/** The longest command shown whole on a row; a longer one, or one of several lines, opens in Agents. */
const ROW_FITS = 72

/** What a waiting task asks, in a few words for a row: the command (or what signs the agent in) shows as code. */
function asking(request: ViewRequest | undefined, task: TaskView): { says: string; detail: string; code: boolean } {
  if (!request) return { says: task.line || 'is waiting', detail: '', code: false }
  if (request.kind === 'question') return { says: 'asks:', detail: shownPart(request.questions?.[0]?.text ?? 'a question'), code: false }
  if (request.kind === 'edit') return { says: 'wants to change', detail: shownPart((request.files ?? []).join('\n') || 'a file'), code: true }
  return { says: 'wants to run', detail: shownPart(request.command ?? request.raw ?? ''), code: true }
}

// What To-do read last, for when it is opened again (see kept.tsx).
const KEPT_LIST = 'todo.list'
const KEPT_OFFERS = 'todo.offers'
const KEPT_KEYS = 'todo.keys'

/** An item's words as they are compared: a call's to-do ends with a full stop, the same item on the list may not. */
const plain = (text: string): string => text.trim().replace(/\.$/, '').toLocaleLowerCase()

/** The to-do list: what waits for the person at the top, then their own list, kept in a plain text file. */
export function Todo({ onOpenTask, onOpenCall }: { onOpenTask: (key: string) => void; onOpenCall: (id: string) => void }) {
  // Opened again (To-do is home), the list starts from what was read last (see kept.tsx), and is read again behind it.
  const [list, setList] = useState<TodoList | null>(() => keptAnswer<TodoList>(KEPT_LIST) ?? null)
  // What calls left for today: names to confirm, notes that are ready, and the to-dos in them that are the person's.
  const [offers, setOffers] = useState<{ calls: CallOffer[]; items: TodoOffer[] }>(() => keptAnswer<{ calls: CallOffer[]; items: TodoOffer[] }>(KEPT_OFFERS) ?? { calls: [], items: [] })
  const [tasks, setTasks] = useState<TaskView[]>(() => keptAnswer<TaskView[]>(TASKS_LISTED) ?? [])
  const devices = useAssignmentDevices()
  const [keys, setKeys] = useState(() => keptAnswer<string>(KEPT_KEYS) ?? 'F9')
  // What is typed for a new item stays when the window shows another place and the list again.
  const [draft, setDraft] = useKeptState('todo.draft', '')
  const draftNow = useRef(draft)
  draftNow.current = draft
  const [editing, setEditing] = useState<{ line: number; text: string } | null>(null)
  const [error, setError] = useState('')
  const [clearing, setClearing] = useState<TodoItem[] | null>(null)
  const offersRead = useRef(0)

  const refreshList = useCallback(async () => {
    try {
      const found = await api.todoList()
      keepAnswer(KEPT_LIST, found)
      setList(found)
    } catch (caught) {
      setError(errorText(caught))
    }
  }, [])
  // Preserve the last useful list if a CLI is temporarily unavailable.
  const refreshTasks = useCallback(async () => {
    await api.runnerTasks().then(found => {
      const next = Array.isArray(found) ? found : []
      keepAnswer(TASKS_LISTED, next)
      setTasks(next)
    }, () => undefined)
  }, [])

  const refreshOffers = useCallback(async () => {
    const read = ++offersRead.current
    try {
      const found = await api.meetingOffers()
      if (read === offersRead.current && found && Array.isArray(found.calls) && Array.isArray(found.items)) {
        keepAnswer(KEPT_OFFERS, found)
        setOffers(found)
      }
    } catch {
      // Calls are in Meetings; here the offers stay as they were.
    }
  }, [])

  useEffect(() => {
    void refreshList()
    void refreshTasks()
    void refreshOffers()
    const offCalls = api.onCallSessions(() => void refreshOffers())
    const offList = api.onTodoChanged(() => { void refreshList(); void refreshOffers() })
    const offTasks = api.onRunnersChanged(() => void refreshTasks())
    const timer = setInterval(() => void refreshTasks(), REFRESH_MS)
    const again = (): void => {
      void refreshList()
      void refreshTasks()
      void refreshOffers()
    }
    window.addEventListener('focus', again)
    return () => {
      offList()
      offTasks()
      offCalls()
      clearInterval(timer)
      window.removeEventListener('focus', again)
    }
  }, [refreshList, refreshTasks, refreshOffers])

  useEffect(() => {
    void api
      .listHotkeys()
      .then((found) => {
        const dictate = found.find((key) => key.id === 'dictate')
        if (dictate?.ok && dictate.keys) {
          keepAnswer(KEPT_KEYS, dictate.keys)
          setKeys(dictate.keys)
        }
      })
      .catch(() => undefined)
  }, [])

  /** Changes the list, and shows what went wrong in plain words. */
  const change = useCallback(
    async (work: () => Promise<TodoList>): Promise<boolean> => {
      setError('')
      try {
        setList(await work())
        return true
      } catch (caught) {
        setError(errorText(caught))
        void refreshList()
        return false
      }
    },
    [refreshList]
  )
  const answer = useCallback(async (work: () => Promise<unknown>): Promise<void> => {
    setError('')
    try {
      await work()
    } catch (caught) {
      setError(errorText(caught))
    } finally {
      void refreshTasks()
    }
  }, [refreshTasks])

  const [added,setAdded] = useState(0)
  const submitting = useRef(false)
  const add = async (event: FormEvent): Promise<void> => {
    event.preventDefault()
    const text = draft.trim()
    if (!text || submitting.current) return
    submitting.current = true
    try {
      if (await change(() => api.addTodo(text))) {
        if (draftNow.current === draft) setDraft('')
        setAdded(n => n+1)
      }
    } finally { submitting.current = false }
  }
  const saveEdit = async (item: TodoItem): Promise<void> => {
    if (!editing || editing.line !== item.line) return
    const next = editing.text.trim()
    setEditing(null)
    // Clearing an item in its editor also removes it.
    if (!next) await change(() => api.removeTodo({ line: item.line, text: item.text }))
    else if (next !== item.text) await change(() => api.editTodo({ line: item.line, text: item.text }, next))
  }
  // The task box, as for any task: with the item's words, and the item, which the task is then given to.
  const give = (item?: TodoItem): void => {
    setError('')
    api.openTaskBox({ newTask:true, prompt:item?.text ?? draft.trim(), ...(item && { todo:{ line:item.line, text:item.text } }) }).catch((caught) => setError(errorText(caught)))
  }

  const shared = new Map(devices.flatMap(device => device.tasks.map(task => [remoteTaskKey(device.device, task.key), { device, task }] as const)))
  const waiting = tasks.filter(needsYou)
  const items = list?.items ?? []
  const linkedTasks = new Set(items.map(item => item.task))
  const {view,nav} = useGeni()
  const feed = useTaskFeed()
  const selected = nav.work?.page === 'tasks' ? nav.work.workId : undefined
  const background = backgroundKeys(view)
  const unread = tasks.filter(task => !task.background && isFresh(task) && !linkedTasks.has(task.key) && !background.has(task.key))
  const focused = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (!selected) return
    const handle = requestAnimationFrame(() => focused.current?.scrollIntoView({block:'nearest'}))
    return () => cancelAnimationFrame(handle)
  },[nav.work,selected,list?.items.length])
  // A to-do from a call that is already on the list is not offered again.
  const onList = new Set(items.map((item) => plain(item.text)))
  const fromCalls = offers.items.filter((offer) => !onList.has(plain(offer.text)))
  // A call is on the list while it needs you: names to confirm. Its notes wait in Meetings either way.
  const callsToConfirm = offers.calls.filter((call) => call.toConfirm > 0)

  type Attention = { className:string; text:string; line:ReactNode; actions:ReactNode }
  function savedTask(item:TodoItem,attention?:Attention):TaskRow<ReactNode> {
    const task = item.task ? tasks.find((candidate) => candidate.key === item.task) : undefined
    const remote = item.task ? shared.get(item.task) : undefined
    const chip = item.task ? chipOf(task ?? remote?.task) : null
    const isEditing = editing?.line === item.line
    const picked = !!selected && (item.workId === selected || item.task === selected)
    const sources = view && taskLinks(view,item).map(ref => linkSource(view,ref)?.title).join(' ')
    const text = [item.text,task?.title,task?.folder,chip?.words,remote?.device.name,sources,attention?.text].filter(Boolean).join(' ')
    return {id:'saved/'+(item.workId ?? item.line),kind:attention?'waiting':item.done?'resolved':'open',text,content:
      <div ref={picked ? focused : undefined} data-focus={picked} className={`todo-item ${item.done ? 'done' : ''}`}>
        <div className={attention?.className ?? 'todo-row'} role="listitem" data-state={attention && 'waiting'}>
          <button className="todo-box" role="checkbox" aria-checked={item.done} aria-label={`${item.done ? 'Untick' : 'Tick'}: ${item.text}`} onClick={() => void change(() => api.setTodoDone({ line: item.line, text: item.text }, !item.done))} />
          <div className="todo-grow todo-saved-copy">
          {isEditing ? (
            <input
              className="todo-edit"
              aria-label="Change the item"
              autoFocus
              value={editing.text}
              onChange={(event) => setEditing({ line: item.line, text: event.target.value })}
              onBlur={() => void saveEdit(item)}
              onKeyDown={(event) => {
                if (event.key === 'Enter') void saveEdit(item)
                else if (event.key === 'Escape') setEditing(null)
              }}
            />
          ) : (
            <button className="todo-text" title="Change it" onClick={() => setEditing({ line: item.line, text: item.text })}>
              {item.text}
            </button>
          )}
          {item.done && <small>Resolved</small>}
          {attention?.line}
          {!attention && chip && (
            <button className={`todo-chip ${chip.tone}`} title={remote ? `Open the task on ${remote.device.name}` : 'Open the task'}
              disabled={!task && !remote} onClick={() => item.task && onOpenTask(item.task)}>
              {(task || remote) && <StateMark kind={TONE_MARK[chip.tone]} still />}
              {task ? <AgentLead runner={task.runner} name={agentOf(task)} rest={chip.words} /> : remote
                ? `${remote.task.agent} · ${remote.device.online ? chip.words : 'offline'}`
                : item.task?.startsWith('remote:') ? 'Remote task unavailable' : chip.words}
            </button>
          )}
          </div>
          {attention?.actions}
          {!item.done && !item.task && (
            <button className="small task-start" title="Choose a device and agent" onClick={() => give(item)}>
              Start
            </button>
          )}
          <button className="ghost icon-only todo-remove" aria-label={`Remove ${item.text}`} title="Remove from Tasks" onClick={() => void change(() => api.removeTodo({ line: item.line, text: item.text }))}><Icon name="close" size={16} /></button>
        </div>
        <TaskSources item={item}/>
      </div>
    }
  }

  const rows:TaskRow<ReactNode>[] = []
  // A saved item can be the same task as a live decision. Keep both sets
  // of actions on one row and count that request only once.
  const presented = new Set<TodoItem>()
  for (const task of waiting) {
    const request = task.pending[0]
    const {says,detail,code} = asking(request,task)
    // Approval here requires both a safe operation and a completely visible command.
    const fits = !!request && request.kind!=='question' && canAllowHere(request) && !detail.includes('\n') && detail.length <= ROW_FITS
    const question = request?.kind==='question'
    const folder = baseName(projectFolderOf(task.folder))
    const attention:Attention = {
      className:'todo-row need'+(fits?' allows':''),
      text:[task.title,agentOf(task),folder,'Needs input',says,detail].join(' '),
      line:<small className="todo-line">
          <span className="task-needs">Needs input</span> · <AgentLead runner={task.runner} name={agentOf(task)} rest={folder+' · '+says} />
          {detail && (code ? <> <code className={request?.danger?'danger':undefined} title={request?.danger || undefined}>{detail.split('\n')[0]}</code></> : ' '+detail)}
      </small>,
      actions:<>
        <span className="todo-actions">
          {fits ? <>
            <button type="button" className="small" onClick={() => void answer(() => api.answerRunnerTask(task.key,request.id,'allow-once'))}>Allow once</button>
            <button type="button" className="small" onClick={() => void answer(() => api.answerRunnerTask(task.key,request.id,'refuse'))}>Refuse</button>
          </> : <button type="button" className="small" onClick={() => onOpenTask(task.key)}>{question?'Reply':'Open'}</button>}
        </span>
        <span className="task-age" title={new Date(task.updatedAt).toLocaleString()}>{taskAge(task.updatedAt)}</span>
      </>
    }
    const linked = items.find(item => !item.done && item.task===task.key)
    if (linked) {
      presented.add(linked)
      rows.push(savedTask(linked,attention))
    } else {
      rows.push({id:'waiting/'+task.key,kind:'waiting',text:attention.text,content:
        <div className={attention.className} role="listitem" data-state="waiting">
          <StateMark kind="waiting" still />
          <div className="todo-grow"><b>{task.title}</b>{attention.line}</div>
          {attention.actions}
        </div>})
    }
  }
  for (const call of callsToConfirm) {
    const title = meetingTitle(call)
    rows.push({id:'confirm/'+call.id,kind:'waiting',text:title+' Confirm names',content:
      <div className="todo-row" role="listitem">
        <Icon name="calendar" size={16}/>
        <span className="todo-grow">
          <b>{title}</b>
          <small>{[call.notes && 'Notes are ready',call.toConfirm+' '+(call.toConfirm===1?'name':'names')+' to confirm'].filter(Boolean).join(' · ')}</small>
        </span>
        <button type="button" className="small" onClick={() => onOpenCall(call.id)}>Confirm names</button>
      </div>})
  }
  for (const task of unread) rows.push({id:'result/'+task.key,kind:'result',text:task.title+' '+agentOf(task),content:
    <div role="listitem" className="todo-row todo-new-result">
      <StateMark kind="done" still/>
      <span className="todo-grow"><b>{task.title}</b><small><AgentLead runner={task.runner} name={agentOf(task)} rest="idle · new" /></small></span>
      <button type="button" className="small" onClick={() => onOpenTask(task.key)}>Open</button>
      <span className="task-age">{taskAge(task.updatedAt)}</span>
    </div>})
  for (const item of items) if (!presented.has(item)) rows.push(savedTask(item))
  for (const offer of fromCalls) rows.push({
    id:'offer/'+offer.callId+'/'+offer.text,kind:'note',text:offer.text+' '+offer.title,
    content:<MeetingTodo offer={offer} fromTasks onReviewed={next => { setList(next); void refreshOffers() }}/>
  })
  return <div className="todo" aria-label="Tasks">
    <TaskList feed={feed} rows={rows} added={added}
      tools={!!items.length && !clearing && <div className="todo-list-head">
        <button type="button" className="quiet-action" onClick={() => setClearing(items)}>Clear list</button>
      </div>}
      composer={<form className="todo-add" onSubmit={event => void add(event)}>
        <Menu label={<Icon name="plus" size={18}/>} title="Task options" ariaLabel="Task options"
          className="task-add-options" items={[
            {label:'Start with an agent',onSelect:() => give()},
            {label:'Schedule a task',onSelect:() => feed.schedule(draft.trim())}
          ]}/>
        <input aria-label="Add a task" placeholder="Add a task" title={'Hold '+keys+' to dictate'} value={draft} onChange={event => setDraft(event.target.value)} />
        <button type="submit" aria-label="Add task" title="Add task" disabled={!draft.trim()}><Icon name="arrowUp" size={17}/></button>
      </form>}
      notice={<>
        {error && <p className="error" role="alert">{error}</p>}
        {clearing && <div className="todo-row task-confirm" role="group" aria-label="Clear to-do list">
          <span className="todo-grow">Remove {clearing.length} {clearing.length===1?'item':'items'} from your list?</span>
          <button type="button" className="small" onClick={() => setClearing(null)}>Cancel</button>
          <button type="button" className="small" onClick={() => { void change(() => api.clearTodos(clearing)).then(() => setClearing(null)) }}>Remove all</button>
        </div>}
      </>}/>
  </div>
}
