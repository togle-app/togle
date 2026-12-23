import React, {createContext, useContext, useEffect, useState} from 'react';
import {Text, TextInput, View} from 'react-native';
import type {GeniUI} from '../../src/shared/geni-client';
import {linkedTodo, linkSource, type WorkDestination, type WorkRef} from '../../src/shared/work';
import {taskAssignment} from '../../src/shared/task-list';
import type {TodoItem} from '../../src/shared/todo';
import {Button, Sheet, useTheme} from './ui';
import type {DesktopLink} from './geni/GeniTab';
import {Chip, g} from './geni/Common';

export type WorkspaceWork = {
  link?: DesktopLink;
  state?: GeniUI;
  destination?: WorkDestination;
  follow(next: WorkDestination): void;
  ask(words?: string): void;
};
export const WorkContext = createContext<WorkspaceWork | undefined>(undefined);
export const useWork = () => useContext(WorkContext);

export function WorkProvider({children,...value}: Omit<WorkspaceWork,'state'> & {children: React.ReactNode}) {
  const client = value.link?.client;
  const state = React.useSyncExternalStore(client?.subscribe ?? (() => () => {}), () => client?.get());
  const follow = value.follow;
  useEffect(() => client?.connectCalendar(route => follow({page:'meeting', event:route.event, route})),[client,follow]);
  return <WorkContext.Provider value={{...value,state:state?.offline ? undefined : state}}>{children}</WorkContext.Provider>;
}

export function ConnectDesktop({feature}:{feature:string}) {
  const {s} = useTheme();
  const work = useWork();
  return <View style={g.stack}>
    <Text style={s.title}>{feature}</Text>
    <Text style={s.secondary}>Choose a connected desktop in Ask Geni to use {feature} here.</Text>
    {work && <Button primary title="Open Ask Geni" onPress={() => work.ask()}/>}
  </View>;
}

export function WorkNotice() {
  const {s} = useTheme();
  const state = useWork()?.state;
  return state?.error || state?.notice ? <Text accessibilityLiveRegion="polite"
    style={state.error ? s.error : s.secondary}>{state.error || state.notice}</Text> : null;
}

export function LinkTask({source, create=true}:{source:WorkRef;create?:boolean}) {
  const {s,colors} = useTheme();
  const work = useWork();
  const state = work?.state;
  const view = state?.view;
  const [choose,setChoose] = useState(false);
  const [search,setSearch] = useState('');
  useEffect(() => { setChoose(false); setSearch(''); },[view?.context,source.kind,source.id]);
  if (!view?.work || !state || !work?.link || state.offline) return null;
  const task = linkedTodo(view,source);
  const record = linkSource(view,source);
  if (!record) return null;
  const ticket = task?.text.match(/\b[A-Z][A-Z0-9_]*-\d+\b/)?.[0];
  if (task) return <Chip label={'View task'+(ticket ? ' · '+ticket : '')}
    onPress={() => work.follow({page:'tasks',workId:task.workId || task.task})}/>;
  const candidates = view.todos.filter(item => !item.done && (source.kind !== 'session' || !taskAssignment(item,view.work?.links)));
  const available = candidates.filter(item => item.text.toLowerCase().includes(search.trim().toLowerCase()));
  const disabled = state.busy || view.paused;
  async function link(item?:TodoItem) {
    if (!view || !record || !work?.link) return;
    if (await work.link.client.change({op:'link-work',source,version:record.version,
      todo:item ? {line:item.line,text:item.text} : undefined},view.epoch,true)) setChoose(false);
  }
  return <>
    {create && <Chip label={source.kind === 'followup' ? 'Add to Tasks' : 'Make task'} disabled={disabled} onPress={() => void link()}/>}
    {candidates.length>0 && <Chip label="Link to task" disabled={disabled} onPress={() => setChoose(true)}/>}
    {choose && <Sheet onClose={() => setChoose(false)}>
      <Text style={s.title}>Link to task</Text>
      <TextInput style={s.field} placeholderTextColor={colors.muted} accessibilityLabel="Search tasks" placeholder="Search tasks"
        value={search} onChangeText={setSearch} />
      {available.slice(0,40).map(item => <Button key={item.line} title={item.text} disabled={disabled} onPress={() => void link(item)} />)}
      {!available.length && <Text style={s.secondary}>No open tasks match.</Text>}
      <WorkNotice/>
      <Button title="Cancel" link onPress={() => setChoose(false)}/>
    </Sheet>}
  </>;
}

export function useOpenSource() {
  const work = useWork();
  return (ref:WorkRef) => {
    const view = work?.state?.view;
    if (!work?.link || !view || !linkSource(view,ref)) return;
    if (ref.kind === 'session') work.follow({page:'session',id:ref.id});
    if (ref.kind === 'meeting') work.follow({page:'meeting',event:ref.id});
    if (ref.kind === 'run') work.link.client.push({page:'report',id:ref.id});
    if (ref.kind === 'inbox') {
      const member = view.work?.inbox.find(row => row.id === ref.id)?.member;
      if (member) work.follow({page:'inbox',member,thread:ref.id});
    }
  };
}
