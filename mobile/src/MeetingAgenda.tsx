import React, {useEffect, useLayoutEffect, useRef, useState} from 'react';
import {PromptTitle, StickyMessages, StickyTurn, useTurnScroll} from './StickyTurn';
import {Animated, BackHandler, Keyboard, Pressable, ScrollView, Text, TextInput, View} from 'react-native';
import {calendarName, GENI_TEXT_LIMIT, geniDate, type GeniEvent} from '../../src/shared/geni';
import {displayState} from '../../src/shared/geni-client';
import {agendaGroups, briefPrompt, calendarLabel, calendarNotice, clock, dayLabel, dayOf, editMeeting, eventStatus, happeningOn,
  newEvent, offset, range, visibleEvents, week, type CalendarRoute} from '../../src/shared/calendar';
import {chosenSources, filterSources, meetingSources, sourceCount, sourceEdit, sourceFilterFor, sourceIds,
  sourceLabel, sourceLimit, type SourceFilter} from '../../src/shared/meeting-sources';
import {Button, Sheet, useGutter, useKeyboardSpace, usePageTitle, useTheme} from './ui';
import {Card, Chip, Field, Glyph, Item, Tip, g, useGeni} from './geni/Common';
import {MessageActions} from './geni/Chat';
import {MeetingEditor} from './geni/Meetings';
import {LinkTask, useWork, WorkNotice} from './Work';

type Open = (route:CalendarRoute) => void;

function Week({day,choose}:{day:string;choose(day:string):void}) {
  const {view} = useGeni();
  const {s,colors} = useTheme();
  const events = visibleEvents(view);
  const today = dayOf(view.now,view.zone);
  const month = new Date(day+'T12:00Z').toLocaleDateString(undefined,{month:'long',year:'numeric',timeZone:'UTC'});
  return <View style={g.tight}>
    <View style={g.row}>
      <Glyph icon="left" label="Previous week" onPress={()=>choose(offset(day,-7))}/>
      <Text style={[s.title,s.grow]}>{month}</Text>
      <Chip label="Today" active={day===today} onPress={()=>choose(today)}/>
      <Glyph icon="right" label="Next week" onPress={()=>choose(offset(day,7))}/>
    </View>
    <View style={{flexDirection:'row'}}>
      {week(day).map(value=>{
        const selected = value===day;
        const date = new Date(value+'T12:00Z');
        const count = events.filter(e=>!e.cancelled && happeningOn(e,value,view.zone)).length;
        const accent = selected || value===today;
        return <Pressable key={value} accessibilityRole="button"
          accessibilityLabel={date.toLocaleDateString(undefined,{dateStyle:'long',timeZone:'UTC'})+', '+count+(count===1?' meeting':' meetings')}
          accessibilityState={{selected}} onPress={()=>choose(value)}
          style={{flex:1,alignItems:'center',borderRadius:13,paddingVertical:6,gap:3,backgroundColor:selected?colors.tint:undefined}}>
          <Text style={s.meta} numberOfLines={1}>{date.toLocaleDateString(undefined,{weekday:'short',timeZone:'UTC'})}</Text>
          <Text style={[s.title,accent && {color:colors.accent}]}>{date.getUTCDate()}</Text>
          <View style={{height:5,width:5,borderRadius:3,backgroundColor:count?colors.accent:undefined}}/>
        </Pressable>;
      })}
    </View>
  </View>;
}

function Calendars({close}:{close():void}) {
  const {view,state,client} = useGeni();
  const {s} = useTheme();
  const toggle = (calendar:GeniEvent['calendar'],hidden=false) => <Chip
    label={(hidden?'Show ':'Hide ')+calendarName(calendar)} disabled={state.busy}
    onPress={()=>void client.change({op:'calendar-visibility',calendar,hidden:!hidden})}/>;
  return <View style={g.stack}>
    <Text style={s.h2}>Calendars</Text>
    <Tip>Add a calendar from an agent profile in Meetings on {view.host}. Hidden calendars still count toward availability.</Tip>
    {toggle('local',view.localHidden)}
    {view.calendars.map(row=><Card key={row.id}>
      <Text style={s.title}>{row.agent ? row.account : calendarName(row.id)}</Text>
      <Text style={s.secondary}>{row.agent ? row.agent.automatic ? 'Read only · Every 30 minutes' : 'Read only · Manual checks' :
        row.connected?row.account || 'Connected':'Not connected'}</Text>
      {!!row.syncedAt && <Text style={s.meta}>Last synced {geniDate(row.syncedAt,view.zone)}</Text>}
      {!!row.error && <Tip warn>{row.error}</Tip>}
      {(row.connected || !!row.agent) && <View style={g.wrap}>
        {row.connected && toggle(row.id,row.hidden)}
        <Chip label={row.agent?.checking ? 'Checking…' : row.agent ? 'Check now' : 'Sync '+calendarName(row.id)}
          disabled={state.busy || row.agent?.checking}
          onPress={()=>void client.change({op:'sync',calendar:row.id})}/>
      </View>}
    </Card>)}
    <WorkNotice/>
    <Button primary title="Done" onPress={close}/>
  </View>;
}

