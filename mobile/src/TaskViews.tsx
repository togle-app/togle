import React, {useEffect, useState} from 'react';
import {Text, View} from 'react-native';
import {geniDate, type GeniJob, type GeniSnapshot} from '../../src/shared/geni';
import {linkSource, taskLinks, threadForReport} from '../../src/shared/work';
import type {TodoItem} from '../../src/shared/todo';
import type {TaskFeed, TaskRow} from '../../src/shared/task-list';
import {suggestedCall} from '../../src/shared/geni-logic';
import {scheduleInfo} from '../../src/shared/schedules';
import {remoteTaskKey} from '../../src/shared/reach';
import type {Device,Task} from './device-client';
import {TaskEntry, waitingHint, type WaitingItem, type Review} from './TaskList';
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

function SharedTask({item,selected,start,review}:{item:TodoItem;selected:boolean;start?(text:string):void;review?:Review}) {
  const {s} = useTheme();
  const [expanded,setExpanded] = useState(selected);
  const open = useOpenSource();
  const work = useWork()!;
  const view = work.state!.view!;
  const links = taskLinks(view,item);
  useEffect(() => { if (selected) setExpanded(true); },[selected,work.destination]);
  const disabled = !!work.state?.busy || view.paused;
  return <View style={g.tight}>
    <TaskEntry title={item.text} done={item.done} expanded={expanded} start={item.task?undefined:start} review={review}
      detail={view.host+' · '+(item.done ? 'Resolved' : 'Open')+(links.length ? ' · '+links.length+(links.length === 1 ? ' source' : ' sources') : '')}
      press={() => setExpanded(!expanded)}/>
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

export function useTaskFeed(waiting:WaitingItem[],onOpen:(host:Device,task:Task)=>void):
  TaskFeed<React.ReactNode> & {remaining:WaitingItem[]} {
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
  const page = work?.link?.client.page;
  const calls = page?.page==='calls' ? page : undefined;
  const rows:TaskRow<React.ReactNode>[] = [];
  const route = {destination:calls ?? destination,tab:calls?'Scheduled' as const:
    destination?.page==='tasks'?destination.filter:undefined,context:view?.context};
  if (!view || !work?.link || work.state?.offline) return {
    ...route,rows,remaining:waiting,schedule:()=>work?.ask(),empty:{
      Scheduled:<ConnectDesktop feature="Scheduled"/>,Suggested:<ConnectDesktop feature="Suggested tasks"/>,
    },
  };
  const client = work.link.client;
  const jobs = view.schedules.filter(job => !job.finished).sort((a,b) => a.due-b.due);
  const matches = jobs.map(job => ({job,...scheduleInfo(view,job)}));
  const selected = view.schedules.find(job => job.id === history);
  const current = matches.find(({job}) => menu?.id === job.id && menu.version === job.version);
  const blocked = view.paused || !view.connection.available;
  const change = (action:'pause'|'resume'|'run') => {
    if (!menu || !current) return;
    setMenu(undefined);
    void work.link?.client.change(action === 'run' ? {op:'run-job',...menu} : {op:'schedule',action,...menu},view.epoch);
  };
  const schedule = (text:string) => blocked ? work.ask() : client.show('newJob',text);
  const start = blocked || !view.workers.some(w=>w.online && w.start && !w.mailbox) ? undefined :
    (text:string) => client.push({page:'delegate',call:{...suggestedCall('custom',view,[],text),timing:'now'}});
  for (const {job,title,timing,compact,status,search} of matches) {
    rows.push({id:'job/'+job.id,text:search,kind:job.paused?'paused':'scheduled',content:
      <View style={g.row}>
        <View style={s.grow}><Item title={title} icon={job.paused ? 'pause' : 'clock'} label={'History for '+title}
          detail={(status ? status+' · ' : '')+timing+' · '+compact} onPress={() => setHistory(job.id)}/></View>
        <Glyph icon="more" label={'Options for '+title} onPress={() => setMenu({id:job.id,version:job.version})}/>
      </View>});
  }
  for (const item of view.work?.suggestions ?? []) {
    const title = view.events.find(e=>e.id===item.event)?.title ?? 'Meeting';
    rows.push({id:'follow/'+item.id,kind:'followup',text:item.text+' '+title,content:
      <View style={g.tight}>
        <Item title={item.text} detail={title} icon="sparkle" onPress={() => work.follow({page:'meeting',event:item.event})}/>
        <View style={g.wrap}>
          <LinkTask source={{kind:'followup',id:item.id}}/>
          <Chip label="Dismiss" disabled={work.state?.busy} onPress={() =>
            void client.change({op:'dismiss-followup',id:item.id},view.epoch)}/>
        </View>
      </View>});
  }
  // A task key is local to its device. Only combine a decision with
  // the saved item on the matching host.
  const hostId = work.link.device;
  const pending = new Map(waiting.map(item => [
    item.host.device===hostId ? item.task.key : remoteTaskKey(item.host.device,item.task.key), item,
  ]));
  if (view.work) {
    const id = destination?.page==='tasks' ? destination.workId : undefined;
    const focused = (item:TodoItem) => !!id && (item.workId===id || item.task===id);
    const ordered = [...view.todos].sort((a,b)=>Number(focused(b))-Number(focused(a)));
    for (const item of ordered) {
      const sources = taskLinks(view,item).map(source=>linkSource(view,source)?.title).join(' ');
      const decision = item.task && !item.done ? pending.get(item.task) : undefined;
      if (decision && item.task) pending.delete(item.task);
      const review = decision && {hint:waitingHint(decision),reply:decision.reply,open:()=>onOpen(decision.host,decision.task)};
      const text = [item.text,view.host,sources,decision?.task.title,review && 'Needs input',review?.hint].join(' ');
      rows.push({id:'shared/'+(item.workId || item.line),text,kind:review?'waiting':item.done?'resolved':'open',
        content:<SharedTask item={item} selected={focused(item)} start={start} review={review}/>});
    }
  }
  for (const run of view.runs) {
    if (run.teamId || run.discussion || jobs.some(job=>job.id===run.job)) continue;
    const detail = [run.agent,run.host,run.status,geniDate(run.at,view.zone)].join(' · ');
    rows.push({id:'recent/'+run.id,kind:'recent',text:run.title+' '+detail,content:
      <Item title={run.title} agent={run.agent} detail={detail} onPress={()=>client.push({page:'report',id:run.id})}/>});
  }
  return {...route,rows,remaining:[...pending.values()],start,schedule,overlays:<>
    {view.paused && !!jobs.length && <Text style={s.secondary}>Schedules are on hold while Geni is paused.</Text>}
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
    <WorkNotice/>
  </>};
}
