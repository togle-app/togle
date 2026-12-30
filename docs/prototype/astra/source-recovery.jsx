import React,{useState,useEffect,useRef} from 'react'
import {accounts} from './model'
import {inspect,roles,iconFor} from './mcp'
import {sourceStatus} from './check-status.js'
import {sourceOwner,signInSource} from './source-recovery.js'
import {useDesk,Btn,I,Modal,ToolMark} from './ui'
import {replacementChoices,replaceMailbox,accountTerminal,recoveryTarget,sameTerminal,terminalEvents,inspectTerminal,linkedMailbox,mailboxChoices,chooseMailbox,retrySource,changedConnection,previewSetup,setupPending} from './source-recovery.js'

const title=(account,kind)=>accounts[account].name+' · '+roles[kind]
const hint=r=>r.appOnly?'Choose which Gmail account to read.':r.issue==='expired'?'Check the sign-in for this profile.':
 r.issue==='missing'?'Check whether this profile has access to the tool.':'The last check failed. Previous results are still available.'
function useRetry(target){
 const {change,device,notify}=useDesk()
 const [error,setError]=useState('')
 function retry(){
  const result=change(d=>retrySource(d,device,target))
  setError(result.error||'')
  if(result.ok)notify(title(target.account,target.kind)+' · Check passed')
  return !!result.ok
 }
 return {retry,error,clearError:()=>setError('')}
}

function MailboxPicker({target:t,onChoose,heading=true}){
 const {s,device,change}=useDesk()
 const [problem,setProblem]=useState('')
 const choices=mailboxChoices(s,device,t)
 const selected=linkedMailbox(s,device,t)
 function pick(id){
  const result=change(d=>chooseMailbox(d,device,t,id))
  if(result.error)return setProblem(result.error)
  setProblem('')
  onChoose?.()
 }
 return <div className="mailbox-picker" role="group" aria-label="Choose Gmail mailbox">
  {heading&&<strong>Which Gmail account should {accounts[t.account].name} use?</strong>}
  {choices.map(l=><button key={l.id} onClick={()=>pick(l.id)} aria-pressed={l.address===selected}>
   <I n="mail" s={17}/><span className="grow">{l.address}</span><I n={l.address===selected?'check':'right'} s={15}/>
  </button>)}
  <small>Togle checks only the mailbox you choose. Codex saves check history in this profile. It may include email text.</small>
  {problem&&<div role="alert">{problem}</div>}
 </div>
}

export function AccountTerminalButton({account,kind,quiet=false}){
 const {s,device,show,dialog}=useDesk()
 const t=accountTerminal(s,device,account,kind)
 if(!t||t.host!=='pc')return null
 return <Btn kind={quiet?'quiet':'text'} icon="terminal" label="Open terminal" onClick={()=>show('sourceTerminal',{target:t,previous:dialog})}>{!quiet&&'Open terminal'}</Btn>
}

