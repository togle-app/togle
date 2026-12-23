import React from 'react';
import {StyleSheet, View} from 'react-native';
import type {TaskState} from '../../src/shared/runner';
import {Spin} from './motion';
import {Icon} from './icons';

/** Keep the dots in a fixed sibling of the spinning stroke. */
export function TaskStateMark({state, review, done, active, ink, size=16}:{
  state:TaskState | 'watching' | 'offline'; review?:boolean; done?:boolean; active:boolean; ink:string; size?:number;
}) {
  const ring = {width:size,height:size,borderRadius:size/2,borderWidth:1.6};
  if (state === 'working') return <View style={{width:size,height:size}}>
    <View testID="working-dots" style={StyleSheet.absoluteFill}>
      {Array.from({length:12},(_,i)=>{
        const angle=i*Math.PI/6;
        const radius=size*0.44;
        return <View key={i} style={[styles.dot,{backgroundColor:ink,
          left:size/2-1+Math.cos(angle)*radius,top:size/2-1+Math.sin(angle)*radius}]}/>;
      })}
    </View>
    <Spin on={active} style={[StyleSheet.absoluteFill, ring, styles.arc, {borderTopColor:ink}]} />
  </View>;
  if (done) return <View style={[ring,styles.done,{borderColor:ink}]}><Icon name="check" size={size-5} color={ink}/></View>;
  if (state === 'stopped' || state === 'offline' || state === 'failed') {
    return <View style={{width:size,height:size,alignItems:'center',justifyContent:'center'}}>
      <View style={{width:7,height:7,borderRadius:state==='failed'?4:1.5,backgroundColor:ink}}/>
    </View>;
  }
  return <View style={{width:size,height:size}}>
    <View style={[ring,{borderColor:ink,opacity:review||state==='waiting'?0.24:0.65}]} />
    {(review || state==='waiting') && <View style={[StyleSheet.absoluteFill,ring,{borderColor:ink},
      styles.gap,state==='waiting' && styles.half]}/>}
  </View>;
}

const styles = StyleSheet.create({
  dot:{position:'absolute',width:2,height:2,borderRadius:1,opacity:0.42},
  arc:{borderWidth:2,borderLeftColor:'transparent',borderBottomColor:'transparent',borderRightColor:'transparent'},
  gap:{borderTopColor:'transparent',transform:[{rotate:'-36deg'}]},
  half:{borderLeftColor:'transparent',transform:[{rotate:'-45deg'}]},
  done:{alignItems:'center',justifyContent:'center'},
});