function Sources({event,filter,done}:{event:GeniEvent;filter?:SourceFilter;done():void}) {
  const {view,state,client} = useGeni();
  const {s} = useTheme();
  const available = meetingSources(view,event);
  const [original] = useState(event.version);
  const [versions] = useState(()=>new Map(available.map(row=>[row.id,row.version])));
  const [search,find] = useState('');
  const [kind,choose] = useState<SourceFilter>(filter ?? 'all');
  const [keys,set] = useState(()=>sourceIds(event));
  const [review,show] = useState(false);
  const relevant = filterSources(available,kind,search,event.title);
  const selected = available.filter(row=>keys.includes(row.id));
  const add = relevant.filter(row=>!keys.includes(row.id));
  const problem = original!==event.version || selected.some(row=>versions.has(row.id) && versions.get(row.id)!==row.version) ?
    'The meeting or an agent changed. Reopen sources to review the latest summaries.' :
    selected.length!==keys.length ? 'Remove unavailable sources.' : sourceLimit(selected);
  const busy = state.busy || !!state.pending || !!problem;
  const remove = (id:string) => set(keys.filter(k=>k!==id));
  const save = async () => {
    if (busy) return;
    const result = await client.change(sourceEdit(event,selected),view.epoch,true);
    if (result && client.get().view?.context===view.context && client.get().event===event.id) done();
  };
  return <View style={g.stack}>
    <Text style={s.h2}>Meeting sources</Text>
    <Text style={s.meta}>{calendarLabel(event.calendar,view,view.host)} · {event.title}</Text>
    <View style={g.wrap}>
      <Chip label="Browse" active={!review} onPress={()=>show(false)}/>
      <Chip label={'Selected ('+keys.length+')'} active={review} onPress={()=>show(true)}/>
      {!!keys.length && <Chip label="Clear all" onPress={()=>set([])}/>}
    </View>
    {review ? <>
      {!keys.length && <Text style={s.secondary}>Only the invitation goes to Geni.</Text>}
      {keys.map(id=>{
        const item=selected.find(row=>row.id===id);
        return <Card key={id}>
          <View style={g.row}>
            <Text style={[s.title,s.grow]}>{item?.title || 'Unavailable source'}</Text>
            <Glyph label={'Remove '+(item?.title || 'unavailable source')} icon="close" onPress={()=>remove(id)}/>
          </View>
          {item && <><Text style={s.meta}>{item.detail}</Text><Text selectable style={s.text}>{item.summary}</Text></>}
        </Card>;
      })}
    </> : <>
      <Field label="Search sources" value={search} onChangeText={find} placeholder="Agent, project or email" autoCorrect={false}/>
      <View style={g.wrap}>
        {(['all','coding','email','slack','jira','github'] as SourceFilter[])
          .filter(f=>f==='all'||available.some(row=>row.kind===f)).map(f=>
            <Chip key={f} active={f===kind} label={sourceLabel(f)} onPress={()=>choose(f)}/>)}
      </View>
      {!relevant.length && <Tip>{available.length?'No matching sources.':event.calendar!=='local'?
        'Check the allowed agent profiles on '+view.host+'.':'Open an agent or run an Inbox check first.'}</Tip>}
      {(!!search.trim() || kind!=='all') && !!add.length && !sourceLimit([...selected,...add]) &&
        <Chip label={'Add all '+add.length} onPress={()=>set([...keys,...add.map(row=>row.id)])}/>}
      {relevant.map(row=>{
        const checked=keys.includes(row.id);
        return <Item key={row.id} selected={checked} title={row.title} detail={row.detail}
          disabled={!checked && !!sourceLimit([...selected,row])}
          onPress={()=>checked?remove(row.id):set([...keys,row.id])}/>;
      })}
    </>}
    {!!problem && <Tip warn>{problem}</Tip>}
    <WorkNotice/>
    <Text style={s.secondary}>Geni can use these summaries only for this meeting.</Text>
    <Button primary title={!review && keys.length?'Review selection':event.brief?'Update brief from sources':'Prepare from sources'}
      disabled={busy && (review || !keys.length)} onPress={()=>!review && keys.length?show(true):void save()}/>
  </View>;
}

