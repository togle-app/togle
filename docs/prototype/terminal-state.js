import { useLayoutEffect, useState, useSyncExternalStore } from 'react'
import { addPane, removePane, resizeSplit, terminalPanes, MAX_TERMINAL_PANES } from '@shared/terminal-layout'

const preview = window.parent.preview
const remembered = new Map()

// Pane membership, names and folders belong to the session. Focus and zoom
// belong to the window so using the phone never steals the desktop cursor.
function initial(key,agent,folder) {
  const main={key:'1',title:agent.split(' · ')[0],primary:true,slot:0}
  const root=key==='claude:storefront' ? {
    axis:'x',ratio:.38,first:main,second:{axis:'y',ratio:.5,
      first:{key:'2',title:'make test',slot:1},second:{key:'3',title:'kubectl logs',slot:2}}
  } : main
  return {root,folder,next:root.axis?4:2}
}
export function useTerminals(key,phone=false) {
  const snapshot=useSyncExternalStore(preview.subscribe,preview.get)
  const task=snapshot.tasks?.find(item=>item.key===key)
  const tree=snapshot.terminals?.[key] ?? initial(key,task?.agent ?? 'Agent',task?.folder)
  const {root,next,folder}=tree
  const panes=terminalPanes(root)
  const [focused,setFocus]=useState(()=>remembered.get(key) ?? {active:!phone && root.axis?'3':'1',expanded:false})
  const active=panes.find(p=>p.key===focused.active) ?? panes[0]
  const expanded=!!focused.expanded && active.key===focused.active
  const canSplit=panes.length<MAX_TERMINAL_PANES
  function focus(id,zoom=false) {
    const state={active:id,expanded:zoom}
    remembered.set(key,state)
    setFocus(state)
  }
  useLayoutEffect(()=>{
    if (active.key!==focused.active) focus(active.key)
  },[active.key,focused.active])
  function change(layout,count=next) {
    if (root===layout.root) return
    preview.setTerminalLayout(key,{root:layout.root,folder,next:count})
    focus(layout.active,layout.expanded)
  }
  const current={root,active:active.key,expanded}
  return {task,root,active,panes,expanded,folder,canSplit,focus,
    add(axis) {
      if (canSplit) change(addPane(current,active.key,axis,String(next),'Terminal '+next),next+1)
    },
    close(){ if (!active.primary) change(removePane(current,active.key)) },
    resize(node,fraction){change({...current,root:resizeSplit(root,node,fraction)})}
  }
}
