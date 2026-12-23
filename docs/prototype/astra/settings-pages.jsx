import {geniHost,geniAccess} from './host-geni'
import {hosts} from './model'
import React,{useState} from 'react'
import {useDesk,Btn,Toggle,Seg,Avatar,Field,Orb,I,keyName} from './ui'

export function usePreferences(){
 const {device,s,change}=useDesk()
 const save=(key,value)=>change(d=>{d.prefs[device][key]=value})
 const saveShared=(key,value)=>change(d=>{d.prefs.shared[key]=value})
 return {local:s.prefs[device],shared:s.prefs.shared,save,saveShared}
}
export function Row({title,note,children,mark}){
 return <div className="setting-row">{mark}<div className="grow"><b>{title}</b>{note&&<small>{note}</small>}</div>{children}</div>
}
export function Switch({title,note,label,value,set,disabled}){
 return <Row {...{title,note}}><Toggle label={label||title} on={value} onChange={set} disabled={disabled}/></Row>
}
export function Pick({title,note,value,options,set,disabled,compact}){
 const select=<select aria-label={title} value={value} disabled={disabled} onChange={e=>set(e.target.value)}>{options.map(item=>{
  const [key,name]=Array.isArray(item)?item:[item,item]
  return <option key={key} value={key}>{name}</option>
 })}</select>
 return compact?select:<Row {...{title,note}}>{select}</Row>
}
function Group({name,children}){
 return <div><h3 className="pref-title">{name}</h3><div className="block">{children}</div></div>
}
function Pref({id,shared,options,...props}){
 const settings=usePreferences()
 const Control=options?Pick:Switch
 return <Control {...props} options={options} value={settings[shared?'shared':'local'][id]} set={v=>settings[shared?'saveShared':'save'](id,v)}/>
}
function Confirm({name,action,onClick}){
 const [ask,set]=useState(false)
 return ask?<div className="row"><Btn onClick={()=>set(false)}>Cancel</Btn><Btn kind="soft" onClick={()=>{onClick();set(false)}}>{action}</Btn></div>:<Btn kind="text" onClick={()=>set(true)}>{name}</Btn>
}

export function General(){
 const {theme,setTheme,device}=useDesk()
 const {local,save}=usePreferences()
 return <div className="settings-rows">
 <Group name="Appearance">
 <div className="looks" role="group" aria-label="Appearance">
 {['light','dark','system'].map(k=><button key={k} aria-pressed={theme===k} onClick={()=>setTheme(k)}>
 <span className={'look '+k} aria-hidden="true"><i/><i/><i/></span>
 <span className="row"><I n={k==='system'?'monitor':k==='dark'?'moon':'sun'} s={15}/>{k[0].toUpperCase()+k.slice(1)}{theme===k&&<I n="checkCircle" s={14}/>}</span></button>)}
 </div></Group>
 <Group name="Privacy & notifications">
 <Pref title="Hide Togle in screen captures" id="capture" note="Also hides task details in new alerts. Preview only."/>
 <Pref title="Task notifications" note={device==='phone'?'On Pixel 9':'On Studio PC'} id="alerts"/>
 <Switch title="Show task details" note={local.capture?'Hidden while capture protection is on.':'Include a short preview in alerts.'} value={!local.capture&&local.alerts&&local.preview} disabled={local.capture||!local.alerts} set={v=>save('preview',v)}/>
 </Group>
 </div>
}