// The warning, empty state, agent and status dialog use the same target.
// No default profile or account is substituted, even in All accounts.
export function SourceNotice({account,kind,compact=false,center=false,stale=false,answer=false}){
 const {s,device,show,dialog}=useDesk()
 const r=inspect(s,account,kind)
 const t=recoveryTarget(s,device,account,kind)
 const {retry,error,clearError}=useRetry(t)
 const [choosing,choose]=useState(false)
 const [details,setDetails]=useState(false)
 if(!r.id||r.issue==='denied'||r.ready&&!stale&&!t)return null
 const pc=t?.host==='pc'
 const name=title(account,kind)
 const host=s.devices[s.bindings[account]?.[kind]?.host]?.name
 const selected=pc&&linkedMailbox(s,device,t)
 const last=sourceStatus(s,device,account,kind)
 const when=last?.count==null?'Never checked successfully':'Last successful read · '+last.updated
 const pick=pc&&t.appOnly&&!selected
 const chooseLink=()=>{choose(false);clearError()}
 const message=r.issue==='offline'?(host||'Computer')+' is offline.':
  device==='phone'?'Check this connection on the owning computer.':
  !t?'Review the account and profile in Connected tools.':selected?'Retry to check '+selected+'.':hint(t)
 function review(){
  if(r.issue==='offline')return show('settings',{tab:'devices',host:s.bindings[account][kind].host})
  if(device==='phone'||!t)return show('settings',{tab:'accounts'})
  show('agentRoute',{account,kind})
 }
 return <section className={'source-alert'+(center?' is-center':compact?' is-row':'')} aria-label={name+' connection'}>
  <div className="source-notice-heading"><I n={center||t?.appOnly?iconFor(kind):'alert'} s={center?22:15}/><strong>{name}{answer&&r.issue&&!t?.appOnly?' · Unavailable':''}</strong></div>
  {center&&<h2>{pick?'Choose your Gmail account':selected?'Confirm your mailbox':r.issue==='offline'?'Computer offline':roles[kind]+' unavailable'}</h2>}
  {center&&pick?<MailboxPicker target={t} heading={false} onChoose={chooseLink}/>:
   !(compact&&pick)&&<div className="source-reason">{message}</div>}
  {!pick&&<small className="source-when">{when}</small>}
  <div className="source-actions">
   {pc?<>{pick&&!center&&<Btn kind="text" onClick={()=>choose(!choosing)} aria-expanded={choosing}>Choose mailbox</Btn>}
    <Btn kind={center&&!pick&&!stale&&!selected?'primary':'text'} icon="terminal" onClick={()=>show('sourceTerminal',{target:t,previous:dialog})}>Open terminal</Btn>
    {!pick&&(stale||selected||!center||details)&&<Btn kind={center&&(stale||selected)?'primary':'text'} icon="retry" onClick={retry}>Retry</Btn>}
    {!(compact&&pick)&&<Btn kind="text" aria-expanded={details} onClick={()=>setDetails(!details)}>Details</Btn>}
    {center&&selected&&<Btn kind="text" onClick={()=>choose(!choosing)}>Change mailbox</Btn>}</>:
    <Btn kind="text" icon={r.issue==='offline'?'monitor':'plug'} onClick={review}>{r.issue==='offline'?'View device':device==='phone'?'Shared connections':t?'Review on '+host:'Manage connections'}</Btn>}
  </div>
  {choosing&&pc&&t.appOnly&&<MailboxPicker target={t} onChoose={chooseLink}/>}
  {details&&pc&&<div className="source-facts">
   <b>{t.cli} · {host} · {t.tool}</b>
   <span>{t.profile} · {t.project}</span>
   <span>Checks and terminal history stay with the {accounts[t.account].name} {kind==='cal'?'Calendar':'Inbox'} agent.</span>
   {t.appOnly&&<span>Only the mailbox you select can be checked.</span>}
   {!center&&selected&&<Btn kind="text" onClick={()=>choose(!choosing)}>Change mailbox</Btn>}
  </div>}
  {error&&<div className="source-retry-error" role="alert">{error}</div>}
  {center&&pc&&details&&<Btn kind="text" onClick={()=>show('agentRoute',{account,kind})}>Manage connection</Btn>}
 </section>
}

export function UnavailableSources({routes}){
 return <div className="source-empty scroller">
  {routes.length===1?<SourceNotice center account={routes[0].account} kind={routes[0].kind}/>:
   <div className="source-problems"><h2>Check your connections</h2>
    {routes.map(r=><SourceNotice key={r.account+r.kind} account={r.account} kind={r.kind}/>)}
   </div>}
 </div>
}

