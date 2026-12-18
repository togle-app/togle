import React, {useEffect, useState} from 'react';
import {Pressable, Text, TextInput, View} from 'react-native';
import {geniDate, type GeniJob, type GeniSnapshot} from '../../src/shared/geni';
import {linkSource, taskLinks, threadForReport, type TaskFilter} from '../../src/shared/work';
import type {TodoItem} from '../../src/shared/todo';
import {scheduleInfo, taskFilters} from '../../src/shared/schedules';
import {Button, Sheet, useTheme} from './ui';
import {Card, Chip, Glyph, Item, g} from './geni/Common';
import {ConnectDesktop, LinkTask, useOpenSource, useWork, WorkNotice} from './Work';

function History({job,view,close}:{job:GeniJob;view:GeniSnapshot;close():void}) {
  const work = useWork()!;
  const {s} = useTheme();
  const {title,target,timing,next,records,member} = scheduleInfo(view,job);
  return <Sheet onClose={close}>
    <Text style={s.title}>{title}</Text>
    <Text style={s.secondary}>{timing} · {next}{'\n'}{target}</Text>
    {!records.length && !job.last && <Text style={s.secondary}>No runs yet.</Text>}
    {job.last && !records.some(r => r.id === job.last?.run) &&
      <Text style={s.secondary}>{geniDate(job.last.at,view.zone)} · {job.last.detail}</Text>}
    {records.map(run => {
      const thread = threadForReport(view,run);
      return <Card key={run.id}>
        <Text style={s.meta}>{geniDate(run.at,view.zone)} · {run.status}</Text>
        <Text style={s.text}>{run.stale ? 'Review profile access to see this result.' : run.findings?.[0]?.title ||
          (run.status === 'done' && member ? 'No new messages' : run.result?.slice(0,240))}</Text>
        {!run.stale && <View style={g.wrap}>
          {thread && member && <Chip label={'Chat with '+member.role+' agent'} onPress={() => {
            close();
            work.follow({page:'inbox',...thread});
          }}/>}
          <Chip label="View result" onPress={() => { close(); work.link?.client.push({page:'report',id:run.id}); }}/>
        </View>}
      </Card>;
    })}
    <Button title="Close history" link onPress={close}/>
  </Sheet>;
}

function Schedules({all,query}:{all:boolean;query:string}) {
  const work = useWork();
  const {s} = useTheme();
  const destination = work?.destination;
  const view = work?.state?.view;
  const [menu,setMenu] = useState<{id:string;version:number}>();
  const [history,setHistory] = useState<string>();
  useEffect(() => {
    setMenu(undefined);
    setHistory(destination?.page === 'tasks' ? destination.job : undefined);
  },[destination,view?.context]);
  if (!view || !work?.link || work.state?.offline) return all ? null : <ConnectDesktop feature="Scheduled"/>;
  const jobs = view.schedules.filter(job => !job.finished).sort((a,b) => a.due-b.due);
  if (all && !jobs.length) return null;
  const matches = jobs.map(job => ({job,...scheduleInfo(view,job)})).filter(info => info.search.includes(query.trim().toLowerCase()));
  const selected = view.schedules.find(job => job.id === history);
  const current = matches.find(({job}) => menu?.id === job.id && menu.version === job.version);
  const blocked = view.paused || !view.connection.available;
  const change = (action:'pause'|'resume'|'run') => {
    if (!menu || !current) return;
    setMenu(undefined);
    void work.link?.client.change(action === 'run' ? {op:'run-job',...menu} : {op:'schedule',action,...menu},view.epoch);
  };
  return <View style={g.stack}>
    {all && <Text style={s.section}>Scheduled</Text>}
    {view.paused && <Text style={s.secondary}>Schedules are on hold while Geni is paused.</Text>}
    {!matches.length && <Text style={s.meta}>{query.trim() ? 'No matching schedules.' : 'No schedules yet. Ask Geni to schedule a task.'}</Text>}
    <View style={g.tight}>
      {matches.map(({job,title,timing,compact,status}) => <View key={job.id} style={g.row}>
        <View style={s.grow}><Item title={title} icon={job.paused ? 'pause' : 'clock'} label={'History for '+title}
          detail={(status ? status+' · ' : '')+timing+' · '+compact} onPress={() => setHistory(job.id)}/></View>
        <Glyph icon="more" label={'Options for '+title} onPress={() => setMenu({id:job.id,version:job.version})}/>
      </View>)}
    </View>
    {current && <Sheet onClose={() => setMenu(undefined)}>
      <Text style={s.title}>{current.title}</Text>
      <Text style={s.secondary}>{current.timing} · {current.next}{'\n'}{current.target}</Text>
      <Item title="Run now" icon="play" disabled={blocked || !!work.state?.busy || !!current.status} onPress={() => change('run')}/>
      <Item title="View history" icon="history" onPress={() => {setMenu(undefined);setHistory(current.job.id);}}/>
      <Item title={current.job.paused ? 'Resume' : 'Pause'} icon={current.job.paused ? 'play' : 'pause'}
        danger={!current.job.paused} disabled={!!work.state?.busy || blocked && current.job.paused}
        onPress={() => change(current.job.paused ? 'resume' : 'pause')}/>
      <Button title="Cancel" link onPress={() => setMenu(undefined)}/>
    </Sheet>}
    {selected && <History job={selected} view={view} close={() => setHistory(undefined)}/>}
  </View>;
}