export function Account(){
 const {shared,saveShared}=usePreferences()
 const [adding,set]=useState(false)
 const [provider,select]=useState('OpenAI')
 const sources=['ChatGPT',...(shared.sources||[])]
 return <div className="settings-rows">
 <div className="block"><Row title="Alex Morgan" mark={<Avatar who="alex" size={36}/>} note={shared.signedIn?'alex@northstar.example · Togle account':'Signed out in preview'}>
 {shared.signedIn?<Confirm name="Sign out" action="Sign out here" onClick={()=>saveShared('signedIn',false)}/>:<Btn kind="soft" onClick={()=>saveShared('signedIn',true)}>Sign in</Btn>}</Row></div>
 <Group name="AI for Togle">
 <Pref shared title="Plan or connection" id="ai" options={sources}/>
 <Pref shared title="Model" id="model" options={['Automatic','Fast','Reasoning']}/>
 <Row title="AI connections" note="Use a plan or a provider key.">
 <Btn kind="text" onClick={()=>set(!adding)}>{adding?'Cancel':'Add connection'}</Btn></Row>
 {(shared.sources||[]).map(name=><Row key={name} title={name} note="Sample key · •••• 2418"><Btn kind="text" onClick={()=>{saveShared('sources',shared.sources.filter(n=>n!==name));if(shared.ai===name)saveShared('ai','ChatGPT')}}>Remove</Btn></Row>)}
 {adding&&<div className="reviewbox rows">
 <Pick title="Provider" value={provider} options={['OpenAI','Anthropic','OpenRouter','Other']} set={select}/>
 <small>Try adding a sample key. No credentials are collected.</small>
 <Btn kind="soft" disabled={sources.includes(provider)} onClick={()=>{saveShared('sources',[...(shared.sources||[]),provider]);saveShared('ai',provider);set(false)}}>{sources.includes(provider)?'Already connected':'Use sample key'}</Btn></div>}
 </Group>
 <Group name="Togle Studio">
 <Pref shared title="Connect Togle Studio" id="studio"/>
 <Pref shared title="Mention Togle Studio" id="studioTips" note="Suggest Studio when it could improve microphone sound."/></Group></div>
}

