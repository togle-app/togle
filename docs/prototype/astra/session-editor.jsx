import React,{useEffect,useState} from 'react'
import {computers,accounts,agentPane,canWrite,profilesFor,visible} from './model'
import {folderKey,fullPath,sessionProjects} from './projects'
import {Btn,I,Modal,Seg,ToolMark,useDesk} from './ui'
import {RegularSession} from './groups'
import {currentCommand,decideCommand} from './session-state.js'

const cli=x=>agentPane(x)?.type
function AgentLine({x,details}){
 const {s}=useDesk()

 return <><span className="command-avatar"><ToolMark name={cli(x)} s={19}/></span>
  <span className="grow member-label"><b>{x.title}</b><small>{details||cli(x)+' · '+s.devices[x.host].name}</small></span></>
}

export function SessionEditor({project,host:defaultHost,initialMode='agent'}){
 const {s,device,pins,close,show}=useDesk()
 const [mode,setMode]=useState(initialMode)
 const [name,setName]=useState(null)
 const {sessions,folders}=sessionProjects(s,device,pins)
 const [folder,pick]=useState(()=>{
  if(project)return folderKey(project)
  const candidates=defaultHost?folders.filter(p=>p.host===defaultHost):folders
  const ready=p=>canWrite(s,p.host,device)&&(initialMode==='terminal'||profilesFor(p.host,p.account,s).length)
  return (candidates.find(ready)||candidates[0]||folders[0])?.key
 })
 const target=folders.find(p=>p.key===folder)
 const [selected,setProfile]=useState(()=>target&&profilesFor(target.host,target.account,s)[0]?.id)
 if(!target){
  const available=computers(s).filter(h=>visible(s,device,h)&&canWrite(s,h,device))
  const destination=available.includes(defaultHost)?defaultHost:available[0]
  return <Modal title="New session" close={close}>
   <p>{folder?'The chosen project is no longer available. Open a new session to choose again.':destination?'Pin a folder to start your first session.':'Choose a computer with project and terminal access.'}</p>
   {destination?<Btn icon="folder" kind="soft" onClick={()=>show('folders',{host:destination})}>Folders on {s.devices[destination].name}</Btn>:
    <Btn icon="both" kind="soft" onClick={()=>show('settings',{tab:'devices'})}>Devices</Btn>}
  </Modal>
 }
 function chooseProject(key){
  if(key===folder)return
  const next=folders.find(p=>p.key===key)
  pick(key)
  setProfile(next&&profilesFor(next.host,next.account,s)[0]?.id)
 }
 const modes=<Seg className="session-choice" label="Start with" options={[['terminal','Terminal','terminal'],['agent','Agent','bot']]} value={mode} set={setMode}/>
 return <RegularSession project={project} target={target} options={folders} sessions={sessions} chooseProject={chooseProject} shell={mode==='terminal'} title={name} setTitle={setName} chosen={selected} setProfile={setProfile}>{modes}</RegularSession>
}

export function CommandReview({offer}){
 const {s,device,change,close}=useDesk()
 const session=currentCommand(s,device,offer)
 const [busy,setBusy]=useState(false)
 // A sibling client may have answered first, or this device may have lost its
 // grant. Remove the controls immediately and return to the live terminal.
 useEffect(()=>{if(!session)close()},[!!session])
 if(!session)return null
 function decide(action){
  if(busy)return
  setBusy(true)
  change(d=>decideCommand(d,device,offer,action))
 }
 return <Modal title="Review command" close={close} className="command-review" footer={<>
  <Btn disabled={busy} onClick={()=>decide('deny')}>Deny</Btn>
  <Btn kind="primary" icon="check" disabled={busy} onClick={()=>decide('approve')}>Approve once</Btn>
 </>}>
  <div className="rows">
   <div className="row command-source"><AgentLine x={session} details={cli(session)+' · '+s.devices[session.host].name+' · '+accounts[session.account].name}/></div>
   <div className="reviewbox">
    <small>Project folder</small><code>{fullPath(session.host,session.project)}</code>
    <small>Full command</small><code>{offer.command}</code>
   </div>
   <div><h3>Inspect draft release notes</h3>
    <p>This reads the local changes in docs/release-notes.md. It leaves the file unchanged and publishes nothing.</p>
   </div>
   <p className="warning">The output may include unpublished release details. Check who can view this terminal.</p>
   <small className="note"><I n="shield"/>Only the first decision counts. This sample records the decision without running a command.</small>
  </div>
 </Modal>
}
