import {UpdateState,Scripts} from './roadmap-tools.jsx'
import {setMeetingAI} from './live.js'
import {AccountPlan} from './plans.jsx'
import {hasPro} from './plans.js'
import {microphoneChoices,connectStudio,signIn} from './access.js'
import {validSkill} from './assistant-commands.js'
import {Vocabulary,SpeechPreview} from './speech.jsx'
import {geniHost,geniAccess,selectAssistant,assistantProfile} from './host-geni'
import {accounts} from './model'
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
 const {s,theme,setTheme,device}=useDesk()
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
 <Pref title="Task notifications" note={'On '+s.devices[device==='phone'?'phone':'pc'].name} id="alerts"/>
 <Switch title="Show task details" note={local.capture?'Hidden while capture protection is on.':'Include a short preview in alerts.'} value={!local.capture&&local.alerts&&local.preview} disabled={local.capture||!local.alerts} set={v=>save('preview',v)}/>
 </Group>
 </div>
}

export function Account({open}){
 const {shared}=usePreferences()
 const {s,device,change,show}=useDesk()
 return <div className="settings-rows">
 <div className="block"><Row title="Alex Morgan" mark={<Avatar who="alex" size={36}/>} note={shared.signedIn?'alex@northstar.example · Togle account':'Signed out in preview'}>
 {device==='desk'&&(shared.signedIn?<Confirm name="Sign out" action="Sign out of device group" onClick={()=>change(d=>signIn(d,device,false))}/>:<Btn kind="soft" onClick={()=>change(d=>signIn(d,device,true))}>Sign in</Btn>)}</Row>
 {device==='desk'&&<small>{hasPro(s)?'Signing out stops managed remote access and report sync. Local work stays here.':'Your sessions, schedules and history work without signing in.'}</small>}</div>
 <AccountPlan/>
 <Group name="Live meeting AI">
 {device==='desk'?<>
 <Row mark={<I n="mic" s={19}/>} title={s.liveAI?s.liveAI.name+' · '+s.liveAI.label:'No AI account connected'} note={s.call?'Finish live support to change this connection.':s.liveAI?'Sample connection for live transcription and private answers.':'Try OpenAI for live support. No credentials are collected.'}>
 {!s.call&&(s.liveAI?<Confirm name="Disconnect" action="Disconnect live AI" onClick={()=>change(d=>setMeetingAI(d,device,false))}/>:<Btn kind="soft" onClick={()=>change(d=>setMeetingAI(d,device,true))}>Use sample account</Btn>)}
 </Row>
 <Row title="Everyday Geni" note="Chat, task planning, replies and meeting prep use CLI profiles."><Btn kind="text" onClick={()=>open('geni')}>Geni settings</Btn></Row>
 </>:<Row title="On your desktop" note="Manage live support and its AI account on your computer. Your phone can see shared recaps."/>}
 </Group>
 <Group name="Togle Studio">
 {device==='desk'?<>
 {!hasPro(s)?<Row title="Togle Microphone" note="Clean up your microphone in Togle and call apps."><Btn kind="text" onClick={()=>show('plan',{feature:'studio'})}>Explore Studio</Btn></Row>:<>
 <Switch title="Connect Togle Studio" note="Use one cleaned microphone in Togle and call apps." value={shared.studio}
   disabled={!shared.studio&&(!s.studioReady||!s.live.pc)} set={value=>change(d=>connectStudio(d,device,value))}/>
  <Row title={s.studioReady&&s.live.pc?'Togle Microphone'+(shared.studio?' · Ready':' · Available'):'Togle Microphone unavailable'} mark={<I n="mic" s={19}/>}
   note={!s.live.pc?'Reconnect your computer to check the microphone.':!s.studioReady?'Check the signed Togle Audio driver in Studio. Use a physical microphone in the meantime.':shared.studio?'Choose a physical mic in Studio. Select Togle Microphone as the input in your call app.':'Connect Studio to add its input to Voice & meetings. Speakers stay unchanged.'}>
   <Btn kind="text" onClick={()=>open('voice')}>Voice & meetings</Btn>
  </Row>
  <Pref shared title="Mention Togle Studio" id="studioTips" note="Suggest Studio when it could improve microphone sound."/>
  </>}
  <small>Simulated setup · No audio devices or drivers are installed.</small>
 </>:<Row title="Desktop microphone" note="Manage Togle Studio on the computer that handles your calls."/>}</Group></div>
}

