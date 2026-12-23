import React, {useEffect, useReducer, useRef, useState} from 'react';
import {Animated, Easing, Keyboard, Pressable, StyleSheet, Text, TextInput, useWindowDimensions, View} from 'react-native';
import type {Device,Request,Task} from './device-client';
import {taskFilters} from '../../src/shared/schedules';
import {useStill} from './motion';
import {taskTags, taskListReducer, taskListState, taskSearch, taskSections, taskStatuses,
  type TaskFeed, type TaskRow, type TaskStatus} from '../../src/shared/task-list';
import {Icon} from './icons';
import {Button, Sheet, useTheme} from './ui';
import {Chip, Item} from './geni/Common';

export type WaitingItem = {host:Device;task:Task;request?:Request;reply:boolean};
export function TaskList({feed,rows,composer,notice,added,active=true}:{
  active?:boolean;
  feed:TaskFeed<React.ReactNode>;
  rows:TaskRow<React.ReactNode>[];
  composer:React.ReactNode;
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
  const items=[...rows,...feed.rows];
  const {devices,projects} = taskTags(items);
  const tags = [{tag:'device',title:'Device',values:devices},{tag:'project',title:'Project',values:projects}] as const;
  const filtered = !!(status || state.device || state.project);
  const setTag = (tag:'device'|'project', value?:string) => {
    filter(false);
    dispatch({type:'tag',tag,value});
  };
  const {sections,emptyText} = taskSections(items,state);
  const label = taskSearch[tab];
  const still = useStill();
  const filterKey = JSON.stringify([tab,query,status,state.device,state.project,state.folded]);
  const previous = useRef(filterKey);
  const animate = active && !still && previous.current === filterKey;
  useEffect(()=>{previous.current=filterKey;},[filterKey]);
  const showFilter = tab!=='Suggested' || items.some(row=>row.kind==='note') && items.some(row=>row.kind==='followup');
  return <View style={styles.root}>
    <View style={[styles.head,{borderBottomColor:colors.line}]}>
      <Text accessibilityRole="header" style={[s.h2,styles.heading]}>Tasks</Text>
      <View style={styles.tools}>
        {tab==='Scheduled' && <Button title="Schedule a task" link onPress={()=>feed.schedule('')}/>}
      </View>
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
        accessibilityState={{expanded:filtering,selected:filtered}} hitSlop={3} onPress={()=>{Keyboard.dismiss();filter(true);}}
        style={[styles.icon,compact && styles.compactIcon]}>
        <View style={styles.filter}>
          {[16,11,6].map(size=><View key={size} style={{backgroundColor:filtered?colors.accent:colors.ink,width:size,height:1.5}}/>)}
        </View>
      </Pressable>}
      <Pressable accessibilityRole="button" accessibilityLabel={searching?'Close search':label}
        style={[styles.icon,compact && styles.compactIcon]} hitSlop={3} accessibilityState={{expanded:searching}}
        onPress={()=>{if (searching) Keyboard.dismiss();dispatch({type:'search',open:!searching});}}>
        <Icon name={searching?'close':'search'} color={colors.ink} size={17}/>
      </Pressable>
    </View>
    {filtered && <View style={styles.status}>
      {!!status && <Chip label={'Clear filter · '+status} icon="close" onPress={()=>choose()}/>}
      {tags.map(({tag,values,title})=>state[tag] && <Chip key={tag}
        label={title+' · '+(values.find(item=>item.id===state[tag])?.name ?? title)}
        icon="close" onPress={()=>setTag(tag)}/>)}
    </View>}
    {searching ? <TextInput autoFocus style={[s.field,styles.search]} placeholder={label} placeholderTextColor={colors.muted}
      value={query} accessibilityLabel={label} onChangeText={text=>dispatch({type:'query',text})}/> : tab==='All' && composer}
    {tab==='All' && notice}
    {sections[0]?.name==='Recent runs' && !query.trim() && !filtered &&
      <Text style={[s.secondary,styles.empty]}>{emptyText}</Text>}
    {sections.map(({name,items:group,closed})=><View key={name} testID={'task-group-'+name} style={styles.section}>
      {name==='Recent runs' && <Text accessibilityRole="header" style={[s.title,styles.groupName]}>{name}</Text>}
      {tab==='All' && <Pressable accessibilityRole="button" accessibilityLabel={name+' · '+group.length} accessibilityState={{expanded:!closed}}
        style={styles.group} onPress={()=>dispatch({type:'fold',group:name,closed:!closed})}>
        <Text style={[s.title,styles.groupName]}>{name}</Text>
        <Text style={s.secondary}>· {group.length}</Text>
        <Icon name={closed?'right':'down'} color={colors.muted} size={12}/>
      </Pressable>}
      {!closed && group.map(row=><MovingRow key={row.id} animate={animate && tab==='All'}>
        {row.content}
      </MovingRow>)}
    </View>)}
    {!sections.length && (!query.trim() && !filtered && feed.empty?.[tab] ||
      <Text accessibilityLiveRegion="polite" style={[s.secondary,styles.empty]}>{emptyText}</Text>)}
    {feed.overlays}
    <Sheet open={filtering} onClose={()=>filter(false)}>
      <Text style={s.h2}>Filter tasks</Text>
      <Item title="All statuses" selected={!status} onPress={()=>choose()}/>
      {taskStatuses[tab].map(value=><Item key={value} title={value} selected={status===value} onPress={()=>choose(value)}/>)}
      {tab==='All' && tags.map(({tag,title,values})=>!!values.length && <View key={tag}>
        <Text style={s.title}>{title}</Text>
        <Item title={tag==='device'?'All devices':'All projects'} selected={!state[tag]} onPress={()=>setTag(tag)}/>
        {values.map(({id,name})=><Item key={id} title={name} selected={id===state[tag]}
          onPress={()=>setTag(tag,id===state[tag] ? undefined : id)}/>)}
      </View>)}
      <Button title="Cancel" link onPress={()=>filter(false)}/>
    </Sheet>
  </View>;
}

