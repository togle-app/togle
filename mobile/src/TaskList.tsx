import React, {Fragment, useEffect, useReducer, useState} from 'react';
import {Keyboard, Pressable, StyleSheet, Text, TextInput, useWindowDimensions, View} from 'react-native';
import type {Device,Request,Task} from './device-client';
import {taskFilters} from '../../src/shared/schedules';
import {taskListReducer, taskListState, taskSearch, taskSections, taskStatuses,
  type TaskFeed, type TaskRow, type TaskStatus} from '../../src/shared/task-list';
import {Icon} from './icons';
import {Button, Sheet, useTheme} from './ui';
import {Chip, Item} from './geni/Common';

export type WaitingItem = {host:Device;task:Task;request?:Request;reply:boolean};
export function waitingHint({task,request}:WaitingItem) {
  return request?.question || request?.command || (request?.kind==='edit' ? 'Review file changes' : task.line) || 'Review in session';
}
export type Review = {hint:string;reply:boolean;open():void};

export function TaskList({feed,rows,composer,tools,notice,added}:{
  feed:TaskFeed<React.ReactNode>;
  rows:TaskRow<React.ReactNode>[];
  composer:React.ReactNode;
  tools?:React.ReactNode;
  notice?:React.ReactNode;
  added:number;
}) {
  const {s,colors} = useTheme();
  const [state,dispatch] = useReducer(taskListReducer,undefined,()=>taskListState(feed.tab));
  const {tab,status,query,searching} = state;
  const [filtering,filter] = useState(false);
  const {width,fontScale} = useWindowDimensions();
  const compact = width / fontScale < 380;
  useEffect(()=>{
    filter(false);
    dispatch({type:'tab',tab:feed.tab ?? 'All'});
  },[feed.tab,feed.destination,feed.context]);
  useEffect(()=>{
    if (added) dispatch({type:'tab',tab:'All'});
  },[added]);
  const choose = (value?:TaskStatus) => {
    filter(false);
    dispatch({type:'status',status:value});
  };
  const items = [...rows,...feed.rows].sort((a,b)=>Number(b.kind==='waiting')-Number(a.kind==='waiting'));
  const {sections,emptyText} = taskSections(items,state);
  const label = taskSearch[tab];
  const showFilter = tab!=='Suggested' || items.some(row=>row.kind==='note') && items.some(row=>row.kind==='followup');
  return <View style={styles.root}>
    <View style={[styles.head,{borderBottomColor:colors.line}]}>
      <Text accessibilityRole="header" style={[s.h2,styles.heading]}>Tasks</Text>
      {tab==='All' && !status && !searching && tools}
      {tab==='Scheduled' && <Button title="Schedule a task" link onPress={()=>feed.schedule('')}/>}
    </View>
    <View style={styles.bar} testID="task-toolbar">
      <View accessibilityRole="tablist" style={styles.tabs}>
        {taskFilters.map(name=><Pressable key={name} accessibilityRole="tab" accessibilityState={{selected:tab===name}}
          onPress={()=>{Keyboard.dismiss();dispatch({type:'tab',tab:name});feed.changeTab?.(name);}}
          style={[styles.tab]}>
          <Text style={[s.secondary,styles.name,compact && styles.tight,{color:colors.ink,backgroundColor:tab===name?colors.raised:'transparent'}]}
            maxFontSizeMultiplier={1.28} numberOfLines={1}>{name}</Text>
        </Pressable>)}
      </View>
      {showFilter && <Pressable accessibilityRole="button" accessibilityLabel="Filter tasks"
        accessibilityState={{expanded:filtering,selected:!!status}} hitSlop={3} onPress={()=>{Keyboard.dismiss();filter(true);}}
        style={[styles.icon,compact && styles.compactIcon]}>
        <View style={styles.filter}>
          {[16,11,6].map(size=><View key={size} style={{backgroundColor:status?colors.accent:colors.ink,width:size,height:1.5}}/>)}
        </View>
      </Pressable>}
      <Pressable accessibilityRole="button" accessibilityLabel={searching?'Close search':label}
        style={[styles.icon,compact && styles.compactIcon]} hitSlop={3} accessibilityState={{expanded:searching}}
        onPress={()=>{if (searching) Keyboard.dismiss();dispatch({type:'search',open:!searching});}}>
        <Icon name={searching?'close':'search'} color={colors.ink} size={17}/>
      </Pressable>
    </View>
    {!!status && <View style={styles.status}><Chip label={'Clear filter · '+status} icon="close" onPress={()=>choose()}/></View>}
    {searching ? <TextInput autoFocus style={[s.field,styles.search]} placeholder={label} placeholderTextColor={colors.muted}
      value={query} accessibilityLabel={label} onChangeText={text=>dispatch({type:'query',text})}/> : tab==='All' && composer}
    {tab==='All' && notice}
    {sections.map(({name,items:group,closed})=><View key={name} testID={'task-group-'+name} style={styles.section}>
      {tab==='All' && <Pressable accessibilityRole="button" accessibilityLabel={name+' · '+group.length} accessibilityState={{expanded:!closed}}
        style={styles.group} onPress={()=>dispatch({type:'fold',group:name,closed:!closed})}>
        <Text style={[s.title,styles.groupName]}>{name}</Text>
        <Text style={s.secondary}>· {group.length}</Text>
        <Icon name={closed?'right':'down'} color={colors.muted} size={12}/>
      </Pressable>}
      {!closed && group.map(row=><Fragment key={row.id}>{row.content}</Fragment>)}
    </View>)}
    {!sections.length && (!query.trim() && !status && feed.empty?.[tab] ||
      <Text accessibilityLiveRegion="polite" style={[s.secondary,styles.empty]}>{emptyText}</Text>)}
    {feed.overlays}
    <Sheet open={filtering} onClose={()=>filter(false)}>
      <Text style={s.h2}>Filter tasks</Text>
      <Item title="All statuses" selected={!status} onPress={()=>choose()}/>
      {taskStatuses[tab].map(value=><Item key={value} title={value} selected={status===value} onPress={()=>choose(value)}/>)}
      <Button title="Cancel" link onPress={()=>filter(false)}/>
    </Sheet>
  </View>;
}

