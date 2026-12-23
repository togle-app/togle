import React, {useEffect, useState} from 'react';
import {Animated, Keyboard, Pressable, StyleSheet, Text, View} from 'react-native';
import {taskAge, type TaskRecord} from '../../src/shared/task-list';
import {TaskLabel, useTaskClock} from './SessionRows';
import {RelatedWork} from './TaskViews';
import {useWork, WorkNotice} from './Work';
import {Button, useTheme} from './ui';
import {Icon} from './icons';

export type TaskReview = {
  row:TaskRecord;
  markLocal?(id:string,done:boolean):void;
  openAgent?():void;
};

export function useCompletion(review?:TaskReview) {
  const work = useWork();
  const view = work?.state?.view;
  const row = review?.row;
  const id = row?.item.workId;
  const local = id?.startsWith('phone/');
  const disabled = local ? !review?.markLocal :
    !view || view.paused || work?.state?.offline || work?.state?.busy || !work?.link;
  const [notice,setNotice] = useState<{id:string;done:boolean}>();
  useEffect(()=>{
    if (!notice) return;
    const timer=setTimeout(()=>setNotice(undefined),5000);
    return ()=>clearTimeout(timer);
  },[notice]);
  async function mark(undo=false) {
    if (disabled || !row) return;
    const {line,text} = row.item;
    const done = !row.item.done;
    if (local && id) review?.markLocal?.(id.slice('phone/'.length),done);
    else if (!view || !work?.link || !await work.link.client.change({
      op:'todo',change:{action:'done',ref:{line,text},done},
    },view.epoch)) return;
    setNotice(undo ? undefined : {id:row.id,done});
  }
  return {
    label:row?.item.done?'Reopen task':'Mark as done',disabled:!!disabled,
    mark:()=>void mark(),
    undo:notice && row?.id===notice.id && notice.done===row.item.done ? ()=>void mark(true) : undefined,
  };
}
type Completion = ReturnType<typeof useCompletion>;

export function ReviewHeader({review,completion,onBack}:{review:TaskReview;completion:Completion;onBack():void}) {
  const {s,colors} = useTheme();
  return <View testID="task-review-header" style={[styles.header,{borderColor:colors.line}]}>
    <Pressable accessibilityRole="button" accessibilityLabel="Back to Tasks" style={[styles.button,s.grow]}
      onPress={()=>{Keyboard.dismiss();onBack();}}>
      <Icon name="left" size={17} color={colors.ink}/>
      <Text style={[s.label,{color:colors.ink}]} numberOfLines={1}>Tasks</Text>
    </Pressable>
    {review.openAgent && <Pressable accessibilityRole="button" accessibilityLabel="Open agent"
      style={styles.button} onPress={()=>{Keyboard.dismiss();review.openAgent?.();}}>
      <Text style={[s.label,{color:colors.accent}]} numberOfLines={1}>Open agent</Text>
      <Icon name="geniExternal" size={15} color={colors.accent}/>
    </Pressable>}
    <Pressable accessibilityRole="button" accessibilityLabel={completion.label} disabled={completion.disabled}
      accessibilityState={{disabled:completion.disabled}} style={styles.done} onPress={completion.mark}>
      <Icon name={review.row.item.done?'refresh':'check'} size={18} color={completion.disabled?colors.muted:colors.ink}/>
    </Pressable>
  </View>;
}

export function ReviewHeading({row,active,brief}:{row:TaskRecord;active:boolean;brief?:string}) {
  const {s,colors} = useTheme();
  const now = useTaskClock(active);
  return <View testID="task-review-heading" style={styles.heading}>
    <Text accessibilityRole="header" selectable style={[s.h2,styles.title]}>{row.item.text}</Text>
    {!!brief && brief!==row.item.text && <Text selectable style={s.text}>{brief}</Text>}
    <TaskLabel row={row} active={active} age={taskAge(row.changed,now)}/>
    {!!row.session && <View style={styles.account}>
      <View style={styles.tag}>
        <Icon name="laptop" size={14} color={colors.muted}/>
        <Text style={[s.secondary,styles.name]} numberOfLines={2}>{row.session.host}</Text>
      </View>
      <View style={styles.tag}>
        <View style={styles.profile}>
          <View style={[styles.head,{borderColor:colors.muted}]}/>
          <View style={[styles.shoulders,{borderColor:colors.muted}]}/>
        </View>
        <Text style={[s.secondary,styles.name]} numberOfLines={2}>{row.session.account}</Text>
      </View>
    </View>}
    <RelatedWork item={row.item}/>
  </View>;
}

export function ReviewActions({row,completion}:{row:TaskRecord;completion:Completion}) {
  const {s}=useTheme();
  return <View style={styles.actions}>
    {row.kind!=='working' && row.kind!=='waiting' && <View style={styles.action}>
      <Button title={completion.label} primary={!row.item.done} disabled={completion.disabled} onPress={completion.mark}/>
    </View>}
    {!!completion.undo && <View style={styles.account}>
      <Text accessibilityLiveRegion="polite" style={s.secondary}>{row.item.done?'Task marked as done':'Task reopened'}</Text>
      <Button link title="Undo" disabled={completion.disabled} onPress={completion.undo}/>
    </View>}
    <WorkNotice/>
  </View>;
}

export function TypingDots({animate}:{animate:boolean}) {
  const [phase] = useState(()=>new Animated.Value(0));
  useEffect(()=>{
    if (!animate) return;
    const loop = Animated.loop(Animated.timing(phase,{
      toValue:1,duration:1300,isInteraction:false,useNativeDriver:true,
    }));
    loop.start();
    return ()=>loop.stop();
  },[animate,phase]);
  const {colors} = useTheme();
  return <View style={styles.dots} accessibilityElementsHidden importantForAccessibility="no-hide-descendants">
    {[0,1,2].map(i=><Animated.View key={i} style={[styles.dot,{backgroundColor:colors.accent,
      opacity:animate ? phase.interpolate({inputRange:[0.15*i,0.15*i+0.2,0.15*i+0.4],
        outputRange:[0.35,1,0.35],extrapolate:'clamp'}) : 0.7}]}/>)}
  </View>;
}

const styles=StyleSheet.create({
  dots:{flexDirection:'row',alignItems:'center',height:20,gap:3},
  dot:{width:4,height:4,borderRadius:2},
  header:{flexDirection:'row',alignItems:'center',paddingHorizontal:10,minHeight:50,borderBottomWidth:StyleSheet.hairlineWidth},
  button:{flexDirection:'row',gap:5,alignItems:'center',minHeight:44,paddingHorizontal:6},
  done:{minWidth:44,minHeight:44,alignItems:'center',justifyContent:'center'},
  heading:{gap:9,paddingTop:7,paddingBottom:12},
  title:{fontSize:23,lineHeight:29,letterSpacing:-0.7},
  account:{flexDirection:'row',alignItems:'center',flexWrap:'wrap',gap:12},
  tag:{flexDirection:'row',gap:5,alignItems:'center',maxWidth:'100%'},
  name:{fontSize:12,flexShrink:1},
  profile:{width:13,height:14,alignItems:'center',justifyContent:'center',gap:1},
  head:{width:6,height:6,borderWidth:1.1,borderRadius:3},
  shoulders:{height:5,width:11,borderTopLeftRadius:6,borderTopRightRadius:6,borderWidth:1.1,borderBottomWidth:0},
  actions:{alignItems:'flex-start',gap:6},
  action:{marginTop:10},
});
