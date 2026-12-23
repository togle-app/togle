import './fixtures/desktop.js'
import { createRoot } from 'react-dom/client'
import '@fontsource-variable/inter'
import '@fontsource-variable/bricolage-grotesque/opsz.css'
import '@app/styles.css'
import '@app/design.css'
import { Shell } from '@app/Shell'
import { TaskBox } from '@app/TaskBox'
import './desktop.css'

const root=document.getElementById('root')
createRoot(root).render(<Shell />)

// Electron usually hosts TaskBox in its own window. Keep its menu portals
// outside the inert shell and use only the preview's in-memory IPC.
const api=window.togle
const mount=document.createElement('div')
document.body.append(mount)
const popup=createRoot(mount)
let restore
api.sizeTaskBox=()=>{}
api.closeTaskBox=key=>{
  window.togleUITest.emit('onTaskBoxHidden')
  popup.render(null)
  root.inert=false
  restore?.focus()
  if (key) window.parent.preview.desktop.navigate('session',key)
}
api.openTaskBox=async opening=>{
  restore=document.activeElement
  root.inert=true
  api.taskBoxOpening=async()=>opening ?? null
  popup.render(<div className="form-backdrop preview-taskbox" role="dialog" aria-modal="true"
    aria-label="Start with an agent" onMouseDown={event=>{
      if (event.target===event.currentTarget) api.closeTaskBox()
    }}><TaskBox/></div>)
}