/** A local row toggles immediately. A shared row opens its desktop details. */
export function TaskEntry({title,done,detail,press,start,expanded,review,children}:{
  title:string; done:boolean; detail:string; press():void;
  start?(text:string):void; expanded?:boolean; review?:Review; children?:React.ReactNode;
}) {
  const {s,colors} = useTheme();
  return <View style={styles.row}>
    <Pressable accessibilityRole={expanded===undefined?'checkbox':'button'} accessibilityLabel={title}
      accessibilityState={expanded===undefined?{checked:done}:{expanded}} accessibilityHint={review ? 'Needs input · '+review.hint+' · '+detail : detail}
      android_ripple={{color:colors.line}} style={[styles.toggle,s.grow]} onPress={press}>
      <View style={[styles.circle,styles.mark,{borderColor:colors.muted},review && {borderColor:colors.wait,borderTopColor:colors.line}]}>
        {done && <Icon name="check" color={colors.muted} size={12}/>}
      </View>
      <View style={s.grow}>
        <Text style={[s.text,done && {color:colors.muted}]}>{title}</Text>
        {review && <Text style={s.secondary} numberOfLines={3}>
          <Text style={{color:colors.wait}}>Needs input</Text> · {review.hint}
        </Text>}
        <Text style={s.meta}>{detail}</Text>
      </View>
      {expanded!==undefined && <Icon name={expanded?'down':'right'} color={colors.muted} size={12}/>}
    </Pressable>
    {review && <Pressable accessibilityRole="button" accessibilityLabel={(review.reply?'Reply to ':'Open ')+title}
      onPress={review.open} style={styles.action}>
      <Text style={[styles.caption,s.label,{backgroundColor:colors.bg}]}>{review.reply?'Reply':'Open'}</Text>
    </Pressable>}
    {!done && !!start && <Pressable accessibilityRole="button" accessibilityLabel={'Start '+title}
      accessibilityHint="Review the task and choose an agent" onPress={()=>start(title)} style={styles.action}>
      <Text style={[styles.caption,s.label,{backgroundColor:colors.bg}]}>Start</Text>
    </Pressable>}
    {children}
  </View>;
}

const styles = StyleSheet.create({
  row:{flexDirection:'row',alignItems:'center',gap:6},
  action:{minHeight:44,justifyContent:'center',alignItems:'center'},
  caption:{borderRadius:7,paddingVertical:5,paddingHorizontal:9,overflow:'hidden'},
  mark:{alignSelf:'flex-start',marginTop:3},
  toggle:{flexDirection:'row',alignItems:'center',gap:10,minHeight:52,paddingVertical:7},
  circle:{width:16,height:16,borderRadius:8,borderWidth:1.5,alignItems:'center',justifyContent:'center'},
  root:{gap:0,minWidth:0},
  head:{flexDirection:'row',alignItems:'center',justifyContent:'space-between',minHeight:45,borderBottomWidth:StyleSheet.hairlineWidth},
  heading:{fontSize:18},
  bar:{flexDirection:'row',alignItems:'center',marginVertical:6,flexWrap:'wrap'},
  tabs:{flexDirection:'row',alignItems:'center',marginRight:'auto'},
  tab:{minHeight:44,justifyContent:'center',paddingHorizontal:1},
  name:{paddingHorizontal:9,paddingVertical:6,fontSize:14,borderRadius:8,overflow:'hidden'},
  tight:{paddingHorizontal:4,fontSize:13},
  icon:{width:40,height:44,alignItems:'center',justifyContent:'center'},
  compactIcon:{width:33},
  filter:{alignItems:'center',gap:3},
  status:{alignItems:'flex-start',paddingBottom:10},
  search:{marginBottom:6},
  section:{marginBottom:16},
  group:{flexDirection:'row',alignItems:'center',alignSelf:'flex-start',minHeight:42,gap:6},
  groupName:{fontSize:14},
  empty:{paddingVertical:15},
});