function Suggested() {
  const {s} = useTheme();
  const work = useWork();
  const view = work?.state?.view;
  if (!work?.link || !view || work.state?.offline) return <ConnectDesktop feature="Suggested tasks"/>;
  const items = view.work?.suggestions ?? [];
  return <View style={g.stack}>
    {items.map(item => <Card key={item.id}>
      <Text style={s.text}>{item.text}</Text>
      <Button title={view.events.find(e => e.id === item.event)?.title ?? 'Meeting'} link
        onPress={() => work.follow({page:'meeting',event:item.event})}/>
      <View style={g.wrap}>
        <LinkTask source={{kind:'followup',id:item.id}}/>
        <Chip label="Dismiss" disabled={work.state?.busy} onPress={() =>
          void work.link?.client.change({op:'dismiss-followup',id:item.id},view.epoch)}/>
      </View>
    </Card>)}
    {!items.length && <Text style={s.meta}>No suggested tasks yet. Meeting follow-ups will appear here.</Text>}
  </View>;
}

function SharedTask({item,selected}:{item:TodoItem;selected:boolean}) {
  const {s} = useTheme();
  const [expanded,setExpanded] = useState(selected);
  const open = useOpenSource();
  const work = useWork()!;
  const view = work.state!.view!;
  const links = taskLinks(view,item);
  useEffect(() => { if (selected) setExpanded(true); },[selected,work.destination]);
  const disabled = !!work.state?.busy || view.paused;
  return <View style={g.tight}>
    <Item title={item.text} icon={item.done ? 'check' : 'todo'}
      detail={(item.done ? 'Done in Togle' : 'Open')+(links.length ? ' · '+links.length+(links.length === 1 ? ' source' : ' sources') : '')}
      selected={expanded} onPress={() => setExpanded(!expanded)}/>
    {expanded && <Card tint={selected}>
      {links.map(ref => {
        const record = linkSource(view,ref);
        if (!record) return null;
        return <View style={g.row} key={ref.kind+ref.id}>
          <View style={s.grow}><Item title={record.title} detail={record.label} onPress={() => open(ref)}/></View>
          {!!item.workId && view.work?.links.some(l => l.workId === item.workId && l.kind === ref.kind && l.id === ref.id) &&
            <Button link title="Unlink" disabled={disabled} onPress={() => void work.link!.client.change({op:'unlink-work',
              source:{id:ref.id,kind:ref.kind},workId:item.workId!},view.epoch)}/>}
        </View>;
      })}
      <Button title={item.done ? 'Reopen in Togle' : 'Mark done in Togle'} disabled={disabled}
        onPress={() => void work.link!.client.change({op:'todo',change:{action:'done',ref:{line:item.line,text:item.text},done:!item.done}},view.epoch)}/>
    </Card>}
  </View>;
}