// The modal is a view over the existing agent. Its events and check state
// live with the account, independently of the entry point and modal lifetime.
export function SourceTerminal({target,previous}){
 const {s,device,close,change,show,notify}=useDesk()
 const [wrongAccount,useOther]=useState(false)
 const [failure,fail]=useState('')
 const t=sameTerminal(s,device,target)&&accountTerminal(s,device,target.account,target.kind)
 const [other,help]=useState(false)
 const [choosing,choose]=useState(false)
 const {retry,error,clearError}=useRetry(t)
 const scroll=useRef(null)
 const events=terminalEvents(s,device,t)
 const back=()=>previous?show(previous.name,previous):close()
 useEffect(()=>{
  if(scroll.current)scroll.current.scrollTop=scroll.current.scrollHeight
 },[events.length,t?.issue])
 if(!t)return <Modal title="Connection unavailable" close={back}><p role="alert">{changedConnection}</p></Modal>
 const source=title(t.account,t.kind)
 const area=t.page==='meetings'?'Calendar':'Inbox'
 const owner=accounts[t.account].name+' '+area+' agent'
 const setup=setupPending(s,device,t)
 const address=linkedMailbox(s,device,t)
 const auth=t.issue==='expired'
 const expected=sourceOwner(s,device,t)
 function connect(){
  help(false)
  clearError()
  const selected=wrongAccount?{...expected,providerId:'other-account'}:expected
  if(!auth){if(!change(d=>previewSetup(d,device,t,selected)))fail(changedConnection);return}
  const result=change(d=>signInSource(d,device,t,selected))
  fail(result.error||'')
  if(result.ok){back();notify(area+' checked · '+expected.address+' · Read only')}
 }
 const pick=t.appOnly&&!address
 const throughTogle=t.appOnly||!!t.link
 const commandHint=t.cli==='Codex'&&!throughTogle?'/mcp':'status'
 const turns=s.accountChats[t.chatKey]?.turns||[]
 const run=command=>{
  const understood=change(d=>inspectTerminal(d,device,t,command))
  help(!understood)
 }
 function submit(e){
  e.preventDefault()
  const field=e.currentTarget.elements.command
  const command=field.value.trim().toLowerCase()
  field.value=''
  run(command)
 }
 return <Modal title={source+' terminal'} wide className="source-terminal" close={back} footer={<>
  <Btn onClick={back}>Back</Btn>
  {t.issue&&!pick&&<Btn kind="primary" icon="retry" onClick={()=>{if(retry())back()}}>Retry</Btn>}
 </>}>
 <div className="source-owner"><ToolMark name={t.cli} s={24}/><div><b>{owner}</b>
  <small>{t.cli} · {s.devices[t.host].name} · {t.profile} · {t.project}</small></div></div>
 <div className="source-console">
  <div className="console-top"><I n="terminal" s={15}/><b>{t.cli}</b><span>Read only · Terminal preview</span></div>
  <div className="console-scroll scroller" role="log" ref={scroll} aria-live="polite">
   {turns.slice(-3).map(turn=><div key={turn.id} className="console-command">❯ {turn.text}</div>)}
   <div className="console-soft">{source} · {t.issue?'Last check failed':'Connected'}</div>
   {t.issue&&!setup&&<div className="console-issue">{hint(t)}</div>}
   {events.map((line,i)=><div key={i}>
    {line.command&&<div className="console-command">❯ {line.command}</div>}
    <div className={line.status.startsWith('No direct')?'console-soft':/Sign-in|unavailable|failed|Choose/.test(line.status)?'console-issue':'console-ok'}>{line.tool?line.tool+' · ':roles[line.kind]+' · '}{line.status}</div>
   </div>)}
   {address&&<div className="console-ok">Gmail · {address}</div>}
   {expected&&!address&&<div className="console-soft">{auth?'Sign in with '+expected.provider:t.tool} · {expected.address}</div>}
   {setup&&!t.appOnly&&<div className="console-ok">Read access available · Retry to verify</div>}
   <div className="console-soft">{other?'Try '+commandHint+' or clear in this preview.':throughTogle?'Togle checks Gmail with read-only access.':t.cli==='Codex'?'Type /mcp to see available tools.':'Type status to inspect the connection.'}</div>
  </div>
  <form onSubmit={submit} autoComplete="off"><b>❯</b><input data-start="" aria-label="Terminal preview command" name="command" autoComplete="off" spellCheck={false} placeholder={commandHint} maxLength={36}/><Btn kind="text" icon="enter" label="Run preview command" type="submit"/></form>
 </div>
 <div className="source-actions">
  <Btn icon="plug" kind="soft" onClick={()=>run(commandHint)}>{throughTogle?'Check connection':'Check MCP'}</Btn>
  {t.link&&!t.issue&&<Btn kind="text" onClick={()=>show('mailboxChange',{target:t,previous:{name:'sourceTerminal',target:t,previous}})}>Change mailbox</Btn>}
  {t.appOnly&&address&&<Btn kind="text" onClick={()=>choose(!choosing)}>Change mailbox</Btn>}
  {!t.appOnly&&!setup&&(auth||t.issue==='missing')&&<Btn kind="outline" onClick={connect}>{auth?'Simulate sign-in':'Simulate enabling tool'}</Btn>}
 </div>
 {expected&&auth&&!setup&&<details className="rmp-info"><summary>Preview another {expected.provider} account</summary>
  <label><input type="checkbox" checked={wrongAccount} onChange={e=>{useOther(e.target.checked);fail('')}}/> Sign in with a different account</label>
 </details>}
 {failure&&<div role="alert" className="source-retry-error">{failure}</div>}
 {(pick||choosing)&&t.appOnly&&<MailboxPicker target={t} onChoose={()=>{choose(false);clearError()}}/>}
 {error&&<div role="alert" className="source-retry-error">{error}</div>}
 <small className="source-privacy">Back hides this agent and keeps its history. {throughTogle&&'Changing permissions or reopening this chat outside Togle can give it more access. '}Sample data only.</small>
 </Modal>
}

