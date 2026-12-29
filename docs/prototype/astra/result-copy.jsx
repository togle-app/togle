import React from 'react'
import {useDesk,Btn,I} from './ui'
import {resultTrial,copyAccess} from './result-copy.js'

export function ResultCopy(){
 const {s,device,change,notify}=useDesk(),c=s.resultCopy
 const run=action=>{if(!change(d=>resultTrial(d,device,action)))notify('Check the device and task access before continuing.')}
 if(!c)return null
 const phone=device==='phone',due=c.step==='due',report=c.received||c.previous
 if(!phone&&!copyAccess(s))return <div className="rmp-card">This example needs the original paired phone and task access. Restart the example.</div>
 return <article className="rmp-card decision-copy">
  <small>Pricing experiment · Work · Release 84cf321</small>
  <h3>{due?'2:30 PM · Update the client':'A reply is due at 2:30 PM'}</h3>
  {phone?<>{!due?<p>The phone last saw 47/48 checks at 9:15 AM. Play the example on the desktop.</p>:c.open?<div role="status" className="rows">
    <b>{report.passed}/48 · Staging · {report.time}</b>
    <p>{c.received?'The later report confirms staging passed for this revision. Production is still unverified.':'One check was still pending in the last report on this phone. The latest outcome is unknown.'}</p>
    <small>The project computer is offline. Nothing was sent.</small>
   </div>:<><p>One local reminder is due. The project computer is asleep.</p><Btn kind="primary" onClick={()=>run('read')}>Check last result</Btn></>}</>:!due?<>
    <p>Your phone goes offline at 9:15. The last test passes at 11:40. The project computer sleeps five minutes later. What will your phone know when it comes back?</p>
    <label className="row"><input type="checkbox" checked={c.enabled} onChange={e=>run(e.target.checked?'enable':'disable')}/>Keep one encrypted result for this phone</label>
    <small>Optional Pro idea · Save only this revision, outcome and check time. No messages, logs or source code. This example simulates storage.</small>
    <Btn kind="primary" onClick={()=>run('advance')}>Play to 2:30 PM</Btn>
   </>:<>
    <div className="row"><I n="offline"/>{s.devices.vps.name} · Offline</div>
    <p>{c.sealed?c.received?'The phone received the later result.':'One result is waiting for the paired phone.':'No result is stored with the service.'} {c.received?'The phone still needs separate production evidence.':'Check the phone to see which reply the evidence supports.'}</p>
    <div className="row wrap">{c.sealed&&<Btn kind="outline" onClick={()=>run('delete')}>Delete saved copy</Btn>}<Btn kind="soft" onClick={()=>run('reset')}>Compare again</Btn></div>
    <small>Deleting the hosted copy cannot retract a result already received. Pairing and reminder timing are identical in both examples.</small>
   </>}
 </article>
}