/** Only the affected rows move. A global LayoutAnimation would also move the
 * session composer, open sheets and keyboard while a remote update arrives. */
function MovingRow({animate,children}:{animate:boolean;children:React.ReactNode}) {
  const previous = useRef<number | undefined>(undefined);
  const [offset] = useState(()=>new Animated.Value(0));
  useEffect(()=>{
    if (!animate) offset.setValue(0);
    return ()=>offset.stopAnimation();
  },[animate,offset]);
  return <Animated.View onLayout={event=>{
    const y = event.nativeEvent.layout.y;
    const old = previous.current;
    previous.current=y;
    if (!animate || old === undefined || Math.abs(old-y)<1) return;
    offset.setValue(old-y);
    Animated.timing(offset,{toValue:0,duration:230,easing:Easing.out(Easing.cubic),
      useNativeDriver:true,isInteraction:false}).start();
  }} style={{transform:[{translateY:offset}]}}>{children}</Animated.View>;
}

const styles = StyleSheet.create({
  root:{gap:0,minWidth:0},
  head:{flexDirection:'row',alignItems:'center',justifyContent:'space-between',minHeight:43},
  heading:{fontSize:22,letterSpacing:-0.7,flexShrink:1},
  tools:{flexDirection:'row',alignItems:'center'},
  bar:{flexDirection:'row',alignItems:'center',marginBottom:8,flexWrap:'wrap'},
  tabs:{flexDirection:'row',alignItems:'center',marginRight:'auto'},
  tab:{minHeight:44,justifyContent:'center',paddingHorizontal:1},
  name:{paddingHorizontal:9,paddingVertical:6,fontSize:13,borderRadius:8,overflow:'hidden'},
  tight:{paddingHorizontal:4,fontSize:13},
  icon:{width:40,height:44,alignItems:'center',justifyContent:'center'},
  compactIcon:{width:33},
  filter:{alignItems:'center',gap:3},
  status:{alignItems:'flex-start',paddingBottom:10,flexDirection:'row',flexWrap:'wrap',gap:6},
  search:{marginBottom:6},
  section:{marginBottom:16},
  group:{flexDirection:'row',alignItems:'center',alignSelf:'flex-start',minHeight:42,gap:6},
  groupName:{fontSize:14},
  empty:{paddingVertical:15},
});
