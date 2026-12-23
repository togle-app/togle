import { useLayoutEffect, useEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { openSettings } from '@app/open-settings'
import { GeniMark } from '@app/geni/Common'
import { GeniButton as CurrentButton } from '@app/geni/Geni'
import { useGeni } from '@app/geni/desktop'
import { showTodo } from './schedule-view'
import { selectWork, useSelection } from './LinkedWork'
import { Chat, usePreview } from './Chat'
import { connected } from './fixtures/geni'
import { taskForSession } from './fixtures/task-records.mjs'
import { LivePanel, useLive } from './desktop-meetings'
import { focusMeetingInput } from './Meetings'

const preview = window.parent.preview
export function GeniButton() {
  const {open,setOpen,nav} = useGeni()
  const {connection} = usePreview()
  const selected=useSelection()
  if (!open && connected(connection) && selected && nav.visible==='meetings' && !nav.viewingLive)
    return <button className="g-trigger" aria-label="Ask Geni" data-state="online" onClick={()=>{
      if (!focusMeetingInput()) setOpen(true)
    }}><GeniMark state="online"/><span>Ask Geni</span></button>
  if (connected(connection) || connection==='offline') return <CurrentButton/>
  if (open) return null
  return <button className="g-trigger" aria-expanded="false" aria-controls="geni-panel"
    aria-label="Ask Geni" data-state="online" onClick={()=>setOpen(true)}>
    <GeniMark state="online"/><span>Ask Geni</span>
  </button>
}

export function GeniPanel() {
  const {open,setOpen,nav,client,call} = useGeni()
  const {guided, pending, tasks,connection} = usePreview()
  const live=useLive()
  const privateChat=live?.connection===connection && connected(connection) && call.listening && nav.viewingLive
  const previousCall=useRef(false)
  useLayoutEffect(()=>{
    if (privateChat && !previousCall.current) setOpen(innerWidth>=1000)
    else if (!privateChat && previousCall.current) setOpen(false)
    previousCall.current=privateChat
  },[privateChat])
  const [accounts,setAccounts] = useState(null)
  const origin = useRef()
  function navigate(page,id) {
    selectWork(id)
    client.home()
    if (page==='geni') return setOpen(true)
    if (innerWidth<1160 || page==='terminal' || page==='session' || (['inbox','meetings'].includes(page) && id)) setOpen(false)
    if (page==='terminal') nav.openTask(id || 'claude:storefront',{view:'session'})
    else if (page==='session') {
      const assignment=taskForSession(preview.get(),id)
      if (!assignment) return nav.openTask(id,{view:'session'})
      showTodo('All',assignment.id)
      nav.openTodo()
    }
    else if (page==='inbox') nav.openInbox()
    else if (page==='agents') nav.openTask('',{view:'session'})
    else if (page==='settings') openSettings('ai')
    else if (page==='meetings') nav.meetingList()
    else {
      showTodo(page==='scheduled'?'Scheduled':'All',id)
      nav.openTodo()
    }
  }
  useLayoutEffect(()=>{
    preview.desktop = {
      navigate,
      begin() {
        origin.current = document.querySelector('.shell-nav [aria-current]')?.getAttribute('aria-label')
        setOpen(innerWidth>=1160)
        openSettings('ai')
      },
      finish() {
        const previous=origin.current
        origin.current=undefined
        if (previous) document.querySelector('.shell-nav [aria-label="'+previous+'"]')?.click()
        setOpen(true)
      }
    }
  })
  useEffect(()=>{
    if (!guided) { setAccounts(null); return }
    const section = document.getElementById('settings-accounts')
    if (!section) return
    section.dataset.guided='true'
    setAccounts(section.querySelector('.card') || section)
    const id = requestAnimationFrame(()=>section.querySelector('.continue-chatgpt')?.focus({preventScroll:true}))
    function cancel(event) {
      if (event.key==='Escape' && !document.querySelector('.form-backdrop')) preview.cancel()
    }
    function leave(event) {
      if (event.target.closest('.shell-nav button')) preview.cancel(false)
    }
    document.addEventListener('keydown',cancel)
    document.addEventListener('click',leave,true)
    return ()=>{
      delete section.dataset.guided
      cancelAnimationFrame(id)
      document.removeEventListener('keydown',cancel)
      document.removeEventListener('click',leave,true)
    }
  },[guided,nav.visible])
  return <>
    {privateChat && open && <LivePanel/>}
    <Chat open={open && !privateChat} place={nav.visible} tasks={tasks} mark={<GeniMark state="online"/>} navigate={navigate}
      close={()=>{if (guided) preview.cancel(false);setOpen(false)}}/>
    {guided && accounts && pending!=='chatgpt' && createPortal(
      <div className="account-cancel"><button className="small ghost" onClick={()=>preview.cancel()}>Cancel setup</button></div>,accounts)}
  </>
}
