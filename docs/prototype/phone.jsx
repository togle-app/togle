import { useState,useLayoutEffect } from 'react'
import { createRoot } from 'react-dom/client'
import { Image,Pressable,Text,View } from 'react-native'
import { Workspace } from '@mobile/Workspace'
import { Palette, useTheme, useGutter } from '@mobile/ui'
import { Motion } from '@mobile/motion'
import { selectWork } from './LinkedWork'
import '@app/styles.css'
import '@app/design.css'
import '@app/geni/geni.css'
import './phone.css'
import logo from '../../mobile/assets/togle.png'

// Use the same header elements as mobile/App.tsx without loading the native
// account and pairing services.
function Phone() {
  const {s,colors}=useTheme()
  const gutter=useGutter()
  const [account,showAccount]=useState(false)
  useLayoutEffect(()=>{
    window.parent.preview.phone={navigate(page,id){
      selectWork(id)
      window.parent.preview.phonePage?.(page,id)
    }}
  },[])
  const header=<View style={[s.header,{paddingHorizontal:gutter,minHeight:60}]}>
    <View style={s.topRow}><Image source={{uri:logo}} style={s.logo}/><Text style={s.wordmark}>Togle</Text></View>
    <Pressable accessibilityRole="button" accessibilityLabel="Togle account" onPress={()=>showAccount(true)}
      style={{width:48,height:48,alignItems:'center',justifyContent:'center'}}>
      <View style={{width:34,height:34,borderRadius:17,alignItems:'center',justifyContent:'center',backgroundColor:colors.tint}}>
        <Text style={[s.label,{color:colors.accent}]}>A</Text>
      </View>
    </Pressable>
  </View>
  return <>
    <Workspace userId="sample" email="alex@example.test" plan="pro" header={header} openAccount={()=>showAccount(true)}/>
    {account && <div className="sample-user"><p>alex@example.test</p><button onClick={()=>showAccount(false)}>Done</button></div>}
  </>
}
createRoot(document.getElementById('root')).render(<Palette><Motion><Phone/></Motion></Palette>)
