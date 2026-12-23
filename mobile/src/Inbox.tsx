import React, {useEffect, useRef, useState} from 'react';
import {StickyMessages, useTurnScroll} from './StickyTurn';
import {Animated, BackHandler, Clipboard, ScrollView, Text, TextInput, View} from 'react-native';
import {geniDate, geniError, type GeniSnapshot} from '../../src/shared/geni';
import type {TeamAgent} from '../../src/shared/geni-team';
import {activeDiscussion, linkedTodo, memberName, taskLinks, teamStatus, type DiscussionTurn, type InboxItem} from '../../src/shared/work';
import {Button, useGutter, useKeyboardSpace, usePageTitle, useTheme} from './ui';
import {Card, Chip, Glyph, Item, g} from './geni/Common';
import {ConnectDesktop, LinkTask, useOpenSource, useWork, WorkNotice} from './Work';
import {Icon} from './icons';

function Discussion({view,member,item}:{view:GeniSnapshot;member:TeamAgent;item?:InboxItem}) {
  const work = useWork()!;
  const {client} = work.link!;
  const {s,colors} = useTheme();
  const open = useOpenSource();
  const keyboard = useKeyboardSpace();
  const gutter = useGutter();
  const {label,service,worker,schedule,status,problem:checkProblem,reviewed} = teamStatus(view,member);
  const thread = item?.id;
  const key = thread || member.id;
  const [draft,setDraft] = useState(() => client.inboxDraft(key));
  const [turns,setTurns] = useState<DiscussionTurn[]>();
  const [problem,setProblem] = useState('');
  const input = useRef<React.ComponentRef<typeof TextInput>>(null);
  const log = useRef<React.ComponentRef<typeof ScrollView>>(null);
  const bottom = useRef(true);
  const {pin, scrollProps} = useTurnScroll(key,bottom,30);
  const active = activeDiscussion(view,{member:member.id,thread});
  const checking = view.runs.find(r => r.teamId === member.id && !r.discussion &&
    ['working','sending','waiting','unknown'].includes(r.status) && !r.seen);
  const busy = !!work.state?.busy;
  const locked = !worker || busy || view.paused || !!active;
  const topic = item && {kind:'inbox' as const,id:item.id};
  const task = topic && linkedTodo(view,topic);
  const session = task && taskLinks(view,task).find(ref => ref.kind === 'session');
  const updates = view.work?.inbox.filter(row => row.member === member.id && !row.handled) ?? [];
  const latest = turns?.slice().reverse().find(turn => turn.role === 'update');
  const hasDraft = turns?.some(turn => turn.role === 'draft' && turn.at >= (latest?.at ?? 0));
  const change = (next:string) => setDraft(client.inboxDraft(key,next));
  useEffect(() => {
    let current = true;
    void client.discussion({member:member.id,thread}).then(rows => {
      if (current) {setTurns(rows);setProblem('');}
    },error => {if (current) {setTurns(undefined);setProblem(geniError(error));}});
    return () => {current=false;};
  },[client,member.id,thread,view.context,view.revision,item?.version,active?.status]);
  useEffect(() => {
    const listener = BackHandler.addEventListener('hardwareBackPress',() => {
      work.follow({page:'inbox'});
      return true;
    });
    return () => listener.remove();
  },[work]);
  const send = async (text=draft,reply=false) => {
    if (locked || !text.trim()) return;
    const result = await client.change({op:'inbox-ask',member:member.id,thread,text:text.trim(),draft:reply || undefined,version:item?.version},view.epoch,true);
    if (!result || client.get().view?.context !== view.context) return;
    bottom.current = true;
    if (!reply && client.inboxDraft(key) === text) change('');
  };
  const padding = {paddingHorizontal:gutter};
  return <View ref={keyboard.ref} onLayout={keyboard.onLayout} style={[s.fill,padding,{paddingBottom:keyboard.space}]}>
    <View style={g.row}>
      <Glyph label="Back to Inbox" icon="left" onPress={() => work.follow({page:'inbox'})}/>
      <View style={g.leading}>
        <Text style={s.title}>{label}</Text>
        <Text style={s.meta} numberOfLines={2}>{item?.title || status}</Text>
      </View>
      {schedule && <Glyph label="View schedule" icon="clock" onPress={() =>
        work.follow({page:'tasks',filter:'Scheduled',job:schedule.id})}/>}
    </View>
    <Animated.ScrollView style={s.fill} ref={log} accessibilityLabel="Conversation" keyboardShouldPersistTaps="handled"
      {...scrollProps} onContentSizeChange={() => {if (bottom.current) log.current?.scrollToEnd({animated:false});}}
      contentContainerStyle={[g.stack,{paddingVertical:12}]}>
      {!item && <View style={g.tight}>
        {updates.length ? updates.map(row => <Item title={row.title} key={row.id} icon="geniExternal"
          onPress={() => work.follow({page:'inbox',member:member.id,thread:row.id})}/>) :
          !checking && !checkProblem && <Text style={s.secondary}>{reviewed ?
            'No open updates. Ask a question or check for new activity.' :
            'Run the first check to see what needs your attention.'}</Text>}
        {!!checkProblem && !checking && <Text style={s.error} accessibilityRole="alert">{checkProblem}</Text>}
        <View style={g.wrap}>
          <Chip label={checking ? 'Checking…' : 'Run now'} icon="play" disabled={locked || !!checking}
            onPress={() => void client.change({op:'team-run',id:member.id},view.epoch,true)}/>
          {member.billing === 'api' && <Text style={s.meta}>Uses your API account.</Text>}
        </View>
      </View>}
      <StickyMessages rows={turns ?? []} pin={pin} render={turn => {
        const mine = turn.role === 'user';
        return <Card key={turn.id} tint={mine}>
          <View style={g.row}>
            <View style={g.leading}>
              <Text style={s.label}>{mine ? 'You' : turn.role === 'draft' ? 'Private draft' : service+' agent'}</Text>
              <Text style={s.meta}>{geniDate(turn.at,view.zone)}</Text>
            </View>
            {!mine && <>
              <Glyph label="Quote reply" icon="quote" onPress={() => {change('“'+turn.text.slice(0,800)+'”\n'+draft);input.current?.focus();}}/>
              <Glyph label="Copy" icon="copy" onPress={() => {
                try {Clipboard.setString(turn.text);client.tell('Copied to this phone.');}
                catch {client.error('Select the text to copy it.');}
              }}/>
            </>}
          </View>
          <Text style={s.text} selectable>{turn.text}</Text>
          {turn.role === 'update' && <Text style={s.secondary} selectable>{[turn.sender,turn.title,
            latest?.id === turn.id && item?.due].filter(Boolean).join(' · ')}</Text>}
          {!!item && !!topic && latest?.id === turn.id && <View style={g.wrap}>
            {!hasDraft && <Chip label={member.role === 'jira' ? 'Draft update' : 'Draft reply'} disabled={locked}
              onPress={() => void send(member.role === 'jira' ? 'Draft an update' : 'Draft a reply',true)}/>}
            <LinkTask source={topic}/>
            {session && <Chip label={'Open '+view.sessions.find(row => row.id === session.id)?.title+' session'} onPress={() => open(session)}/>}
            <Chip label={item.handled ? 'Mark unhandled' : 'Mark handled'} disabled={busy || view.paused}
              onPress={() => void client.change({op:'inbox-handle',id:item.id,version:item.version,handled:!item.handled},view.epoch,true)}/>
          </View>}
        </Card>;
      }}/>
      {(active || checking) && <Text style={s.secondary} accessibilityLiveRegion="polite">
        {(active ?? checking)?.status === 'waiting' ? 'This agent needs your approval in Tasks.' :
          (active ?? checking)?.status === 'unknown' ? 'Check the latest result before trying again.' : 'Checking…'}
      </Text>}
      {!!problem && <Text style={s.error}>{problem}</Text>}
      {!worker && <Text style={s.error}>{status}</Text>}
      <WorkNotice/>
    </Animated.ScrollView>
    <View style={g.row}>
      <Icon name="lock" size={13} color={colors.muted}/><Text style={s.meta}>Private chat · Nothing is sent to {service}</Text>
    </View>
    <View style={[g.row,{paddingVertical:8}]}>
      <TextInput ref={input} multiline maxLength={2000} value={draft} onChangeText={change}
        placeholder={'Ask '+label} accessibilityLabel={'Ask '+label} placeholderTextColor={colors.muted}
        style={[s.field,s.grow,{maxHeight:132}]}/>
      <Glyph icon="send" label="Send to agent" disabled={locked || !draft.trim()} onPress={() => void send()}/>
    </View>
  </View>;
}

