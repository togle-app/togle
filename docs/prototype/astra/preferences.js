// The settings index also powers search. Each result opens one editor.
export const sections=[
 ['general','General','sliders','Appearance theme light dark system privacy screenshot capture screen sharing notifications alerts previews Windows'],
 ['account','Account & AI','shield','Alex Morgan Togle sign in out ChatGPT plan model API key provider Studio subscription'],
 ['accounts','Connected tools','plug','Work Personal MCP inbox email mail Slack Jira calendars Outlook Google agent connections'],
 ['devices','Devices & access','both','Pixel 9 phone permissions chat terminal input control YOLO pairing recovery remote access project folders notifications Studio PC TSOL'],
 ['geni','Ask Geni','geniSpark','Assistant name workspace suggestions skills shortcuts worker access memory preferences computer'],
 ['profiles','Agent profiles','bot','Claude Code Codex Antigravity custom command sign in account default launch'],
 ['terminal','Tasks & terminal','terminal','Font text size shell PowerShell zsh task chat shortcuts subject grouping agent start tabs'],
 ['usage','Usage & reserve','usage','Tokens agent limits account budget'],
 ['voice','Voice & meetings','mic','Dictation microphone speech language terms spelling recent history local models call detection remembered voices transcription'],
 ['keys','Keyboard shortcuts','keyboard','Keys hotkeys shortcuts dictate show Togle quick task commands'],
 ['updates','Updates','retry','Version software update install download automatic release']
].map(([id,name,icon,terms])=>({id,name,icon,terms}))

export function findSections(query){
 const words=query.trim().toLowerCase().split(/\s+/)
 return sections.filter(({name,terms})=>words.every(w=>(name+' '+terms).toLowerCase().includes(w)))
}
export function preferences(){
 const local=()=>({alerts:true,liveHints:true,speakerNames:true,preview:false,capture:false,terminalSize:14,taskView:'Chat',bySubject:false,
  microphone:'System default',language:'Detect automatically',polish:true,keepRecent:false,remember:false,
  names:[],speakers:['Maya Chen'],models:['English'],calls:{Zoom:'Ask me','Microsoft Teams':'Ask me','Google Meet':'Ask me'},
  keys:{'Show Togle':'Alt+Space','Quick task':'Alt+T',Dictate:'Ctrl+Space'},updates:'On quit',checked:false})
 return {desk:local(),phone:{...local(),geniHost:'pc',terminalSize:13,updates:'Ask me'},
  shared:{signedIn:true,ai:'ChatGPT',model:'Automatic',studio:false,studioTips:true,worker:'Ask first',reserve:20,preferred:{}}}
}