function Meeting({event,open,back,prepare}:{event:GeniEvent;open:Open;back():void;prepare():void}) {
  const {view,client,state} = useGeni();
  const work = useWork()!;
  const {s,colors} = useTheme();
  const gutter = useGutter();
  const log = useRef<React.ComponentRef<typeof ScrollView>>(null);
  const bottom = useRef(false);
  const {pin, scrollProps} = useTurnScroll(event.id,bottom);
  const sources = sourceIds(event);
  const stale = chosenSources(meetingSources(view,event),event).length!==sources.length;
  const ready = displayState(view)==='online';
  const same = state.mode==='meeting' && state.event===event.id;
  const messages = same ? state.messages : [];
  const pending = same ? state.pending : undefined;
  const active = !event.live && !event.cancelled;
  const future = active && !event.past;
  const pick = (filter?:SourceFilter) => open({mode:'sources',event:event.id,version:event.version,filter});
  const editable = future && !event.readOnly && !view.paused;
  function submit() {
    if (!same || !ready || !active || pending || !state.draft.trim()) return;
    const filter = sourceFilterFor(state.draft);
    if (filter && future) {client.setDraft('');pick(filter);return;}
    bottom.current = true;
    void client.ask(state.draft);
  }
  return <View style={[s.fill,{paddingHorizontal:gutter}]}>
    <View style={g.row}>
      <Glyph label="Back to meetings" icon="left" onPress={back}/>
      <View style={g.leading}>
        <Text style={s.title} numberOfLines={2}>{event.title}</Text>
        <Text style={s.meta}>{event.start?dayLabel(event.start,view)+' · '+range(event,view):'Unscheduled'}</Text>
      </View>
      {editable && <Chip label={event.start?'Edit':'Schedule'} onPress={()=>open(editMeeting(event,'edit',
        event.start?event:{...event,start:newEvent(view).start}))}/>}
    </View>
    <Animated.ScrollView ref={log} style={s.fill} contentContainerStyle={[g.stack,{paddingVertical:14}]} keyboardShouldPersistTaps="handled"
      {...scrollProps} onContentSizeChange={()=>{if (bottom.current) log.current?.scrollToEnd({animated:false});}}>
      <Text style={s.meta}>{calendarLabel(event.calendar,view,view.host)} · {view.zone}</Text>
      {!!event.guests.length && <Text selectable style={s.secondary}>{['You',...event.guests].join(', ')}</Text>}
      {event.live && <Tip>This meeting is live. Open Togle on {view.host} for private live help.</Tip>}
      {event.cancelled && <Tip>This meeting is off the calendar. Your saved preparation is still here.</Tip>}
      {event.past && !event.recap && <Text style={s.secondary}>Only shared preparation is available here. Review private notes on {view.host}.</Text>}
      {!!event.recap && <>
        <Text style={s.section}>Shared recap</Text>
        <Text selectable style={s.text}>{event.recap.text}</Text>
      </>}
      {view.work?.suggestions.filter(row=>row.event===event.id).map(row=><View key={row.id} style={g.tight}>
        <Text style={s.text}>{row.text}</Text>
        <LinkTask source={{kind:'followup',id:row.id}}/>
      </View>)}
      {!!event.brief && <>
        <Text style={s.section}>Meeting brief</Text>
        <Text selectable style={s.text}>{event.brief.text}</Text>
      </>}
      {!event.brief && future && <Text style={s.text}>Prepare an agenda, check progress or decide what to ask.</Text>}
      {(event.brief?.stale || stale) && <Tip warn>Review the current sources before relying on this brief.</Tip>}
      {future && <View style={g.wrap}>
        <Chip label={sources.length?sourceCount(sources.length):'Add sources'} disabled={!ready || !!pending} onPress={()=>pick()}/>
        <Chip label={stale?'Review sources':event.brief?'Refresh brief':'Prepare brief'} disabled={!ready || !same || !!pending}
          onPress={()=>stale?pick():prepare()}/>
      </View>}
      <LinkTask source={{kind:'meeting',id:event.id}} create={false}/>
      <StickyMessages pin={pin} rows={messages.filter((m,i)=>m.text!==event.brief?.text &&
        !(m.text===briefPrompt && messages[i+1]?.text===event.brief?.text))}
        render={m=>m.role==='user' ? <PromptTitle key={m.id} text={m.text}/> : <View key={m.id} style={g.tight}>
          <Text style={s.meta}>{m.author || 'Geni'}</Text>
          <Text selectable style={s.text}>{m.text}</Text>
          <MessageActions message={m}/>
        </View>}/>
      {pending && <StickyTurn pin={pin} heading={<PromptTitle text={pending.text}/>} summary={pending.text} gap={10}>
        <Text style={s.secondary}>{pending.answer || 'Preparing…'}</Text>
      </StickyTurn>}
    </Animated.ScrollView>
    <WorkNotice/>
    {active && (ready ? <View style={[g.row,{paddingVertical:8}]}>
      <TextInput multiline maxLength={GENI_TEXT_LIMIT} editable={same} value={same?state.draft:''} onChangeText={client.setDraft}
        style={[s.field,s.grow,{maxHeight:128}]} placeholderTextColor={colors.muted}
        placeholder="Ask Geni about this meeting…" accessibilityLabel="Message Geni about this meeting"/>
      {pending ? <Glyph icon="stop" label="Stop Geni" onPress={client.stop}/> :
        <Glyph icon="send" label="Send to Geni" onPress={submit} disabled={!same || !state.draft.trim()}/>}
    </View> : <Button title="Set up Geni" onPress={()=>work.ask()}/>)}
  </View>;
}