export function Inbox() {
  const {s} = useTheme();
  const gutter = useGutter();
  const heading = usePageTitle();
  const work = useWork();
  const view = work?.state?.view;
  const dest = work?.destination?.page === 'inbox' ? work.destination : undefined;
  const items = view?.work?.inbox || [];
  const team = view?.team ?? [];
  const item = dest?.thread && items.find(row => row.id === dest.thread && row.member === dest.member);
  const member = team.find(m => m.id === dest?.member);
  if (view && work?.link && member && (!dest?.thread || item)) return <Discussion
    key={[view.context,view.epoch,member.id,dest?.thread].join('/')} view={view} member={member} item={item || undefined}/>;
  return <ScrollView style={s.fill} contentContainerStyle={[s.page,{paddingHorizontal:gutter}]}>
    {!view || !work?.link ? <ConnectDesktop feature="Inbox"/> : <>
      <Text accessibilityRole="header" style={heading}>Inbox</Text>
      {!!dest?.member && <Text style={s.meta}>This conversation is no longer available.</Text>}
      {!team.length && <View style={g.stack}>
        <Text style={s.secondary}>{view.paused ? 'Resume Geni to see your Inbox.' :
          'Set up an email, Slack, Jira or GitHub agent to see updates here.'}</Text>
        <Button title="Ask Geni" onPress={() => work.ask('Help me set up an email agent')}/>
      </View>}
      {!!team.length && <View style={g.tight}>
        <Text accessibilityRole="header" style={s.section}>Background agents</Text>
        {team.map(m => {
          const {label,status,unread} = teamStatus(view,m);
          return <Item key={m.id} title={label+(unread ? ' · '+unread : '')} detail={status}
            icon={m.role === 'github' ? 'agents' : m.role} label={'Chat with '+label}
            onPress={() => work.follow({page:'inbox',member:m.id})}/>;
        })}
      </View>}
      {!!items.length && <View style={g.stack}>
        <Text accessibilityRole="header" style={s.section}>Updates</Text>
        {items.map(row => {
          const owner = team.find(m => m.id === row.member);
          return owner ? <Item key={row.id} title={row.title} icon={row.handled ? 'check' : 'inbox'}
            detail={[memberName(view,owner),geniDate(row.at,view.zone),row.handled && 'Handled'].filter(Boolean).join(' · ')}
            onPress={() => work.follow({page:'inbox',member:row.member,thread:row.id})}/> : null;
        })}
      </View>}
      <WorkNotice/>
    </>}
  </ScrollView>;
}
