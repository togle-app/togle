// Preview-only bindings. Keep the app's real navigation, settings, agent
// sessions and meeting history. Fail visibly if the source layout changes.
function bind(source,imports,...changes) {
  source=source.replaceAll('\r\n','\n')
  for (const [before,after] of changes) {
    if (!source.includes(before)) throw Error('Check the prototype binding for '+before)
    source=source.replace(before,after)
  }
  return imports?"import { "+imports+" } from '@preview/LinkedWork'\n"+source:source
}

export function navigation(code,id) {
  if (id.endsWith('/test/ui-fixture.cjs') && code.includes('fixture.savedTasks ??')) return bind(code,null,
    ['fixture.savedTasks ??','fixture.todos ?? fixture.savedTasks ??'])
  if (id.endsWith('/test/ui-fixture.cjs')) return bind(code,null,
    ["const todoItems = fixture.scenario === 'tasks' ?", "const todoItems = fixture.todos || (fixture.scenario === 'tasks' ?"],
    ["] : []\n  const todoView = ","] : [])\n  const todoView = "])
  // The local preview owns call visibility. It never authorizes native capture.
  if (id.endsWith('/renderer/src/geni/desktop.ts')) return bind(code,null,
    ['else if (plan) setOpen(false)',''])
  if (id.endsWith('/renderer/src/Shell.tsx') && code.includes('openUpdates(manager.view)')) {
    code=code.replace("place.id==='agents' && agentWaiting>0","false && agentWaiting>0")
    if (code.includes('<Todo onOpenTask=')) code=bind(code,null,
      ["import { Todo } from './Todo'","import { TaskWorkspace as Todo } from '@preview/TaskWorkspace'"],
      ['<Todo onOpenTask={openTask} onOpenCall={openMeeting} />',"<Todo openAgent={key=>openTask(key,{view:'session'})}/>"])
    return bind(code,'InboxCount,TaskCount,selectWork',
    ["{place.id === 'todo' && waiting > 0 && <span className=\"nav-count\" aria-label={`${waiting} waiting for you`}>{waiting}</span>}","{place.id==='todo' && <TaskCount/>}"],
    ["follow({page:'meeting',event:meeting.id})","selectWork(meeting.id); openMeeting(call.callKey)"],
    ["import { MeetingConsent } from './TellOthers'", "import { MeetingConsent } from '@preview/desktop-meetings'"],
    ["import { Inbox } from './Inbox'", "import { Inbox } from '@preview/LinkedWork'"],
    ["onClick={() => { if (place.id === 'meetings'", "onClick={() => { if (place.id === 'inbox' || (place.id === 'meetings' && view === 'meetings')) selectWork(); if (place.id === 'meetings'"],
    ["{place.id === 'inbox' && inboxCount > 0", "{place.id === 'inbox' && <InboxCount/>}{place.id === 'inbox' && false && inboxCount > 0"],
    ['openTask, openCall: openMeeting',"openInbox:()=>setView('inbox'), openTask, openCall: openMeeting"])
  }
  if (id.endsWith('/renderer/src/Shell.tsx')) return bind(code,'Inbox,InboxCount,WorkIcon,selectWork',
    ["import { MeetingConsent } from './TellOthers'", "import { MeetingConsent } from '@preview/desktop-meetings'"],
    ["'todo' | 'agents' | 'meetings'","'todo' | 'agents' | 'inbox' | 'meetings'"],
    ["label: 'To-do'","label: 'Tasks'"],
    ["{ id: 'meetings', label:", "{ id: 'inbox', label: 'Inbox', icon: 'inbox', title: 'Background agents and their updates' },\n  { id: 'meetings', label:"],
    ["onClick={() => { if (place.id === 'meetings'", "onClick={() => { if (place.id === 'inbox' || (place.id === 'meetings' && view === 'meetings')) selectWork(); if (place.id === 'meetings'"],
    ['<Icon name={place.icon as \'todo\'} size={16} />',"{place.id==='inbox'?<WorkIcon name=\"Inbox\"/>:<Icon name={place.icon as 'todo'} size={16} />}"],
    ["{place.id === 'todo' && waiting", "{place.id === 'inbox' && <InboxCount/>}{place.id === 'todo' && waiting"],
    ['openTask, openCall: openMeeting',"openInbox:()=>setView('inbox'), openTask, openCall: openMeeting"],
    ["{view === 'agents' && <Tasks", "{view === 'inbox' && <Inbox/>}\n          {view === 'agents' && <Tasks"])
  if (id.endsWith('/renderer/src/MeetingsPage.tsx')) {
    const first=code.indexOf('  if (calendar) return <MeetingAgenda')
    const end=code.indexOf('/** A call\'s own short menu',first)
    if (first<0 || end<first) throw Error('Check the meeting list bindings.')
    const frame=code.slice(0,first)+
      '  return <DesktopMeetings {...{list,query,setQuery,openId,setOpenId,liveId,onOpenLive,onWriteDown}}>{archive}</DesktopMeetings>\n}\n\n'+code.slice(end)
    return bind(frame,null,
      ["import { MeetingAgenda } from './MeetingAgenda'", "import { DesktopMeetings,meetingForCall } from '@preview/desktop-meetings'"],
      ['if (open) return <MeetingDetail', 'if (open && !meetingForCall(open)) return <MeetingDetail'],
      ['!calendar && !results.length','false && !results.length'],
      ['!calendar && !rows.length','false && !rows.length'])
  }
  if (id.endsWith('/renderer/src/LiveCall.tsx')) return bind(code,null,
    ["import { CallAudioControl, LiveTools } from './geni/Live'", "import { CallAudioControl } from './geni/Live'\nimport { LiveTools } from '@preview/desktop-meetings'"])
  if (id.endsWith('/renderer/src/WorkLinks.tsx') && !code.includes('taskAssignment(')) return bind(code,null,
    ['view.todos.filter(t => !t.done &&', "view.todos.filter(t => (source.kind!=='session' || !t.task) && !t.done &&"])
  if (id.endsWith('/renderer/src/Tasks.tsx')) {
    // Keep the agent browser, usage, session controls, and terminal layout in
    // place. Chat is reached through a linked task in the Tasks tab only.
    const split=code.includes('function TaskDestinationButton(')
    if (code.includes('const hasDetail =')) code=bind(code,null,
      ["useTodo({active:section==='todo'","useTodo({active:false"],
      ["if (!focus || focus.seq === focusTaken)","if (section==='todo' || !focus || focus.seq === focusTaken)"])
    const base=bind(code,'SessionTask,OpenTask,IfUnlinked',
      ["<LinkTask source={{kind:'session',id:task.key}} create={false}/>",
        "<IfUnlinked sessionKey={task.key}><LinkTask source={{kind:'session',id:task.key}} create={false}/></IfUnlinked>"],
      ['<h2 title={task.title}>{task.title}</h2>','<h2 title={task.title}>{task.title}</h2><SessionTask sessionKey={task.key}/>'],
      ['{onView && <'+(split?'TaskDestinationButton':'TaskViewSwitch')+' terminal={terminal} onChange={onView} />}',
       '<OpenTask sessionKey={task.key} device={device}/>'],
      ['function TaskSessionControls({ task, blocked, onYolo, terminal, onView }:',"function TaskSessionControls({ task, blocked, onYolo, terminal, onView, device='work' }:"],
      ['<TaskSessionControls task={task} blocked={!canAct || !!busy}', '<TaskSessionControls device={device.device} task={task} blocked={!canAct || !!busy}'])
    if (!split) return bind(base,null,["view={views.of(detail.task.key,!detail.task.mine)}","view=\"session\""])
    const render='  return (\n    <div className={`tasks ${'+(code.includes('const hasDetail =')?'hasDetail':'selected')
    return "import { TaskWorkspace } from '@preview/TaskWorkspace'\n"+bind(base,null,
      [render,"  if (section==='todo') return <TaskWorkspace openAgent={openAgent} focus={focus}/>\n"+render])
  }
  if (id.endsWith('/mobile/src/Session.tsx')) {
    const source=code.replaceAll('\r\n','\n')
      .replace('void Linking.openURL(app.url)','void Promise.resolve()')
    const start=source.indexOf(source.includes('<ReviewHeader review=') ? '{review && !terminalShown ? <ReviewHeader' : '<SessionBar host=')
    const end=source.indexOf(source.includes('const signInCard =') ? '{!showDecision && signInCard}' : '{app && pending && !host.updateRequired',start)
    if (start<0 || end<start) throw Error('Check the phone terminal binding.')
    return "import { PhoneSession } from '@preview/PhoneTerminal'\n"+source.slice(0,start)+
      '<PhoneSession key={sessionKey} {...{task,host,onBack,details,onTerminal}} terminalShown={active} unavailable={terminal} status={<StatusPill task={task} online={host.online} active={active} announce />}/>\n        '+
      source.slice(end)
  }
  if (id.endsWith('/mobile/src/Workspace.tsx') && code.includes('WorkProvider')) {
    const split=code.includes('const sessionTab =')
    const linked=code.includes('const counts = taskBadges(')
    const original=code.replaceAll('\r\n','\n')
    const start=original.indexOf('<ListPage narrow tasks>')
    const endList=original.indexOf('</ListPage>',start)
    if (start<0 || endList<start) throw Error('Check the mobile task page binding.')
    const replaced=original.slice(0,start)+'<TaskWorkspace mobile actions={todos} waiting={waiting} devices={devices} onOpen={openSession} active={tab===\'Tasks\' && !detail}/>'+original.slice(endList+'</ListPage>'.length)
    let source="import { TaskWorkspace } from '@preview/TaskWorkspace'\n"+replaced
    // The preview's own task records decide which agent belongs to a task.
    if (linked) source=bind(source,null,["const visibleSession = !!drawn && !!host && (tab!=='Tasks' || !!review);",
      "const visibleSession = !!drawn && !!host;"])
    if (split) source=bind(source,null,
      ["const activeSession = sessionTab &&","const activeSession = tab === 'Agents' &&"],
      ["destination: 'Tasks' | 'Agents' = 'Tasks'","destination: 'Tasks' | 'Agents' = 'Agents'"])
    else source=bind(source,null,["const chatClient = client.current;", "const showTasks=next=>{closeSession(); setTab(next==='devices'?'Agents':'Tasks')};\n  const chatClient = client.current;"])
    const first=source.indexOf('<Pane active={tab === \'Meetings\'')
    const end=source.indexOf('{detail && tools',first)
    if (first<0 || end<first) throw Error('Check the phone meetings bindings.')
    return bind(source.slice(0,first)+
      "<Pane active={tab === 'Meetings'} full>{tab==='Meetings' && <Meetings/>}</Pane>\n        "+
      source.slice(end),'InboxCount,TaskCount,usePhoneNavigation,selectWork',
      linked ? ["{(name==='Tasks' && counts.waiting>0 || name==='Agents' && counts.agentWaiting>0) && (","{name==='Tasks' && <TaskCount mobile/>}{false && ("] :
      split ? ["{name === 'Tasks' && waiting.length > 0 && (","{name==='Tasks' && <TaskCount mobile/>}{false && ("]
        : ["{name === 'Ask Geni' ? <GeniMark status=", "{name==='Tasks' && <TaskCount mobile/>}{name === 'Ask Geni' ? <GeniMark status="],
      ["import { Inbox } from './Inbox';","import { Inbox } from '@preview/LinkedWork'\nimport { Meetings,focusMeetingInput } from '@preview/Meetings'"],
      ['const chatClient = client.current;', 'usePhoneNavigation({devices,openSession,setTab,showTasks,desktop});\n  const chatClient = client.current;'],
      [linked?"if ((name==='Tasks' || name==='Agents') && (tab===name || (name==='Tasks' && !review))) closeSession();":
       split?"if ((name === 'Tasks' || name === 'Agents') && tab === name) closeSession();":"if (name === 'Agents' && tab === name) closeSession();",[
        "if (name==='Ask Geni' && tab==='Meetings' && focusMeetingInput()) return;",
        "if (name==='Inbox' || name==='Meetings') selectWork();",
        "if (name==='Tasks' && tab===name) window.parent.preview.phone.navigate('tasks');",
        "if ((name === 'Tasks' || name === 'Agents') && tab === name) closeSession();"
      ].join('\n')],
      ["{name === 'Inbox' && linked && inboxCount > 0", "{name==='Inbox' && <InboxCount mobile/>}{name === 'Inbox' && false && inboxCount > 0"])
  }
  if (id.endsWith('/mobile/src/Workspace.tsx')) return bind(code.replaceAll("'To-do'","'Tasks'"),
    'Inbox,InboxCount,WorkIcon,usePhoneNavigation,selectWork',
    ['type Tab =', "import { Meetings,focusMeetingInput } from '@preview/Meetings'\ntype Tab ="],
    ["type Tab = 'Agents' | 'Tasks' | 'Ask Geni'","type Tab = 'Agents' | 'Tasks' | 'Inbox' | 'Meetings' | 'Ask Geni'"],
    ['const chatClient = client.current;', 'usePhoneNavigation({devices,openSession,setTab,closeSession,desktop});\n  const chatClient = client.current;'],
    ["<Pane active={tab === 'Ask Geni'} full>", [
      "<Pane active={tab === 'Inbox'} full><Inbox active={tab === 'Inbox'}/></Pane>",
      "<Pane active={tab === 'Meetings'} full>{tab==='Meetings' && <Meetings/>}</Pane>",
      "<Pane active={tab === 'Ask Geni'} full>"
    ].join('\n        ')],
    ["if (name === 'Agents' && tab === name) closeSession();",[
      "if (name==='Ask Geni' && tab==='Meetings' && focusMeetingInput()) return;",
      "if (name === 'Agents' && tab === name) closeSession();",
      "if (name==='Inbox' || name==='Meetings') selectWork();"
    ].join('\n')],
    ["['Tasks', 'Agents', 'Ask Geni']", "['Tasks', 'Agents', 'Inbox', 'Meetings', 'Ask Geni']"],
    ["{name === 'Ask Geni' && tab !== name", "{name==='Inbox' && <InboxCount mobile/>}{name === 'Ask Geni' && tab !== name"],
    ["{name === 'Ask Geni' ? <GeniMark", "{name === 'Inbox' || name === 'Meetings' ? <WorkIcon name={name} size={19} color={tab===name?colors.accent:colors.muted}/> : name === 'Ask Geni' ? <GeniMark"])
  return code
}