function Cancel({event,back,done}:{event:GeniEvent;back():void;done():void}) {
  const {client,view,state} = useGeni();
  const {s} = useTheme();
  const [version] = useState(event.version);
  const stale = version!==event.version || event.readOnly || event.cancelled || event.past || event.live;
  const submit = async () => {
    if (stale || state.busy) return;
    const result = await client.change({op:'cancel-event',id:event.id,version,notifyGuests:event.guests.length?true:undefined});
    if (result && client.get().view?.context===view.context) done();
  };
  return <View style={g.stack}>
    <Text style={s.h2}>Cancel meeting</Text>
    <Text style={s.title}>{event.title}</Text>
    <Text style={s.secondary}>{calendarLabel(event.calendar,view,view.host)} · {event.start && geniDate(event.start,view.zone)}</Text>
    {!!event.guests.length && <Text selectable style={s.text}>Send cancellation to {event.guests.join(', ')}.</Text>}
    <Text style={s.secondary}>Your private preparation stays in Togle.</Text>
    {stale && <Tip warn>This event changed. Reopen it to review the current details.</Tip>}
    <WorkNotice/>
    <Button title="Keep meeting" onPress={back}/>
    <Chip label="Confirm cancellation" danger disabled={!!stale || state.busy} onPress={()=>void submit()}/>
  </View>;
}

