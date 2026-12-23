import { useCallback, useEffect, useLayoutEffect, useRef, useState, type FormEvent, type ReactNode } from 'react'
import { taskIdentity, taskRecords, taskSections, type SessionSource, type TaskRecord, type TaskRow, type TaskStamp } from '@shared/task-list'
import type { TodoItem, TodoList } from '@shared/todo'
import type { CallOffer, TodoOffer } from '@shared/call-todo'
import { linkSource, taskLinks } from '@shared/work'
import { useGeni } from './geni/desktop'
import { keepAnswer, keptAnswer, useKeptState, WaitLine } from './kept'
import { useTaskFeed } from './ScheduledJobs'
import { TaskList, useTaskFilters } from './TaskList'
import { TaskSessionRow } from './TaskSessionRow'
import type { TaskReview } from './TaskReview'
import { meetingTitle } from './MeetingsPage'
import { MeetingTodo } from './MeetingTodo'
import { Menu } from './Menu'
import { Icon } from './Icon'

const api = window.togle
const errorText = (error: unknown): string => (error as Error).message.replace(/^Error invoking remote method '[^']+': (Error: )?/, '')
const KEPT_LIST = 'todo.list'
const KEPT_OFFERS = 'todo.offers'
const KEPT_KEYS = 'todo.keys'

/** An item's words as they are compared: a call's to-do ends with a full stop, the same item on the list may not. */
const plain = (text: string): string => text.trim().replace(/\.$/, '').toLocaleLowerCase()

const narrowWindow = '(max-width: 760px)'
const refFor = ({line,text}:TodoItem) => ({line,text})

export function useChecklist() {
  const [list, setList] = useState<TodoList | null>(() => keptAnswer<TodoList>(KEPT_LIST) ?? null)
  const [error, setError] = useState('')
  const reads = useRef(0)
  const show = useCallback((next:TodoList)=>{
    reads.current++
    keepAnswer(KEPT_LIST,next)
    setList(next)
  },[])
  const refreshList = useCallback(async () => {
    const read = ++reads.current
    try {
      const found = await api.todoList()
      if (read===reads.current) show(found)
      return found
    } catch (caught) {
      if (read===reads.current) setError(errorText(caught))
    }
  }, [show])
  useEffect(()=>{
    const read = () => { void refreshList() }
    read()
    const off = api.onTodoChanged(read)
    window.addEventListener('focus',read)
    return ()=>{ reads.current++; off(); window.removeEventListener('focus',read) }
  },[refreshList])
  return {list,show,error,setError,refreshList}
}

