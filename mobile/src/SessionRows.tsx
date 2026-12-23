import React, {useEffect, useLayoutEffect, useRef, useState} from 'react';
import {Pressable, StyleSheet, Text, View} from 'react-native';
import type {GeniSnapshot} from '../../src/shared/geni';
import {remoteTaskKey} from '../../src/shared/reach';
import {CHAT_PREVIEW_WAIT_MS} from '../../src/shared/reach-time';
import {taskAge, taskRecords, type TaskRecord, type TaskStamp} from '../../src/shared/task-list';
import type {TodoItem} from '../../src/shared/todo';
import {linkSource, taskLinks} from '../../src/shared/work';
import type {Device, Task} from './device-client';
import {agentName, Icon} from './icons';
import {refreshWhileVisible} from './refresh';
import {TaskStateMark} from './TaskStateMark';
import {useTheme} from './ui';

export function useTaskRecords(devices:Device[], connected:boolean, view:GeniSnapshot | undefined,
  host:string | undefined, local:TodoItem[]) {
  const previous = useRef(new Map<string,TaskStamp>());
  const sources = devices.flatMap(owner=>owner.tasks.filter(task=>!task.background).map(task=>({
    key:remoteTaskKey(owner.device,task.key),device:owner.device,host:owner.name,
    online:connected && owner.online && !owner.tasksPending && !owner.updateRequired,project:task.folder,
    account:agentName(task.agent),task,
  })));
  const items = view?.work ? [...view.todos,...local] : local;
  const {rows,stamps} = taskRecords(previous.current,items,view?.work?.links,sources,Date.now(),host);
  useLayoutEffect(()=>{previous.current=stamps;});
  return rows.map(row=>{
    if (!view || !row.item.workId || row.item.workId.startsWith('phone/')) return row;
    const related = taskLinks(view,row.item).map(ref=>linkSource(view,ref)?.title).join(' ');
    return related ? {...row,text:row.text+' '+related} : row;
  });
}

export function useTaskClock(active:boolean) {
  const [now,setNow] = useState(Date.now);
  useEffect(()=>{
    if (!active) return;
    setNow(Date.now());
    return refreshWhileVisible(()=>setNow(Date.now()),30_000).stop;
  },[active]);
  return now;
}

export function TaskLabel({row,active,age}:{row:TaskRecord;active:boolean;age?:string}) {
  const {colors,s} = useTheme();
  const ink = row.kind==='result' ? colors.good : row.kind==='working' ? colors.accent :
    row.kind==='waiting' ? colors.wait : colors.muted;
  return <View style={styles.status}>
    <TaskStateMark state={row.kind==='working' || row.kind==='waiting' ? row.kind : 'idle'}
      review={row.kind==='result'} done={row.item.done} active={active} ink={ink} size={14}/>
    <Text style={[s.secondary,{color:ink}]}>{row.label}</Text>
    {!!age && <Text style={s.secondary}>{age==='now' ? '· Updated just now' : '· Updated '+age+' ago'}</Text>}
  </View>;
}

export function TaskRecordRow({row,active,now,open,preview,toggle,options}:{
  row:TaskRecord;active:boolean;now:number;open():void;preview?():void;toggle?():void;options?():void;
}) {
  const {s,colors} = useTheme();
  const ink = row.kind==='result' ? colors.good : row.kind==='working' ? colors.accent :
    row.kind==='waiting' ? colors.wait : colors.muted;
  const age = taskAge(row.changed,now);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const cancel = () => { clearTimeout(timer.current); timer.current=undefined; };
  useEffect(()=>cancel,[active,row.link,row.session?.online]);
  const mark = <TaskStateMark state={row.kind==='working' || row.kind==='waiting' ? row.kind : 'idle'}
    review={row.kind==='result'} done={row.item.done} active={active} ink={ink}/>;
  return <View style={styles.row}>
    {toggle ? <Pressable accessibilityRole="checkbox" accessibilityLabel={row.item.text}
      accessibilityState={{checked:row.item.done}} onPress={toggle} hitSlop={{left:8,right:4}} style={styles.check}>{mark}</Pressable>
      : <View style={styles.check}>{mark}</View>}
    <Pressable accessibilityRole="button" accessibilityLabel={'Open '+row.item.text}
      accessibilityHint={row.label} style={({pressed})=>[s.grow,styles.copy,pressed && {backgroundColor:colors.raised}]}
      onPressIn={preview && active && row.session?.online ? ()=>{
        cancel();
        timer.current=setTimeout(preview,CHAT_PREVIEW_WAIT_MS);
      } : undefined} onPressOut={cancel} onPress={()=>{cancel();open();}}>
      <View style={styles.heading}>
        <Text style={[s.strong,s.grow,styles.title]} numberOfLines={2}>{row.item.text}</Text>
        {!!age && <Text style={s.meta}>{age}</Text>}
      </View>
      <View style={styles.caption}>
        <Text style={[s.secondary,styles.label,{color:ink}]} numberOfLines={1}>{row.label}</Text>
        {!!row.summary && row.summary!==row.label &&
          <Text style={[s.secondary,s.grow,styles.summary]} numberOfLines={1}>{'· '+row.summary}</Text>}
      </View>
    </Pressable>
    {options && <Pressable accessibilityRole="button" accessibilityLabel={'Options for '+row.item.text}
      hitSlop={4} style={styles.options} onPress={options}><Icon name="more" color={colors.muted} size={17}/></Pressable>}
  </View>;
}

export function taskTarget(row:TaskRecord,devices:Device[]):{host:Device;task:Task} | undefined {
  const host=devices.find(device=>device.device===row.session?.device);
  const task=host?.tasks.find(candidate=>remoteTaskKey(host.device,candidate.key)===row.link);
  if (host && task) return {host,task};
}

const styles = StyleSheet.create({
  row:{flexDirection:'row',alignItems:'flex-start',gap:7,minHeight:60},
  check:{width:20,paddingTop:13,alignItems:'center',minHeight:50},
  copy:{paddingVertical:10,gap:3,minWidth:0,borderRadius:10},
  heading:{flexDirection:'row',alignItems:'baseline',gap:8},
  title:{fontSize:14,lineHeight:19,letterSpacing:-0.2},
  caption:{flexDirection:'row',alignItems:'baseline',gap:4},
  label:{fontSize:12.5,lineHeight:18,flexShrink:1},
  summary:{fontSize:12.5,lineHeight:18},
  status:{flexDirection:'row',alignItems:'center',gap:6,flexWrap:'wrap'},
  options:{minHeight:44,minWidth:30,alignItems:'center',justifyContent:'center'},
});