export function MeetingAgenda() {
  const {view,client} = useGeni();
  const work = useWork()!;
  const {s} = useTheme();
  const heading = usePageTitle();
  const gutter = useGutter();
  const keyboard = useKeyboardSpace();
  const today = dayOf(view.now,view.zone);
  const [date,choose] = useState<string>();
  const day = date ?? today;
  const [query,search] = useState('');
  const [searching,show] = useState(false);
  const [dialog,display] = useState<CalendarRoute>();
  const [id,setId] = useState<string>();
  const event = visibleEvents(view).find(e=>e.id===id);
  const original = view.events.find(e=>e.id===dialog?.event);
  const target = work.destination?.page==='meeting' ? work.destination : undefined;
  const groups = agendaGroups(view,day,query);
  const notice = calendarNotice(view,query.trim() ? undefined : day);
  const connected = view.calendars.some(c=>c.connected);
  const close = () => display(undefined);
  const select = React.useCallback((row?:GeniEvent) => {
    Keyboard.dismiss();
    setId(row?.id);
    if (row?.start) choose(dayOf(row.start,view.zone));
    display(undefined);
    client.meeting(row?.id);
  },[client,view.zone]);
  function open(route:CalendarRoute) {
    const row = visibleEvents(view).find(e=>e.id===route.event);
    if (route.event && (!row || route.version!==undefined && row.version!==route.version))
      return client.error('This meeting changed or its calendar is hidden. Review Calendars and open it again.');
    if (route.mode==='agenda') {
      search('');show(false);select();choose(route.day);
    } else {
      if (row && row.id!==id) select(row);
      display(route.mode==='meeting'?undefined:route);
    }
  }
  // A sync may change the selected event while the user is editing. Only a new route should navigate.
  const navigate = React.useEffectEvent(open);
  useLayoutEffect(()=>{
    navigate(target?.route ?? (target?.event?{mode:target.sources?'sources':'meeting',event:target.event}:{mode:'agenda'}));
  },[target]);
  useEffect(()=>{
    if ((id && !event) || (dialog?.event && !original)) {
      select();
      client.tell('This meeting is no longer available.');
    }
  },[id,event,dialog?.event,original,client,select]);
  const inMeeting = !!event;
  useEffect(()=>{
    if (!inMeeting) return;
    const back=BackHandler.addEventListener('hardwareBackPress',()=>{select(); return true;});
    return ()=>back.remove();
  },[inMeeting,select]);
  const saved = (next:string) => {
    const current = client.get().view;
    if (!current || current.context!==view.context) return;
    const row = visibleEvents(current).find(e=>e.id===next);
    search('');show(false);select(row);
    if (!row) client.tell('Meeting saved. Show its calendar in Calendars to open it here.');
  };
  const prepare = () => {
    const active = client.get();
    if (active.event===id && active.mode==='meeting' && !active.pending && id) void client.ask(briefPrompt,{brief:true});
  };
  return <View ref={keyboard.ref} onLayout={keyboard.onLayout} style={[s.fill,{paddingBottom:keyboard.space}]}>
    {event ? <Meeting key={event.id} event={event} back={()=>select()} open={open} prepare={prepare}/> :
      <ScrollView style={s.fill} contentContainerStyle={[s.page,{paddingHorizontal:gutter}]} keyboardShouldPersistTaps="handled">
        <View style={g.row}>
          <Text accessibilityRole="header" style={[heading,s.grow]}>Meetings</Text>
          <Glyph icon="search" label="Search meetings" active={searching} onPress={()=>{show(!searching);search('');}}/>
          <Glyph icon="calendar" label="Manage calendars" disabled={view.paused} onPress={()=>open({mode:'calendars'})}/>
          <Glyph icon="plus" label="New meeting" disabled={view.paused} onPress={()=>open({mode:'new',draft:newEvent(view,day)})}/>
        </View>
        {searching ? <Field label="Search meetings" placeholder="Meeting, guest or brief" autoFocus value={query} onChangeText={search}/> :
          <Week day={day} choose={choose}/>}
        <WorkNotice/>
        <Text style={s.meta}>{view.host} · {view.zone}</Text>
        {!!notice && <Text style={s.secondary} accessibilityLiveRegion="polite">{notice}</Text>}
        {groups.map(group=><View style={g.tight} key={group.title}>
          <Text style={s.section}>{group.title}</Text>
          {group.rows.map(e=><Item key={e.id} title={e.title} divider onPress={()=>select(e)}
            detail={[e.start && (group.title==='Recent' || query?geniDate(e.start,view.zone):clock(e.start,view.zone)),
              calendarLabel(e.calendar,view),eventStatus(e)].filter(Boolean).join(' · ')}/>)}
        </View>)}
        {!notice && !groups.length && (connected || !!query) &&
          <Text style={s.secondary}>{query?'No matching meetings.':'No meetings on this day.'}</Text>}
        {!notice && !connected && <Button title="Connect calendar" onPress={()=>open({mode:'calendars'})}/>}
      </ScrollView>}
    {dialog && <Sheet onClose={close}>
      {dialog.mode==='calendars' ? <Calendars close={close}/> :
        dialog.mode==='sources' && original ? <Sources event={original} filter={dialog.filter} done={()=>{close();prepare();}}/> :
        dialog.mode==='cancel' && original ? <Cancel event={original} back={close} done={()=>select()}/> :
        dialog.mode==='new' || dialog.mode==='edit' && original ?
          <View style={g.stack}>
            <MeetingEditor key={dialog.mode+(original?.id ?? '')} initial={dialog.draft ?? original ?? newEvent(view,day)} event={original}
              saved={saved} cancel={original?()=>open(editMeeting(original,'cancel')):undefined}/>
            <WorkNotice/>
          </View> : <Tip>This meeting changed. Open it again.</Tip>}
    </Sheet>}
  </View>;
}
