import React,{useState} from 'react'
import {useDesk,Btn,Modal,ToolMark} from './ui'
import {canWrite,profilesFor,agentPane} from './model.js'
import {fullPath} from './projects.js'
import {expectedRoute,reviewFile,requiresReview,rulesAt,ruleKey,editRules,importsRules,starterRules} from './project-rules.js'

export function RulesHint({target,profile}){
 const {s,device}=useDesk()
 if(!profile||device!=='desk'||!canWrite(s,target.host,device))return null
 const f=rulesAt(s,target)
 if(!f.body&&!f.blocked)return null
 if(requiresReview(s,target))return <p className="warning">Check the changed instructions in the original session before starting an agent.</p>
 return <details className="rmp-info"><summary>Project instructions · {expectedRoute(f,profile)}</summary>
  {!f.blocked&&<><pre>{f.body}</pre>{profile.tool==='Claude Code'&&f.claude&&<><strong>CLAUDE.md</strong><pre>{f.claude}</pre></>}</>}
  <small>Expected at launch. Check the CLI for its effective rules. You can review conflicts from the session.</small>
 </details>
}
export function ProjectRules({id}){
 const {s,device,change,close}=useDesk()
 const x=s.sessions.find(x=>x.id===id),profile=x&&agentPane(x)?.profile
 const [edit,set]=useState(null),[message,say]=useState('')
 if(!x||!profile||device!=='desk'||x.archived||!canWrite(s,x.host,device))return <Modal title="Project instructions" close={close}><p>Reconnect to the project computer with terminal access to inspect this checkout.</p>{edit&&<pre>{edit.body}</pre>}</Modal>
 const f=rulesAt(s,x),expected=ruleKey(s,x,profile),at=x.ruleStart||{rev:0,base:f.base}
 const changed=at.rev!==f.rev||at.base!==f.base,stale=edit&&edit.expected!==expected
 const profiles=profilesFor(x.host,x.account,s)
 const list=[...profiles,...['Codex','Claude Code','Antigravity','Grok Build'].filter(t=>!profiles.some(p=>p.tool===t)).map(tool=>({id:tool,tool,example:true}))]
 const proof=x.loadedRules
 const verified=proof?.event==='InstructionsLoaded'&&proof.profile===profile&&proof.rev===f.rev&&proof.base===f.base
 const begin=action=>{say('');set({action,expected,body:action==='save'?f.body||starterRules:'@AGENTS.md\n\n'+f.claude})}
 function apply(){
  if(!change(d=>editRules(d,device,id,edit.expected,edit.action,edit.body)))return say('The checkout or profile changed. Review the current file again.')
  say('Updated the sample checkout. Existing sessions keep their original context.')
  set(null)
 }
 const imp=edit?.action==='import'
 return <Modal title="Project instructions" wide close={close} className="rmp-modal" footer={edit?<><Btn onClick={()=>set(null)}>Back</Btn><Btn kind="primary" disabled={stale||!edit.body.trim()||edit.body.length>8000||!imp&&edit.body===f.body} onClick={apply}>{imp?'Add import':'Save AGENTS.md'}</Btn></>:<Btn onClick={close}>Done</Btn>}>
  <div className="rows">
   <div><strong>{s.devices[x.host].name} · {x.account==='work'?'Work':'Personal'}</strong><div className="meta">{fullPath(x.host,x.project)} · {f.base}</div></div>
   {changed&&<div className="warning">Instructions changed since launch. A new session checks the current files. Your current conversation stays open.</div>}
   {verified&&<p className="green">Loaded · AGENTS.md · {profile} · Sample InstructionsLoaded event</p>}
   {message&&<div role="status" className="note">{message}</div>}
   {edit?<><strong>{imp?'Add one line to CLAUDE.md':'Create AGENTS.md'}</strong>
    {stale&&<p role="alert">This copy changed. Keep your draft and review the current file before saving.</p>}
    <pre>{edit.body}</pre>
    {edit.body.length>8000&&<p role="alert">{edit.body.length} / 8000 characters. Shorten this draft to save it.</p>}
    <p>This changes one sample working copy. Keep private data and credentials out. Nothing is committed, pushed or sent to a running agent.</p></>:f.blocked?<p className="warning">This file points outside the reviewed project. Inspect it on the host before continuing.</p>:<>
    <div className="row wrap"><b className="grow">AGENTS.md</b>{!x.frozen&&!f.body&&<Btn kind="outline" onClick={()=>begin('save')}>Create AGENTS.md</Btn>}</div>
    {f.previous!==undefined&&<><small>Previous version</small><pre>{f.previous}</pre><b>Changed outside Togle</b></>}
    {f.body?<pre>{f.body}</pre>:<p>No shared file in this folder. Each agent keeps its own defaults.</p>}
    {f.previous!==undefined&&<div className="rmp-card"><p>Review this change before starting another agent here. It can affect profiles that cannot message one another.</p>
     <Btn kind="primary" disabled={x.frozen} onClick={()=>say(change(d=>reviewFile(d,device,d.sessions.find(a=>a.id===id),expected))?'Reviewed for this checkout.':'Check the latest file again.')}>Mark reviewed</Btn></div>}
    {f.previous===undefined&&f.body&&f.claude&&!importsRules(f)&&!x.frozen&&<div className="row wrap"><span className="grow">Claude has separate notes.</span><Btn kind="soft" onClick={()=>begin('import')}>Review Claude import</Btn></div>}
    <div><b>What a new session would read</b><p className="meta">Expected from these project files. The installed version, profile and working directory can change the result.</p></div>
    <div className="rmp-list">{list.map(p=><div className="row wrap" key={p.id}><ToolMark name={p.tool}/><span className="grow">{p.tool}<small>{p.example?'Example only':(p.label||p.id)+(p.id===profile?' · This profile':'')}</small></span><span>{expectedRoute(f,p)}</span></div>)}</div>
    <small>Profile defaults and parent folders also apply. Claude Code 2.1.277+ can read AGENTS.md directly when no applicable Claude notes take priority. Codex reads up to 32 KiB of project instructions by default.</small>
    {f.override&&<details className="rmp-info"><summary>AGENTS.override.md</summary><pre>{f.override}</pre></details>}
    {f.claude&&<details open={!importsRules(f)} className="rmp-info"><summary>CLAUDE.md</summary><pre>{f.claude}</pre>
</details>}
    <p className="meta">Each computer uses its checkout. Use version control to share changes. Instructions cannot authorize a message, connect an account or change command approvals.</p>
   </>}
  </div>
 </Modal>
}
