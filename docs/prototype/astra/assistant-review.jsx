import React,{useState} from 'react'
import {useDesk,Btn,I,Modal,Field} from './ui.jsx'
import {geniAccess,geniHost} from './host-geni.js'
import {commandList,validSkill,preferenceIssue,preferenceScopes,savePreferenceReview} from './assistant-commands.js'

export function AssistantReview({kind,host,profile,stage,text='',invalid='',shortcut}){
 const {s,change,device,notify,close,show}=useDesk()
 const [scope,choose]=useState('Everywhere')
 const [input,setInput]=useState(text)
 const [name,rename]=useState(shortcut||'')
 const [query,search]=useState('')
 const a=s.assistants[host]
 const active=geniAccess(s,device)==='online'&&geniHost(s,device)===host&&a.profile===profile
 if(!active)return <Modal title="Geni unavailable" close={close}><p>The computer or profile changed. Return to the original conversation to review again.</p></Modal>
 if(kind==='github')return <Modal title="GitHub checks" close={close} footer={<Btn kind="soft" onClick={()=>show('settings',{tab:'accounts'})}>Connected tools</Btn>}>
  <div className="rows"><p>GitHub review requests and failed checks need their own authorized connection. This workspace has no GitHub reports.</p>
  <p className="note">The preview includes email, Slack, Jira and calendar examples. No GitHub setup or request was started.</p></div>
 </Modal>
 if(kind==='guide'){
  const commands=[...commandList.filter(c=>!c[3]||device==='desk'),...a.skills.map(x=>[x.name,x.text,x.text.includes('{input}')?'{input}':''])]
   .filter(([key,title])=>(key+' '+title).toLowerCase().includes(query.trim().toLowerCase().replace(/^\//,'')))
  return <Modal title="Geni commands" className="palette" close={close}>
   {invalid&&<p className="warning">That command or option is unavailable. Choose a command to prepare a new request.</p>}
   <label className="inline-search"><I n="search"/><input data-start aria-label="Find a Geni command" value={query} placeholder="Search commands and skills" onChange={e=>search(e.target.value)}/></label>
   <div className="scroller commandlist">{commands.map(([cmd,title,example])=><button key={cmd} onClick={()=>{stage('/'+cmd+(example?' '+example:''));close()}}>
    <b>/{cmd}</b><span className="grow">{title}</span><I n="right" s={14}/>
   </button>)}
   {!commands.length&&<p>No matching commands or skills.</p>}</div>
   <small>Choosing a command fills the message box. Review it before sending.</small>
  </Modal>
 }
 if(device!=='desk'||kind==='desktop')return <Modal title="Use the managing computer" close={close}>
  <p>Manage sign-ins, saved preferences and skills on {s.devices[host].name}. This phone can use the skills its host shares.</p>
 </Modal>
 const skill=kind==='skill'
 const problem=skill?
  !validSkill(name,a.skills)?'Use a unique name with letters, digits or hyphens. Built-in commands are reserved.':
  !input.trim()?'Enter a request for the skill.':'':preferenceIssue(a,scope,input)
 function save(){
  if(problem)return
  change(d=>{
   if(!skill){savePreferenceReview(d,device,{host,profile,scope,text:input});return}
   const owner=d.assistants[host]
   if(geniAccess(d,device)!=='online'||owner.profile!==profile||!validSkill(name,owner.skills))return
   owner.skills.push({name,text:input.trim()})
  })
  close()
  notify(skill?'Skill saved · /'+name:'Preference saved')
 }
 return <Modal title={skill?'Create skill':'Review preference'} close={close} footer={<>
  <Btn onClick={close}>Cancel</Btn><Btn kind="primary" disabled={!!problem} onClick={save}>{skill?'Save skill':'Save preference'}</Btn>
 </>}>
  <div className="rows">
   <small>{s.devices[host].name} · {skill?'An instruction you can reuse':'A preference for future replies'}</small>
   {skill?<Field title="Shortcut"><input data-start aria-label="Shortcut" value={name} placeholder="progress" maxLength={35} onChange={e=>rename(e.target.value.toLowerCase().replace(/^\//,''))}/></Field>:
    <Field title="Apply to"><select aria-label="Apply to" value={scope} onChange={e=>choose(e.target.value)}>{preferenceScopes.map(x=><option key={x}>{x}</option>)}</select></Field>}
   <Field title={skill?'Request':'Preference'} help={skill?'Use {input} for text that follows the shortcut.':input.length+' / 240 characters · '+a.memories.length+' of 20 saved'}>
    <textarea aria-label={skill?'Request':'Preference'} rows={3} maxLength={skill?1600:240} value={input} onChange={e=>setInput(e.target.value)}/>
   </Field>
   {problem&&<small role="status">{problem}</small>}
   <p className="note">Saving this grants no permissions and starts no work. Leave account codes and credentials out of your text.</p>
  </div>
 </Modal>
}