export function CurrentMailbox({account}){
 const {s,device,show}=useDesk()
 const t=accountTerminal(s,device,account,'mail')
 const address=t?.link&&!t.issue&&linkedMailbox(s,device,t)
 if(!address)return null
 return <div className="current-mailbox">
  <div className="row"><I n="checkCircle" s={15}/><b>{accounts[account].name} · Gmail</b></div>
  <span>{address}</span>
  <div className="row wrap">
   <Btn kind="text" onClick={()=>show('mailboxChange',{target:t})}>Change mailbox</Btn>
   <Btn kind="quiet" icon="terminal" label={'Open '+accounts[account].name+' email terminal'} onClick={()=>show('sourceTerminal',{target:t})}/>
  </div>
 </div>
}

export function MailboxChange({target:t,previous}){
 const {s,device,change,show,close,notify}=useDesk()
 const [choice,setChoice]=useState('')
 const [error,fail]=useState('')
 const options=replacementChoices(s,device,t)
 const current=options.find(row=>row.id===t.link)
 const back=()=>previous?show(previous.name,previous):close()
 const check=()=>{
  const result=change(d=>replaceMailbox(d,device,t,choice))
  if(!result.ok)return fail(result.error)
  close()
  notify('Mailbox verified · Read only')
 }
 return <Modal title="Change Gmail mailbox" close={back} footer={<>
  <Btn onClick={back}>Cancel</Btn><Btn onClick={check} disabled={!current||!choice} kind="primary">Check and switch</Btn>
 </>}>
  {!current?<p role="alert">{changedConnection}</p>:<div className="rows">
   <p>Choose the mailbox for {accounts[t.account].name} Inbox on {s.devices[t.host].name}.</p>
   <div className="mailbox-picker" role="group" aria-label="Available Gmail mailboxes">
    {options.map(row=><button key={row.id} disabled={row.id===t.link} aria-pressed={row.id===choice} onClick={()=>{fail('');setChoice(row.id)}}>
     <I n="mail" s={16}/><span className="grow">{row.address}</span>{row.id===t.link?<small>Current</small>:<I n={row.id===choice?'check':'right'} s={16}/>}
    </button>)}
   </div>
   <p className="note"><I n="shield"/>One read-only check. If it succeeds, the new mailbox gets a separate history. Existing drafts stay with the old mailbox. Check schedules need a new review.</p>
   {error&&<p className="warning" role="alert">{error}</p>}
  </div>}
 </Modal>
}