export function Assistant({open}){
 const {s,device,change}=useDesk()
 const host=geniHost(s,device)
 const profile=assistantProfile(s,host)
 const options=s.profiles.filter(p=>p.host===host&&!p.hidden).map(p=>[p.id,p.tool+' · '+accounts[p.account].name])
 const shared=s.assistants[host]
 const saveShared=(key,value)=>change(d=>{d.assistants[host][key]=value})
 const [key,setKey]=useState(''),[text,setText]=useState('')
 if(device==='phone'){
  const access=geniAccess(s,device)
  return <div className="settings-rows">
   <div className="block">
    <Row mark={<I n={s.devices[host].icon} s={19}/>} title={s.devices[host].name} note={access==='online'?'Connected to Geni':access==='offline'?'Computer offline':'Access off'}/>
    {access==='online'&&<>
     <Row title="Assistant" note={shared.name||'Geni'}/>
     <Row title="Normal Geni CLI" note={profile?.tool}/>
     <Row title="AI suggestions" note={shared.suggestions?'On':'Off'}/>
     <Row title="Skills" note={shared.skills.map(skill=>'/'+skill.name).join(', ')||'None'}/>
    </>}
   </div>
   <p>Geni runs on {s.devices[host].name}. Manage its settings there. Choose another computer from the top of Ask Geni.</p>
   <Btn kind="soft" icon="both" onClick={()=>open('devices',host)}>Device access</Btn>
  </div>
 }
 const valid=validSkill(key,shared.skills)&&text.trim()
 return <div className="settings-rows">
 <div className="block">
 <Row mark={<Orb s={27}/>} title="Assistant name" note="Used in your conversation."><input aria-label="Assistant name" className="short-input" maxLength={26} value={shared.name} onChange={e=>saveShared('name',e.target.value)} onBlur={()=>saveShared('name',shared.name.trim()||'Geni')}/></Row>
 <Pick title="Normal Geni CLI" note="Each profile keeps its own chat history on this computer." value={shared.profile} options={profile?options:[[shared.profile,'Unavailable'],...options]} set={id=>change(d=>selectAssistant(d,host,id))}/>
 <Switch title="Geni on this desktop" note="Also controls availability on linked phones." value={shared.enabled} set={v=>saveShared('enabled',v)}/>
 <Switch title="AI suggestions" note="Show suggestions in normal conversations." value={shared.suggestions} set={v=>saveShared('suggestions',v)}/>
 <Switch title="Remember preferences" value={shared.memory} set={v=>saveShared('memory',v)}/>
 {shared.memory&&shared.memories.map(m=><Row key={m} title={m} note={shared.scopes?.[m]||'Everywhere'}><Btn kind="text" onClick={()=>change(d=>{
  const owner=d.assistants[host]
  owner.memories=owner.memories.filter(x=>x!==m)
  if(owner.scopes)delete owner.scopes[m]
 })}>Forget</Btn></Row>)}
 </div>
 <Group name="Live meeting">
 <Row title="Live meeting AI" note={s.liveAI?s.liveAI.name+' · '+s.liveAI.label:'No connection'}><Btn kind="text" onClick={()=>open('account')}>Manage</Btn></Row>
 <Pref title="Show live suggestions" id="liveHints" note="Offer a question based on the current discussion."/>
 <Pref title="Show speaker names" id="speakerNames"/>
 <Row title="Microphone, transcription & calls"><Btn kind="text" onClick={()=>open('voice')}>Voice & meetings</Btn></Row>
 </Group>
 <Group name="Skills">
 {shared.skills.map(item=><Row key={item.name} title={'/'+item.name} note={item.text}><Btn label={'Remove /'+item.name} icon="smallX" onClick={()=>saveShared('skills',shared.skills.filter(x=>x!==item))}/></Row>)}
 <details className="pref-more"><summary>New skill</summary><div className="rows">
 <Field title="Shortcut"><input placeholder="brief" value={key} maxLength={35} onChange={e=>setKey(e.target.value.toLowerCase().replace(/^\//,''))}/></Field>
 <Field title="Request"><textarea rows="2" value={text} onChange={e=>setText(e.target.value)}/></Field>
 {key&&!validSkill(key,shared.skills)&&<small role="status">Choose a unique shortcut. Built-in commands are reserved.</small>}
 <Btn kind="soft" disabled={!valid} onClick={()=>{saveShared('skills',[...shared.skills,{name:key,text:text.trim()}]);setKey('');setText('')}}>Save skill</Btn></div></details>
 </Group>
 <Group name="Workspaces & access">
 <Row title="Work and Personal" note="Each account uses its own agent and tools."><Btn kind="text" onClick={()=>open('accounts')}>Connected tools</Btn></Row>
 <Pref shared title="Worker access" note="Email replies and calendar invitations need your review." id="worker" options={['Ask first','Read only']}/>
 <Row title="Phone access"><Btn kind="text" onClick={()=>open('devices')}>Devices</Btn></Row>
 </Group></div>
}

export function TerminalSettings(){
 const {local,save}=usePreferences()
 const {go}=useDesk()
 return <div className="settings-rows">
 <Group name="Tasks">
 <Pref title="Sort tasks by subject" id="bySubject" note="Group related items in your open tasks."/>
 </Group>
 <Group name="Terminal">
 <Row title="Text size" note="Only on this device"><div className="row"><Btn kind="outline" label="Smaller text" disabled={local.terminalSize<=11} onClick={()=>save('terminalSize',local.terminalSize-1)}>−</Btn><b>{local.terminalSize} px</b><Btn kind="outline" label="Bigger text" disabled={local.terminalSize>=21} onClick={()=>save('terminalSize',local.terminalSize+1)}>+</Btn></div></Row>
 <div className="type-preview" style={{fontSize:local.terminalSize}}><span>PS storefront&gt;</span> git status<br/>On branch build</div>
 </Group></div>
}

export function Voice(){
 const {device,s}=useDesk()
 const {local,save}=usePreferences()
 const [recent,keep]=useState([]),[consent,ask]=useState(false)
 const desktop=device==='desk'
 return <div className="settings-rows">
 <Group name="Voice & dictation">
 <Pref title="Microphone" id="microphone" options={microphoneChoices(s,device)}/>
 {desktop&&<Pref title="Use Togle Studio for meetings" id="studioMeetings" disabled={!!s.call||!local.studioMeetings&&!s.prefs.shared.studio}
  note={s.call?'Finish the current call before changing its input.':!s.prefs.shared.studio?'Connect Studio in Account & plan. Meetings using Studio pause if the input is lost.':'Open Togle Microphone for meetings. Replay stays off. Other apps keep their own settings.'}/>}
 <Pref title="Language" id="language" options={['Detect automatically','English','German','French','Spanish','Korean','Japanese','Mandarin']}/>
 <Row title={desktop?'Speech is heard on this computer':'Local preview'} note={desktop?'Audio stays local by default. Live meeting AI never enables online dictation here.':'Use sample text on this device. Desktop speech files and call settings stay on your computer.'}/>
 <Pref title="Clean up what I say" id="polish" note={local.polish?'Without a cleanup model or after eight seconds, keep the original words. This preview skips cleanup.':'Keep the original words and apply saved spellings and snippets.'}/>
 <Switch title="Keep recent dictations" value={local.keepRecent} set={on=>{save('keepRecent',on);if(!on)keep([])}} note="In this preview, keep up to 10 samples until you leave Voice settings."/>
 <Vocabulary {...{local,save}} group="names"/>
 <Vocabulary {...{local,save}} group="snippets"/>
 <SpeechPreview {...{local,desktop,recent,keep}}/>
 {desktop&&<details className="pref-more"><summary>Local speech models</summary>
 <Row title="Voice-enabled desktop" note="Parakeet recognizes 25 European languages. Whisper checks uncertain passages and handles other languages. The Rust app reads existing files. Install missing files under Settings → Voice in the released Togle app."/>
 <Row title="Online recognition is a separate choice" note="The native OpenAI option sends audio and bills your saved key. Astra reserves its connected AI account for live meetings."/>
 <Row title="Optional text cleanup" note="In the native app a connected model can receive words for punctuation and corrections. Audio and snippet contents stay out of cleanup."/>
 <Row title="Inserting text" note="Windows can type in other apps. macOS and Linux use fields inside Togle. The native tray holds the last 10 dictations until you quit."/>
 </details>}
 </Group>
 {desktop&&<><Group name="When a call starts">
 {Object.keys(local.calls).map(app=><Pick key={app} title={app} value={local.calls[app]} set={v=>save('calls',{...local.calls,[app]:v})} options={['Ask me','Never']}/>)}
 <small>A prompt never starts recording. Ask everyone before starting live support.</small>
 </Group>
 <Group name="Remembered voices">
 <Switch title="Remember the voices I name" note="Ask each person before saving their voice." value={local.remember} set={on=>on?ask(true):save('remember',false)}/>
 {consent&&<Row title="Do you have permission?" note="Permission to record a meeting does not include remembering a voice.">
 <div className="row"><Btn kind="text" onClick={()=>ask(false)}>Cancel</Btn><Btn kind="soft" onClick={()=>{save('remember',true);ask(false)}}>I have consent</Btn></div></Row>}
 {local.speakers.map(name=><Row title={name} key={name}><Btn kind="text" onClick={()=>save('speakers',local.speakers.filter(n=>n!==name))}>Forget</Btn></Row>)}</Group></>}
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
 <Scripts/>
 <Group name="Inside Togle">
 {[[keyName+' K','Search and commands'],['Alt G','Ask Geni'],['Alt 1–6','Today, Tasks, Sessions, Inbox, Calendar, Devices'],['Esc','Close panel or leave focus mode'],[keyName+' Shift P','Commands in terminal'],[keyName+' Shift D','Split right'],[keyName+' Shift E','Split down'],[keyName+' Shift M','Focus terminal'],[keyName+' Shift F','Find in terminal'],['%','Find an agent, folder or profile'],['Tab','Insert the selected mention'],['Shift Enter','New line in the agent prompt'],[keyName+' A','Select the whole draft'],['↑ / ↓','Suggestions or command history']].map(([key,name])=><Row key={key} title={name}><kbd>{key}</kbd></Row>)}
 </Group><small>Desktop key assignments are simulated. Browser shortcuts may take precedence.</small></div>
}

export function Updates(){
 const {local,save}=usePreferences()
 const {device}=useDesk()
 return <div className="settings-rows"><Group name="Software updates">
 <Row title={device==='phone'?'Togle for Android':'Togle Native Dev'} note="Astra · Preview build"><I n="checkCircle"/></Row>
 <Pref title="Install updates" options={device==='phone'?['Ask me','Automatically']:['On quit','When idle','Ask me']} id="updates"/>
 <Row title="Update check" note={local.checked?'Sample check complete.':'No checks yet.'}><Btn kind="soft" onClick={()=>save('checked',true)}>{local.checked?'Check again':'Check now'}</Btn></Row>
 {device==='desk'&&local.checked&&<UpdateState/>}
 </Group><small>Checking here simulates a result. Your installed app stays open.</small></div>
}
