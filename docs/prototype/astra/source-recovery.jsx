import React,{useState} from 'react'
import {accounts} from './model'
import {inspect,roles,iconFor} from './mcp'
import {useDesk,Btn,I,Modal,ToolMark} from './ui'
import {recoveryTarget,currentRecovery,retrySource,changedConnection,previewSetup,setupPending} from './source-recovery.js'

const title=(account,kind)=>accounts[account].name+' · '+roles[kind]
const hint=r=>r.appOnly?'The background check can’t reach Gmail.':r.issue==='expired'?'Check the sign-in for this profile.':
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

// The warning, empty state, agent and status dialog use the same target.
// No default profile or account is substituted, even in All accounts.
export function SourceNotice({account,kind,compact=false,center=false,stale=false,answer=false}){
 const {s,device,show}=useDesk()
 const r=inspect(s,account,kind)
 const t=recoveryTarget(s,device,account,kind)
 const {retry,error}=useRetry(t)
 const [details,setDetails]=useState(false)
 if(!r.id||r.issue==='denied'||r.ready&&!stale&&!t)return null
 const pc=t?.host==='pc'
 const name=title(account,kind)
 const host=s.devices[s.bindings[account]?.[kind]?.host]?.name
 const message=r.issue==='offline'?(host||'Computer')+' is offline.':
  device==='phone'?'Check this connection on the owning computer.':
  !t?'Review the account and profile in Connected tools.':center?'Open the profile that ran the last check.':answer&&t.issue!=='check'?'I couldn’t read this source. Check '+t.tool+' MCP or retry.':hint(t)
 function review(){
  if(r.issue==='offline')return show('settings',{tab:'devices',host:s.bindings[account][kind].host})
  if(device==='phone'||!t)return show('settings',{tab:'accounts'})
  show('agentRoute',{account,kind})
 }
 return <section className={'source-alert'+(center?' is-center':compact?' is-row':'')} aria-label={name+' connection'}>
  <div className="source-notice-heading"><I n={center?iconFor(kind):'alert'} s={center?22:15}/><strong>{name}{answer&&r.issue?' · Unavailable':''}</strong></div>
  {center&&<h2>{r.issue==='offline'?'Computer offline':roles[kind]+' unavailable'}</h2>}
  <div className="source-reason">{message}</div>
  {center&&t&&<div className="source-owner"><ToolMark name={t.cli} s={20}/><div><b>{t.cli} · {host}</b><small>{t.tool} · {t.profile}</small></div></div>}
  <div className="source-actions">
   {pc?<><Btn kind={center?'primary':'text'} icon="terminal" onClick={()=>show('sourceTerminal',{target:t})}>Open terminal</Btn>
    <Btn kind={center?'outline':'text'} icon="retry" onClick={retry}>Retry</Btn>
    <Btn kind="text" aria-expanded={details} onClick={()=>setDetails(!details)}>Details</Btn></>:
    <Btn kind="text" icon={r.issue==='offline'?'monitor':'plug'} onClick={review}>{r.issue==='offline'?'View device':device==='phone'?'Shared connections':t?'Review on '+host:'Manage connections'}</Btn>}
  </div>
  {details&&pc&&<div className="source-facts">
   <b>{t.cli} · {host}</b>
   <span>{t.profile} · {t.project}</span>
   <span>The check ran in the background without a terminal. Open terminal starts this profile in the same folder.</span>
   {t.cli==='Codex'&&<span>Background checks use read tools from configured MCP servers. Codex apps and plugins are off.</span>}
  </div>}
  {error&&<div className="source-retry-error" role="alert">{error}</div>}
  {center&&pc&&<Btn kind="text" onClick={()=>show('agentRoute',{account,kind})}>Manage connection</Btn>}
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

// This is an offline interaction design. Only display built-in sample
// responses. Never echo or retain arbitrary input, launch a shell or ask
// for credentials. A successful setup still needs a separate source read.
export function SourceTerminal({target:t}){
 const {s,device,close,change}=useDesk()
 const [checked,probe]=useState(false)
 const setup=setupPending(s,device,t)
 const [other,help]=useState(false)
 const {retry,error,clearError}=useRetry(t)
 if(!currentRecovery(s,device,t)||t.host!=='pc')return <Modal title="Connection unavailable" close={close}>
  <p role="alert">{changedConnection}</p></Modal>
 const source=title(t.account,t.kind)
 const auth=t.issue==='expired'
 const ready=setup||t.issue==='check'
 const status=t.appOnly&&!setup?'No server configured':ready?'Connected · Read access available':auth?'Sign-in required':'Tool unavailable'
 const commandHint=t.cli==='Codex'?'/mcp':'status'
 const run=()=>{probe(true);help(false)}
 function submit(e){
  e.preventDefault()
  const field=e.currentTarget.elements.command
  const command=field.value.trim().toLowerCase()
  field.value=''
  if(['status','mcp','/mcp'].includes(command))run()
  else if(command==='clear'){probe(false);help(false)}
  else help(true)
 }
 return <Modal title={source+' terminal'} wide className="source-terminal" close={close} footer={<>
  <Btn onClick={close}>Back</Btn>
  <Btn kind="primary" icon="retry" onClick={()=>{if(retry())close()}}>Retry</Btn>
 </>}>
 <div className="source-owner"><ToolMark name={t.cli} s={22}/><div><b>{t.cli} · {s.devices[t.host].name}</b><small>{t.profile} · {t.project}</small></div></div>
 <p className="source-context">The background check ran without a terminal. This opens the same CLI profile.</p>
 {t.cli==='Codex'&&<details className="source-check-details"><summary>What can the background check use?</summary><p>It can read from MCP servers listed in the Codex profile or computer settings. Apps, plugins and project settings are off for background checks.</p></details>}
 <div className="source-console">
  <div className="console-top"><I n="terminal" s={15}/><b>{t.tool} MCP</b><span>Terminal preview</span></div>
  <div className="console-scroll scroller" role="log" aria-live="polite">
   <div>{t.cli} · {t.profile}</div>
   <div className="console-soft">{t.cli==='Codex'?'Type /mcp to see available tools.':'Type status to inspect the connection.'}</div>
   {checked&&<><div className="console-command">❯ {commandHint}</div>
    {t.appOnly&&!setup&&<div className="console-ok">Gmail app · Available in this terminal</div>}
    <div className={ready?'console-ok':'console-issue'}>{t.tool} MCP · {status}</div>
    <div>{ready?'Retry to verify the source.':t.appOnly?'Configure a read-only mail MCP for this profile, then retry.':auth?'Sign in to the original account, then retry.':'Enable the tool for this profile, then retry.'}</div></>}
   {other&&<div className="console-soft">Try {commandHint} or clear in this preview.</div>}
  </div>
  <form onSubmit={submit} autoComplete="off"><b>❯</b><input data-start="" aria-label="Terminal preview command" name="command" autoComplete="off" spellCheck={false} placeholder={commandHint} maxLength={36}/><Btn kind="text" icon="enter" label="Run preview command" type="submit"/></form>
 </div>
 <div className="source-actions">
  <Btn icon="plug" kind="soft" onClick={run}>Check MCP</Btn>
  {checked&&!ready&&<Btn kind="outline" onClick={()=>{help(false);clearError();change(d=>previewSetup(d,device,t))}}>{auth?'Simulate sign-in':t.appOnly?'Simulate MCP setup':'Simulate enabling tool'}</Btn>}
 </div>
 {error&&<div role="alert" className="source-retry-error">{error}</div>}
 <small className="source-privacy">Sample data only. Never enter credentials here. Retry checks {roles[t.kind]} for {accounts[t.account].name} only.</small>
 </Modal>
}
