import { useTerminals } from './terminal-state'
import './terminal.css'

export function pruneRemoteScreens() {}
const symbols = {
  terminal:'M4 5l6 6-6 6m8 0h8',
  x:'M4 4h16q2 0 2 2v12q0 2-2 2H4q-2 0-2-2V6q0-2 2-2ZM12 4v16',
  y:'M4 4h16q2 0 2 2v12q0 2-2 2H4q-2 0-2-2V6q0-2 2-2ZM2 12h20',
  expand:'M4 10V4h6M4 4l6 6m10 4v6h-6m6 0-6-6',
  restore:'M4 4l6 6m-6 0h6V4m10 16-6-6m6 0h-6v6', close:'M5 5l14 14M5 19 19 5'
}
export function Symbol({name}) {
  return <svg viewBox="0 0 24 24" aria-hidden="true"><path d={symbols[name]} /></svg>
}


export function PaneTools({layout}) {
  const {active,expanded,canSplit,add,focus,close}=layout
  const tool=(name,label,action,disabled=false)=>
    <button type="button" aria-label={label} title={disabled?'Up to six terminals per session':label}
      disabled={disabled} onClick={action}><Symbol name={name}/></button>
  return <div className="term-tools">
    {!expanded && tool('x','Split vertically',()=>add('x'),!canSplit)}
    {!expanded && tool('y','Split horizontally',()=>add('y'),!canSplit)}
    {expanded ? tool('restore','Restore panes',()=>focus(active.key)) : tool('expand','Maximize pane',()=>focus(active.key,true))}
    {!active.primary && tool('close','Close pane',close)}
  </div>
}
// The offline guide cannot open a PTY. Show the selected fixture in the
// primary pane and keep extra shells distinct from the agent.
export function TerminalExample({task,pane,folder,children}) {
  const command=pane.title==='make test' || pane.title==='kubectl logs' ? pane.title : ''
  return <div className="term-sample" aria-label="Sample terminal output" data-session={task?.key}>
    <span className="term-example-label">Preview</span>
    {pane.primary && <strong>{task?.agent || pane.title}</strong>}
    <span className="term-directory" title={folder}>{folder}</span>
    {pane.primary && task && <>
      <b>› {task.title}</b>
      <span>{task.line || (task.state==='working'?'Working…':'Ready')}</span>
    </>}
    {command && <>
      <b>$ {command}</b>
      <span>{command==='make test'?'✓ Dates\n✓ CSV export\n\n2 tests passed':'Listening on 8080\nGET /health  200\nGET /export  200'}</span>
    </>}
    <span className="term-example-prompt" aria-hidden="true">{pane.primary?'›':'$'} <i/></span>
    {children}
  </div>
}

function Layout({taskKey}) {
  const layout=useTerminals(taskKey)
  const {root,active,folder,expanded,focus}=layout
  function pane(node) {
    if (node.axis) {
      const row=node.axis==='x'
      const resize=fraction=>layout.resize(node,fraction)
      const drag = event=>{
        const handle=event.currentTarget
        if (!handle.hasPointerCapture(event.pointerId)) return
        const box=handle.parentElement.getBoundingClientRect()
        resize(row?(event.clientX-box.left)/box.width:(event.clientY-box.top)/box.height)
      }
      return <div className={'term-group axis-'+node.axis}>
        <div style={{flexGrow:node.ratio}}>{pane(node.first)}</div>
        <div className="term-divider" role="separator" aria-label={row?'Resize columns':'Resize rows'}
          aria-orientation={row?'vertical':'horizontal'} aria-valuenow={Math.round(100*node.ratio)}
          aria-valuemin={15} aria-valuemax={85} tabIndex={expanded?-1:0}
          onPointerDown={event=>event.currentTarget.setPointerCapture(event.pointerId)}
          onPointerMove={drag} onDoubleClick={()=>resize(.5)} onKeyDown={event=>{
            const delta = row ? {ArrowLeft:-.05, ArrowRight:.05} : {ArrowUp:-.05, ArrowDown:.05}
            if (delta[event.key]) { event.preventDefault(); resize(node.ratio+delta[event.key]) }
          }}/>
        <div style={{flexGrow:1-node.ratio}}>{pane(node.second)}</div>
      </div>
    }

    const selected=active.key===node.key
    return <section className="term-pane" data-primary={!!node.primary} data-active={selected} aria-label={node.title}
      data-cwd={folder} hidden={expanded && !selected} tabIndex={0} onFocus={()=>!selected && focus(node.key)}
      onPointerDown={()=>!selected && focus(node.key)}>
      <header onDoubleClick={event=>{if (!event.target.closest('button')) focus(node.key,!expanded)}}>
        <Symbol name="terminal"/><span title={node.title+' · '+folder}>{node.title}</span>
        {selected && <PaneTools layout={layout}/>}
      </header>
      <TerminalExample task={layout.task} pane={node} folder={folder}/>
    </section>
  }
  return <div className="term-layout" data-expanded={expanded} onKeyDown={event=>{
    if (expanded && event.key==='Escape') {event.preventDefault();focus(active.key)}
  }}>{pane(root)}</div>
}
export function TerminalView({taskKey,children}) {
  return <div className="task-terminal">{children}<Layout key={taskKey} taskKey={taskKey}/></div>
}
