import {canWrite as canEditHere} from './model.js'
import React,{useId,useLayoutEffect,useRef,useState} from 'react'
import {MessageActivity} from './message-activity'
import {I,ToolMark,useDesk} from './ui'
import {fullPath} from './projects.js'
import {isAI} from './model.js'
import {adjustRefs,choicesFor,filterChoices,planPrompt,writePrompt,mailProblem} from './terminal-talk.js'
import {teamDestination} from './team-entry.js'
import {assignmentMode,workLabel} from './delegation.js'
import {ContinueSession} from './session-continue'
import {resumeOffer} from './session-recovery.js'

const groups=[['all','All'],['agent','Agents'],['folder','Folders'],['profile','Profiles']]
const describe=r=>r.kind==='agent'?r.computer+' · '+r.label+' · '+r.subtitle+' · '+r.tool+' · '+r.relation:
 r.kind==='folder'?r.computer+' · '+r.subtitle:r.computer+' · '+r.label+' · '+r.tool
const kindName={agent:'Agent',profile:'Profile',folder:'Folder'}
const slot=(value,end)=>{
 const match=value.slice(0,end).match(/(?:^|[\s(])%([^\s%]*)$/u)
 return match&&{start:end-match[1].length-1,end,query:match[1]}
}

export function TerminalPrompt({x,pane,write,box,draftKey,text,keyboard,activate,active,resetHistory,recalling}){
 const {s,change,device,show}=useDesk()
 const [search,find]=useState(null),[kind,group]=useState('all'),[index,select]=useState(0)
 const [issue,warn]=useState(''),[moved,move]=useState(false)
 const before=useRef(),restore=useRef(text?.length||undefined),popup=useRef(),token=useId()
 const ai=isAI(pane.type)
 const resume=resumeOffer(s,device,x)
 const h=x.frozen&&s.tasks.find(t=>t.agent===x.id)?.handoff
 const draftOnly=ai&&device==='desk'&&h?.original===x.id&&!h.receipt&&canEditHere(s,x.host,device)
 const refs=recalling?[]:s.promptRefs?.[draftKey]||[]
 const plan=refs.length&&write?planPrompt(s,device,x,text,refs):null
 const open=!!(ai&&write&&active&&search&&text.slice(search.start,search.end)==='%'+search.query)
 const options=open?choicesFor(s,device,x,true):[]
 const filtered=open?filterChoices(options,search.query,kind).filter(r=>!plan?.folder||r.kind!=='profile'||
  r.host===plan.folder.host&&r.account===plan.folder.account):[]
 const rows=filtered.filter(r=>!r.blocked)
 const disabled=filtered.filter(r=>r.blocked&&(search.query||kind!=='all'))
 const selected=Math.min(index,Math.max(0,rows.length-1))
 const current=rows[selected]
 const deliberate=moved||!!(current&&search?.query.length>1&&/\p{L}/u.test(search.query)&&
  current.name.toLowerCase().split(/[\s_-]/).some(w=>w.startsWith(search.query.toLowerCase())))
 const plain=ai&&write&&[...text.matchAll(/#[^\s#]+\\[^\s#]+/g)].some(m=>!refs.some(r=>r.start===m.index))
 function pick(row){
  if(!row||row.blocked||row.offline&&row.kind!=='agent'||!open)return
  const {start,end}=search
  const suffix=text.slice(end)
  const fragment=row.token+(!suffix||/^[^\s.,:;!?)}\]]/.test(suffix)?' ':'')
  const value=text.slice(0,start)+fragment+suffix
  const keep=adjustRefs(text,value,refs,[start,end])
  keep.push({start,token:row.token,identity:row.identity})
  // Replace just the search fragment inside the browser's native edit
  // history when available. The controlled value below is the fallback.
  const el=box.current
  el.focus()
  el.setSelectionRange(start,end)
  document.execCommand?.('insertText',false,fragment)
  restore.current=start+fragment.length
  change(d=>writePrompt(d,draftKey,value,keep.sort((a,b)=>a.start-b.start)))
  find(null);warn('');resetHistory()
  box.current.focus()
 }
 useLayoutEffect(()=>{
  const el=box.current
  if(!el||!ai)return
  el.style.height='auto'
  el.style.height=Math.min(134,el.scrollHeight)+'px'
  if(restore.current!=null){
   el.setSelectionRange(restore.current,restore.current)
   restore.current=null
  }
 },[text,ai])
 useLayoutEffect(()=>{
  if(!open)return
  const el=popup.current?.querySelector('[aria-selected=true]')
  if(el)el.scrollIntoView({block:'nearest'})
 },[selected,open,kind,search?.query])
 const remember=e=>{
  before.current=[e.currentTarget.selectionStart,e.currentTarget.selectionEnd]
 }
 function edit(e){
  const el=e.target,value=el.value
  const keep=ai?adjustRefs(text,value,refs,before.current):[]
  before.current=null
  change(d=>{
   if(draftOnly){
    const hold=d.tasks.find(t=>t.agent===x.id)?.handoff
    if(!hold||hold.rev!==h.rev||hold.receipt||hold.finished||!canEditHere(d,x.host,device))return false
    if(hold.schedule){hold.schedule=false;hold.rev++}
   }
   writePrompt(d,draftKey,value,keep)
  })
  warn('');resetHistory()
  const next=ai&&slot(value,el.selectionStart)
  if(!search||search.start!==next?.start)group('all')
  find(next);select(0);move(false)
 }
 function keys(e){
  if(e.nativeEvent.isComposing||!write)return
  before.current=null
  const modified=e.ctrlKey||e.metaKey||e.altKey||e.shiftKey
  if(open&&!modified&&(e.key==='Tab'||e.key==='Enter')&&!current&&disabled.length&&search.query.length>1){
   e.preventDefault();e.stopPropagation();warn(disabled[0].blocked);return
  }
  if(open&&!modified&&(['ArrowDown','ArrowUp','Escape'].includes(e.key)||e.key==='Tab'&&current||e.key==='Enter'&&deliberate&&current)){
   e.preventDefault();e.stopPropagation()
   if(e.key==='Escape'){find(null);return}
   if(['Enter','Tab'].includes(e.key)){if(current?.offline&&current.kind!=='agent')warn(current.computer+' is offline. Reconnect or choose a different agent.');else if(current)pick(current);return}
   move(true)
   if(rows.length)select((selected+(e.key==='ArrowUp'?-1:1)+rows.length)%rows.length)
   return
  }
  if(e.key.startsWith('Arrow')||['End','Home'].includes(e.key))find(null)
  if(e.key.length===1||['Backspace','Delete','Enter'].includes(e.key))remember(e)
  if(e.key==='Enter'&&e.shiftKey&&ai)return
  if((e.key==='ArrowUp'||e.key==='ArrowDown')&&(text.includes('\n')||modified||e.target.selectionStart!==e.target.selectionEnd))return
  if(e.key==='Enter'){find(null);warn('')}
  if(e.key==='Enter'&&plan?.error){e.preventDefault();return}
  if(e.key==='Enter'&&!modified&&ai&&!refs.length&&!recalling&&active&&device==='desk'){
   const team=s.rooms?.find(r=>r.id===s.teamScope?.[x.id]&&r.reply===x.id)
   const dest=team&&teamDestination(s,device,text,x.account)
   if(team&&dest&&(dest.target===team.name||dest.plain)){
    e.preventDefault()
    show('roomSetup',{...dest,account:x.account,draftKey})
    return
   }
  }
  keyboard(e,message=>warn(message))
 }
 const common={'aria-label':pane.type+' input',autoComplete:'off',autoCorrect:'off',autoCapitalize:'off',
  spellCheck:false,ref:box,readOnly:!write&&!draftOnly,value:text,onKeyDown:keys,onChange:edit,onPaste:remember,onCut:remember,
  onFocus:()=>{if(!active)activate()},onClick:()=>find(null),onBlur:()=>find(null),
  placeholder:write?ai?'Ask '+pane.type+' or type % to mention…':'Type help for commands':'View only'}
 const error=plan?.error||issue
 const work=ai&&s.rooms?.flatMap(r=>r.posts.filter(p=>p.assignment&&p.to===x.id&&!r.paused&&
  r.pending?.jobs?.some(j=>j.id===p.id&&j.state==='running')))[0]?.assignment
 const mention=()=>{
  const el=box.current,from=el.selectionStart,end=el.selectionEnd
  const prefix=(from&&!/\s/.test(text[from-1])?' ':'')+'%'
  const value=text.slice(0,from)+prefix+text.slice(end)
  const pos=from+prefix.length
  restore.current=pos
  change(d=>writePrompt(d,draftKey,value,adjustRefs(text,value,refs,[from,end])))
  el.focus()
  resetHistory();group('all');select(0);move(false);find(slot(value,pos));warn('')
 }
 return <div className="terminal-entry">
  {open&&<div className="agent-picker" onMouseDown={e=>e.preventDefault()}>
   <div className="picker-bar">
    {groups.map(([key,title])=><button key={key} tabIndex={-1} aria-pressed={kind===key}
      onClick={()=>{group(key);move(false);select(0)}}>{title}</button>)}
   </div>
   <div id={token} role="listbox" aria-label="Terminal suggestions" className="picker-items scroller" ref={popup}>
    {rows.map((r,i)=><button role="option" id={token+'-'+i} key={r.identity} aria-label={kindName[r.kind]+' '+r.name+' on '+r.computer}
      aria-description={[describe(r),r.hint].filter(Boolean).join(' · ')} aria-selected={selected===i} disabled={r.offline&&r.kind!=='agent'} onClick={()=>pick(r)} tabIndex={-1}>
     <span className="picker-icon">{r.tool?<ToolMark name={r.tool} s={17}/>:<I n="folder" s={17}/>}</span>
     <span className="grow"><b className="ellipsis">{r.name}</b><small className="ellipsis">{r.offline?'Offline · ':''}{describe(r)}</small>{r.hint&&!r.offline&&<small className="profile-hint">{r.hint}</small>}</span>
     {(kind==='all'||r.busy||r.reason)&&<small className="picker-kind">{r.offline?'Offline':r.busy?'Busy':r.reason||kindName[r.kind]}</small>}
    </button>)}
    {disabled.map(r=><button key={r.identity} disabled role="option" aria-selected="false"
      aria-label={kindName[r.kind]+' '+r.name+' on '+r.computer} aria-description={r.blocked}>
     <span className="picker-icon"><ToolMark name={r.tool} s={17}/></span>
     <span className="grow"><b className="ellipsis">{r.name}</b><small className="ellipsis">{describe(r)}</small>
      <small>{r.blocked}</small></span>
    </button>)}
    {!rows.length&&!disabled.length&&<div className="picker-empty">{mailProblem(s,x)||'No matches. Try another name or press Esc to keep typing.'}</div>}
   </div>
   <div className="picker-help"><span className="ellipsis">{current?.token||'Search connected computers'}</span><span>{current?'↑ ↓  '+(deliberate?'Enter':'Tab')+' to insert':'Esc to close'}</span></div>
  </div>}
  {x.closed?(!resume?.first&&<div className="stopped-session">
   <div className="grow"><strong>Session stopped{resume?.count?' · '+resume.count+' waiting':''}</strong>
    {resume?.problem&&<small>{resume.problem}</small>}
    {text.trim()&&<small>Your draft is saved.</small>}
   </div>
   <ContinueSession x={x}/>
  </div>):<div className="prompt">
   <span title={fullPath(x.host,pane.cwd)}>{ai?'›':x.host==='pc'?'PS '+(pane.cwd.split(/[\\/]/).filter(Boolean).at(-1)||'\\')+'>':'$'}</span>
   {ai?<textarea {...common} rows={1} aria-autocomplete="list" aria-controls={open?token:undefined}
     aria-activedescendant={open&&current?token+'-'+selected:undefined}/>:<input {...common}/>}
   {ai&&write&&<button className="term-mention" title="Mention an agent, folder or profile" aria-label="Mention with %" onMouseDown={e=>e.preventDefault()} onClick={mention}>%</button>}
  </div>}
  {work&&<div role="status" className="term-effect">{workLabel(work,assignmentMode(s,work))}</div>}
  {write&&error&&<div role="alert" className="term-issue">{error}</div>}
  {write&&plan&&!plan.error&&<div className="term-effect" role="status">
   {plan.agents.length>0&&<span><I n="message" s={13}/>To {plan.agents.map(r=>r.name+' · '+r.label+' · '+r.computer+(r.offline?' · Sends when online':r.hint?' · '+r.hint:'')).join(', ')}</span>}
   {plan.profile&&<span>{plan.profile.tool} · {plan.profile.label}{plan.profile.hint?' · '+plan.profile.hint:''}</span>}
   {plan.folder&&<span><I n="folder" s={13}/>{plan.profile?'Start '+plan.profile.name+' in ':'Folder · '}{plan.folder.name+' · '+plan.folder.computer}</span>}
  </div>}
  {plain&&!error&&<small className="plain-mention">Plain text. Use % to select this exact agent.</small>}
  <div className="terminal-receipts">
  {ai&&<MessageActivity x={x} editing={!!text.trim()}/>}
  </div>
 </div>
}
