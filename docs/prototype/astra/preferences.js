// The settings index also powers search. Each result opens one editor.
export const sections=[
 ['general','General','sliders','Appearance theme light dark system privacy screenshot capture screen sharing notifications alerts previews Windows'],
 ['account','Account & plan','shield','Alex Morgan Togle sign in out OpenAI live meeting AI connection sample API key provider Studio pricing waitlist Pro Free subscription sync backup history'],
 ['accounts','Connected tools','plug','Work Personal MCP inbox email mail Slack Jira calendars Outlook Google agent connections'],
 ['devices','Devices & access','both','phone permissions chat history terminal input control YOLO pairing recovery remote access project folders notifications rename device link computer share inbox conversations calendar briefs requests automatic tasks schedule jobs background setup'],
 ['geni','Ask Geni','geniSpark','Assistant name CLI profile normal chat workspace suggestions skills shortcuts worker access memory preferences computer'],
 ['profiles','Agent profiles','bot','Claude Code Codex Antigravity custom command sign in account default launch'],
 ['terminal','Tasks & terminal','terminal','Font text size shell PowerShell zsh task subject grouping agent start tabs'],
 ['usage','Usage & reserve','usage','Tokens agent limits account budget'],
 ['voice','Voice & meetings','mic','Dictation microphone speech language names terms spelling heard as snippets sample text insertion recent history local models Parakeet Whisper call detection remembered voices transcription'],
 ['keys','Keyboard shortcuts','keyboard','Keys hotkeys shortcuts dictate show Togle quick task commands'],
 ['updates','Updates','retry','Version software update install download automatic release']
].map(([id,name,icon,terms])=>({id,name,icon,terms}))

export function findSections(query){
 const words=query.trim().toLowerCase().split(/\s+/)
 return sections.filter(({name,terms})=>words.every(w=>(name+' '+terms).toLowerCase().includes(w)))
}
export function preferences(){
 const local=()=>({alerts:true,liveHints:true,speakerNames:true,preview:false,capture:false,terminalSize:14,bySubject:false,
  microphone:'System default',language:'Detect automatically',polish:true,keepRecent:false,remember:false,
  names:[],snippets:[],speakers:['Maya Chen'],calls:{Zoom:'Ask me','Microsoft Teams':'Ask me','Google Meet':'Ask me'},
  keys:{'Show Togle':'Alt+Space','Quick task':'Alt+T',Dictate:'Ctrl+Space'},updates:'On quit',checked:false})
 return {desk:{...local(),studioMeetings:false},phone:{...local(),geniHost:'pc',terminalSize:13,updates:'Ask me'},
  shared:{signedIn:true,studio:false,studioTips:true,worker:'Ask first',reserve:20,preferred:{}}}
}