// Keep the checklist and its selection alive when the user opens a terminal.
// An agent has a destination in Tasks only while it has a saved assignment.
export function useTodo({active,now,sources,onOpenCall,checklist,onSelectSession}: {
  checklist:ReturnType<typeof useChecklist>
  active:boolean
  now:number
  sources:(SessionSource & {preview?:()=>void})[]
  onSelectSession(key:string):void
  onOpenCall:(id:string)=>void
}) {
  const {list,show,error,setError,refreshList} = checklist
  // What calls left for today: names to confirm, notes that are ready, and the to-dos in them that are the person's.
  const [offers, setOffers] = useState<{ calls: CallOffer[]; items: TodoOffer[] }>(() => keptAnswer<{ calls: CallOffer[]; items: TodoOffer[] }>(KEPT_OFFERS) ?? { calls: [], items: [] })
  const [keys, setKeys] = useState(() => keptAnswer<string>(KEPT_KEYS) ?? 'F9')
  // What is typed for a new item stays when the window shows another place and the list again.
  const [draft, setDraft] = useKeptState('todo.draft', '')
  const draftNow = useRef(draft)
  draftNow.current = draft
  const [clearing, setClearing] = useState<TodoItem[] | null>(null)
  const offersRead = useRef(0)
  const [busy,setBusy] = useState(false)
  const writing = useRef(false)
  const [message,notify] = useState<{label:string;undo?:()=>void}>()
  const [narrow,setNarrow] = useState(()=>matchMedia(narrowWindow).matches)
  const {view,nav} = useGeni()
  const feed = useTaskFeed()
  const filters = useTaskFilters(feed)
  const [picked,pick] = useKeptState<string | undefined>('todo.selection:'+(feed.context ?? ''),undefined)
  const [reveal,setReveal] = useState<{id:string}>()
  // A request to reveal a row is for the current visit. Returning to the list
  // restores its scroll position even if the selected task has moved.
  useLayoutEffect(()=>{ if (!active) setReveal(undefined) },[active])
  const stamps = useRef(new Map<string,TaskStamp>())
  const items = list?.items ?? []
  const records = taskRecords(stamps.current,items,view?.work?.links,sources,Date.now())
  useLayoutEffect(()=>{ stamps.current = records.stamps })
  const rows = records.rows.map(row=>{
    const related = view && taskLinks(view,row.item).map(ref=>linkSource(view,ref)?.title).join(' ')
    return related ? {...row,text:row.text+' '+related} : row
  })
  const {sections} = taskSections(rows.map(row=>({...row,content:row})),filters.state)
  const visible = sections.flatMap(group=>group.closed ? [] : group.items.map(item=>item.content))
  const current = rows.find(row=>row.id===picked)
  // Do not let a reorder change the task on screen. A narrow screen starts at the list.
  const chosen = active && filters.state.tab==='All' ? current ?? (!narrow ? visible[0] : undefined) : undefined
  useLayoutEffect(()=>{
    const media = matchMedia(narrowWindow)
    const resize = () => setNarrow(media.matches)
    media.addEventListener('change',resize)
    return ()=>media.removeEventListener('change',resize)
  },[])
  useLayoutEffect(()=>{
    if (chosen && !current) pick(chosen.id)
  },[chosen,current,pick])
  function choose(row:TaskRecord) {
    if (row.link && row.link!==current?.link) onSelectSession(row.link)
    pick(row.id)
    setReveal({id:row.id})
  }
  const destination = nav.work?.page==='tasks' ? nav.work : undefined
  const taken = useRef<typeof destination>(undefined)
  useLayoutEffect(()=>{
    if (!active || !destination?.workId || taken.current===destination) return
    const target = rows.find(row=>row.item.workId===destination.workId || row.link===destination.workId)
    if (target) {
      taken.current = destination
      choose(target)
    }
  })
  useEffect(()=>{
    if (!message) return
    const timeout = window.setTimeout(()=>notify(undefined),5000)
    return ()=>window.clearTimeout(timeout)
  },[message])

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

  useEffect(()=>{
    if (!active) return
    const read = () => { void refreshOffers() }
    read()
    const off = api.onCallSessions(read)
    window.addEventListener('focus',read)
    return ()=>{ off(); window.removeEventListener('focus',read) }
  },[active,refreshOffers,list])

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
  async function change(work:()=>Promise<TodoList>) {
    if (writing.current) return
    writing.current = true
    setBusy(true)
    setError('')
    notify(undefined)
    try {
      const next = await work()
      show(next)
      return next
    } catch (caught) {
      setError(errorText(caught))
      void refreshList()
    } finally {
      writing.current = false
      setBusy(false)
    }
  }
  async function add(event:FormEvent) {
    event.preventDefault()
    const words = draft.trim()
    if (!words) return
    const next = await change(()=>api.addTodo(words))
    if (!next) return
    if (draftNow.current===draft) setDraft('')
    filters.dispatch({type:'tab',tab:'All'})
    const created = next.items.at(-1)
    if (created) {
      const row = taskRecords(stamps.current,next.items,view?.work?.links,sources,Date.now()).rows.find(r=>r.item===created)
      if (row) {
        stamps.current.set(row.id,{changed:Date.now(),done:false})
        choose(row)
      }
    }
  }
  async function mark(row:TaskRecord,undo=false) {
    const done = !row.item.done
    if (await change(()=>api.setTodoDone(refFor(row.item),done))) {
      if (!undo) notify({label:done ? 'Task marked as done' : 'Task reopened',
        undo:()=>void mark({...row,item:{...row.item,done}},true)})
    }
  }
  async function edit(row:TaskRecord,title:string) {
    if (title===row.item.text || !title) return
    const next = await change(()=>api.editTodo(refFor(row.item),title))
    const edited = next?.items.find(item=>item.line===row.item.line)
    if (edited) pick(taskIdentity(edited))
  }
  async function remove(row:TaskRecord) {
    if (await change(()=>api.removeTodo(refFor(row.item)))) {
      pick(undefined)
      notify({label:'Task removed'})
    }
  }
  // The task box, as for any task: with the item's words, and the item, which the task is then given to.
  const give = (item?: TodoItem): void => {
    setError('')
    api.openTaskBox({ newTask:true, prompt:item?.text ?? draft.trim(), ...(item && { todo:{ line:item.line, text:item.text } }) }).catch((caught) => setError(errorText(caught)))
  }

  const review:TaskReview | undefined = chosen && {
    row:chosen,rows:visible,choose,now,busy,back:()=>pick(undefined),
    mark:()=>void mark(chosen),edit:title=>void edit(chosen,title),remove:()=>void remove(chosen),
    start:()=>give(chosen.item)
  }
  useEffect(()=>{
    if (!review) return
    const key = (event:KeyboardEvent) => {
      if (!event.ctrlKey || !event.altKey || event.key!=='Enter' || event.repeat || event.isComposing || event.defaultPrevented ||
          document.querySelector('[aria-modal=true]')) return
      event.preventDefault()
      review.mark()
    }
    document.addEventListener('keydown',key,true)
    return ()=>document.removeEventListener('keydown',key,true)
  },[review])

  // A to-do from a call that is already on the list is not offered again.
  const onList = new Set(items.map((item) => plain(item.text)))
  const fromCalls = offers.items.filter((offer) => !onList.has(plain(offer.text)))
  // A call is on the list while it needs you: names to confirm. Its notes wait in Meetings either way.
  const callsToConfirm = offers.calls.filter((call) => call.toConfirm > 0)
  const previews = new Map(sources.map(source=>[source.key,source.preview]))
  const entries:TaskRow<ReactNode>[] = rows.map(row=>({...row,content:
    <TaskSessionRow row={row} selected={chosen===row} now={now} preview={row.link ? previews.get(row.link) : undefined} open={()=>choose(row)}/>}))
  for (const call of callsToConfirm) {
    const title = meetingTitle(call)
    entries.push({id:'confirm/'+call.id,kind:'note',text:title+' Confirm names',content:
      <div className="todo-row" role="listitem">
        <Icon name="calendar" size={16}/>
        <span className="todo-grow">
          <b>{title}</b>
          <small>{[call.notes && 'Notes are ready',call.toConfirm+' '+(call.toConfirm===1?'name':'names')+' to confirm'].filter(Boolean).join(' · ')}</small>
        </span>
        <button type="button" className="small" onClick={() => onOpenCall(call.id)}>Confirm names</button>
      </div>})
  }
  for (const offer of fromCalls) entries.push({
    id:'offer/'+offer.callId+'/'+offer.text,kind:'note',text:offer.text+' '+offer.title,
    content:<MeetingTodo offer={offer} fromTasks onReviewed={next => { show(next); void refreshOffers() }}/>
  })
  const sidebar = <div className="todo tw-list" aria-label="Tasks">
    <WaitLine waiting={!list && !error} label="Reading tasks"/>
    <TaskList feed={feed} rows={entries} filters={filters} reveal={reveal}
      composer={<form className="todo-add tw-add" onSubmit={event => void add(event)}>
        <Menu label={<Icon name="plus" size={18}/>} title="Task options" ariaLabel="Task options"
          className="task-add-options" items={[
            {label:'Start with an agent',onSelect:() => give()},
            {label:'Schedule a task',onSelect:() => feed.schedule(draft.trim())},
            ...(items.length ? [{label:'Clear list',onSelect:()=>setClearing(items)}] : [])
          ]}/>
        <input aria-label="Add a task" placeholder="Add a task" title={'Hold '+keys+' to dictate'} value={draft} onChange={event => setDraft(event.target.value)} />
        <button type="submit" aria-label="Add task" title="Add task" hidden={!draft.trim()} disabled={!draft.trim()||busy}><Icon name="arrowUp" size={17}/></button>
      </form>}
      notice={<>
        {clearing && <div className="todo-row task-confirm" role="group" aria-label="Clear to-do list">
          <span className="todo-grow">Remove {clearing.length} {clearing.length===1?'item':'items'} from your list?</span>
          <button type="button" className="small" onClick={() => setClearing(null)}>Cancel</button>
          <button type="button" className="small" onClick={() => { void change(() => api.clearTodos(clearing)).then(() => setClearing(null)) }}>Remove all</button>
        </div>}
      </>}/>
  </div>
  const notice = active && (error ? <div role="alert" className="tw-toast">{error}<button type="button" onClick={()=>setError('')}>Dismiss</button></div> :
    message && <div role="status" className="tw-toast">{message.label}{message.undo &&
      <button type="button" onClick={message.undo}>Undo</button>}</div>)
  return {review,rows,choose,sidebar,notice,refreshList,tab:filters.state.tab,back:()=>pick(undefined)}
}