export function Assistant({open}){
 const {s,device,change}=useDesk()
 const host=geniHost(s,device)
 const shared=s.assistants[host]
 const saveShared=(key,value)=>change(d=>{d.assistants[host][key]=value})
 const [key,setKey]=useState(''),[text,setText]=useState('')
 if(device==='phone'){
  const access=geniAccess(s,device)
  return <div className="settings-rows">
   <div className="block">
    <Row mark={<I n={hosts[host].icon} s={19}/>} title={hosts[host].name} note={access==='online'?'Connected to Geni':access==='offline'?'Computer offline':'Access off'}/>
    {access==='online'&&<>
     <Row title="Assistant" note={shared.name||'Geni'}/>
     <Row title="AI suggestions" note={shared.suggestions?'On':'Off'}/>
     <Row title="Skills" note={shared.skills.map(skill=>'/'+skill.name).join(', ')||'None'}/>
    </>}
   </div>
   <p>Geni runs on {hosts[host].name}. Manage its settings there. Choose another computer from the top of Ask Geni.</p>
   <Btn kind="soft" icon="both" onClick={()=>open('devices',host)}>Device access</Btn>
  </div>
 }
 const valid=/^[a-z0-9-]+$/i.test(key)&&text.trim()&&!shared.skills.some(s=>s.name===key)
 return <div className="settings-rows">
 <div className="block">
 <Row mark={<Orb s={27}/>} title="Assistant name" note="Used in your conversation."><input aria-label="Assistant name" className="short-input" maxLength={26} value={shared.name} onChange={e=>saveShared('name',e.target.value)} onBlur={()=>saveShared('name',shared.name.trim()||'Geni')}/></Row>
 <Switch title="Geni on this desktop" note="Also controls availability on linked phones." value={shared.enabled} set={v=>saveShared('enabled',v)}/>
 <Switch title="AI suggestions" note="Show suggestions in normal conversations." value={shared.suggestions} set={v=>saveShared('suggestions',v)}/>
 <Switch title="Remember preferences" value={shared.memory} set={v=>saveShared('memory',v)}/>
 {shared.memory&&shared.memories.map(m=><Row key={m} title={m}><Btn kind="text" onClick={()=>saveShared('memories',shared.memories.filter(x=>x!==m))}>Forget</Btn></Row>)}
 </div>
 <Group name="Live meeting">
 <Pref title="Show live suggestions" id="liveHints" note="Offer a question based on the current discussion."/>
 <Pref title="Show speaker names" id="speakerNames"/>
 <Row title="Microphone, transcription & calls"><Btn kind="text" onClick={()=>open('voice')}>Voice & meetings</Btn></Row>
 </Group>
 <Group name="Skills">
 {shared.skills.map(item=><Row key={item.name} title={'/'+item.name} note={item.text}><Btn label={'Remove /'+item.name} icon="smallX" onClick={()=>saveShared('skills',shared.skills.filter(x=>x!==item))}/></Row>)}
 <details className="pref-more"><summary>New skill</summary><div className="rows">
 <Field title="Shortcut"><input placeholder="brief" value={key} maxLength={35} onChange={e=>setKey(e.target.value.toLowerCase().replace(/^\//,''))}/></Field>
 <Field title="Request"><textarea rows="2" value={text} onChange={e=>setText(e.target.value)}/></Field>
 <Btn kind="soft" disabled={!valid} onClick={()=>{saveShared('skills',[...shared.skills,{name:key,text:text.trim()}]);setKey('');setText('')}}>Save skill</Btn></div></details>
 </Group>
 <Group name="Workspaces & access">
 <Row title="Work and Personal" note="Each account uses its own agent and tools."><Btn kind="text" onClick={()=>open('accounts')}>Connected tools</Btn></Row>
 <Pref shared title="Worker access" note="Messages and invitations always require review." id="worker" options={['Ask first','Read only']}/>
 <Row title="Phone access"><Btn kind="text" onClick={()=>open('devices')}>Devices</Btn></Row>
 </Group></div>
}

export function TerminalSettings(){
 const {local,save}=usePreferences()
 const {go}=useDesk()
 return <div className="settings-rows">
 <Group name="Tasks">
 <Pref title="Task shortcuts open in" id="taskView" note="Applies to linked tasks in Jump to." options={['Chat','Terminal']}/>
 <Pref title="Sort tasks by subject" id="bySubject" note="Group related items in your open tasks."/>
 </Group>
 <Group name="Terminal">
 <Row title="Text size"><div className="row"><Btn kind="outline" label="Smaller text" disabled={local.terminalSize<=11} onClick={()=>save('terminalSize',local.terminalSize-1)}>−</Btn><b>{local.terminalSize} px</b><Btn kind="outline" label="Bigger text" disabled={local.terminalSize>=21} onClick={()=>save('terminalSize',local.terminalSize+1)}>+</Btn></div></Row>
 <div className="type-preview" style={{fontSize:local.terminalSize}}><span>PS storefront&gt;</span> git status<br/>On branch build</div>
 <Row title="Terminal groups" note="Start a shell or agent from a pinned folder."><Btn kind="text" onClick={()=>go('agents')}>Sessions</Btn></Row>
 </Group></div>
}

export function Voice(){
 const {device}=useDesk()
 const {local,save}=usePreferences()
 const [term,set]=useState(''),[phrase,expand]=useState('')
 const remove=(id,name)=>save(id,local[id].filter(n=>n!==name))
 return <div className="settings-rows">
 <Group name="Voice & dictation">
 <Pref title="Microphone" id="microphone" options={['System default','Built-in microphone','Headset']}/>
 <Pref title="Language" id="language" options={['Detect automatically','English','German','French','Spanish','Korean','Japanese','Mandarin']}/>
 <Pref title="Clean up what I say" id="polish"/>
 <Pref title="Keep recent dictations" id="keepRecent" note="Up to 50 recent entries for seven days."/>
 <details className="pref-more"><summary>Names and terms · {local.names.length}</summary>
 {local.names.map(n=><Row key={n} title={n}><Btn icon="smallX" label={'Remove '+n} onClick={()=>remove('names',n)}/></Row>)}
 <div className="rows">
 <Field title="Name or spoken phrase"><input value={term} onChange={e=>set(e.target.value)}/></Field>
 <Field title="Write as"><input value={phrase} onChange={e=>expand(e.target.value)}/></Field>
 <Btn kind="soft" disabled={!term.trim()} onClick={()=>{const item=term.trim()+(phrase.trim()?' → '+phrase.trim():'');save('names',[...new Set([...local.names,item])]);set('');expand('')}}>Add term</Btn></div></details>
 <details className="pref-more"><summary>Local speech models</summary>
 {['English','Multilingual'].map(m=><Row title={m} note={local.models.includes(m)?'Installed in preview':'Available'} key={m}><Btn kind="text" onClick={()=>local.models.includes(m)?remove('models',m):save('models',[...local.models,m])}>{local.models.includes(m)?'Remove':'Try download'}</Btn></Row>)}</details>
 </Group>
 {device==='desk'&&<><Group name="When a call starts">
 {Object.keys(local.calls).map(app=><Pick key={app} title={app} value={local.calls[app]} set={v=>save('calls',{...local.calls,[app]:v})} options={['Ask me','Never']}/>)}
 </Group>
 <Group name="Remembered voices">
 <Pref title="Remember the voices I name" note="Ask for consent before saving a voice." id="remember"/>
 {local.speakers.map(name=><Row title={name} key={name}><Btn kind="text" onClick={()=>remove('speakers',name)}>Forget</Btn></Row>)}</Group></>}
 <small>Sample devices only. This preview uses no microphone or audio files.</small></div>
}

export function Keys(){
 const {local,save}=usePreferences()
 const [editing,set]=useState(''),[error,report]=useState('')
 function capture(e){
  if(['Tab','Escape'].includes(e.key))return
  e.preventDefault();e.stopPropagation()
  if(['Control','Alt','Shift','Meta'].includes(e.key))return
  const key=[e.metaKey&&'⌘',e.ctrlKey&&'Ctrl',e.altKey&&'Alt',e.shiftKey&&'Shift',e.code==='Space'?'Space':e.key.toUpperCase()].filter(Boolean).join('+')
  if(Object.entries(local.keys).some(([id,k])=>k===key&&id!==editing))return report('Already assigned to another action.')
  save('keys',{...local.keys,[editing]:key});set('');report('')
 }
 return <div className="settings-rows">
 <Group name="Desktop shortcuts">
 {Object.entries(local.keys).map(([name,k])=><Row title={name} key={name}><button className="btn outline" aria-label={'Change '+name} onKeyDown={editing===name?capture:undefined} onClick={()=>{set(editing===name?'':name);report('')}} onBlur={()=>{set('');report('')}}>{editing===name?'Press keys…':k}</button></Row>)}
 {error&&<small role="alert">{error}</small>}</Group>
 <Group name="Inside Togle">
 {[[keyName+' K','Search and commands'],['Alt G','Ask Geni'],['Alt 1–6','Today, Tasks, Sessions, Inbox, Calendar, Devices'],['Esc','Close panel or leave focus mode'],[keyName+' Shift P','Commands in terminal'],[keyName+' Shift D','Split right'],[keyName+' Shift E','Split down'],[keyName+' Shift M','Focus terminal'],[keyName+' Shift F','Find in terminal'],['↑ / ↓','Command history']].map(([key,name])=><Row key={key} title={name}><kbd>{key}</kbd></Row>)}
 </Group><small>Desktop key assignments are simulated. Browser shortcuts may take precedence.</small></div>
}

export function Updates(){
 const {local,save}=usePreferences()
 const {device}=useDesk()
 return <div className="settings-rows"><Group name="Software updates">
 <Row title={device==='phone'?'Togle for Android':'Togle Native Dev'} note="Astra · Preview build"><I n="checkCircle"/></Row>
 <Pref title="Install updates" options={device==='phone'?['Ask me','Automatically']:['On quit','When idle','Ask me']} id="updates"/>
 <Row title="Update check" note={local.checked?'Up to date in this preview.':'No checks yet.'}><Btn kind="soft" onClick={()=>save('checked',true)}>{local.checked?'Check again':'Check now'}</Btn></Row>
 </Group><small>Checking here simulates a result. Your installed app stays open.</small></div>
}