export function SharedTasks() {
  const {s} = useTheme();
  const work = useWork();
  const view = work?.state?.view;
  if (!view?.work || !view.todos.length || work?.state?.offline) return null;
  const id = work?.destination?.page === 'tasks' ? work.destination.workId : undefined;
  const selected = (item:TodoItem) => !!id && (item.workId === id || item.task === id);
  const ordered = [...view.todos].sort((a,b) => Number(selected(b))-Number(selected(a)) || Number(a.done)-Number(b.done));
  return <View style={g.stack}>
    <Text style={s.section}>On {view.host}</Text>
    {ordered.map(item => <SharedTask key={item.workId || item.task || item.line} item={item} selected={selected(item)}/>)}
  </View>;
}

function RecentRuns() {
  const work = useWork();
  const view = work?.state?.view;
  const [shown,show] = useState(false);
  const recent = view?.runs.filter(run => !run.teamId && !run.discussion &&
    !view.schedules.some(job => job.id === run.job && !job.finished));
  if (!view || !recent?.length || !work?.link) return null;
  return <View style={g.stack}>
    <Button link title={shown ? 'Hide recent runs' : 'Recent runs'} onPress={() => show(!shown)}/>
    {shown && <Card>{recent.map(run => <Item key={run.id} title={run.title} agent={run.agent}
      detail={[run.agent,run.host,run.status,geniDate(run.at,view.zone)].join(' · ')}
      onPress={() => work.link!.client.push({page:'report',id:run.id})}/>)}</Card>}
  </View>;
}

export function TaskViews({children,schedules}:{children:React.ReactNode;schedules?:React.ReactNode}) {
  const {s,colors} = useTheme();
  const work = useWork();
  const [tab,setTab] = useState<TaskFilter>('All');
  const [search,setSearch] = useState(false);
  const [query,setQuery] = useState('');
  const destination = work?.destination;
  const page = work?.link?.client.page;
  const calls = page?.page === 'calls' ? page : undefined;
  const pick = (next:TaskFilter) => {setQuery('');setSearch(false);setTab(next);};
  useEffect(() => {
    pick(calls ? 'Scheduled' : destination?.page === 'tasks' ? destination.filter ?? 'All' : 'All');
  },[destination,calls,work?.state?.view?.context]);
  return <>
    <View style={[g.row,{gap:3}]} accessibilityRole="tablist">
      {taskFilters.map(name => <Pressable key={name} accessibilityRole="tab" accessibilityState={{selected:tab === name}}
        onPress={() => pick(name)} style={[g.segment,{flex:0,flexGrow:1,backgroundColor:tab === name ? colors.tint : 'transparent'}]}>
        <Text maxFontSizeMultiplier={1.35} numberOfLines={1} style={[s.small,{color:tab === name ? colors.accent : colors.ink}]}>{name}</Text>
      </Pressable>)}
      {tab === 'Scheduled' && <Glyph icon={search ? 'close' : 'search'} label={search ? 'Close search' : 'Search schedules'}
        onPress={() => {setSearch(!search);setQuery('');}}/>}
    </View>
    {search && <TextInput autoFocus style={s.field} placeholder="Search schedules" placeholderTextColor={colors.muted}
      value={query} accessibilityLabel="Search schedules" onChangeText={setQuery}/>}
    {tab === 'All' && children}
    {tab === 'Suggested' && <Suggested/>}
    {tab !== 'Suggested' && (schedules ?? <Schedules all={tab === 'All'} query={query}/>)}
    {tab === 'All' && <RecentRuns/>}
    <WorkNotice/>
  </>;
}
