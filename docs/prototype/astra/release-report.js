// The task, room, email and meeting use the same sample facts. A snapshot
// stays a record of its own build even after a new release starts.
export const localExport={
 revision:'3bf18a2',branch:'release/friday',project:'storefront',checkedAt:'9:08 AM',tests:18,
 file:'src/reports/export.ts',before:'const day = date.toISOString().slice(0, 10)',
 after:'const day = localDate(date, report.timeZone)'
}
export function stagingReport(s){
 const r=s.release
 const observed=r.reportRevision||r.revision
 const earlier=observed!==r.revision
 const complete=!earlier&&!r.failed&&r.passed===r.total
 return {observed,earlier,complete,
  summary:r.passed+' of '+r.total+' checks passed'+(earlier?' on an earlier build':''),
  detail:'Staging · '+observed+' · '+r.checkedAt}
}
export function roomResult(s,final=false){
 const {observed,earlier,summary,complete}=stagingReport(s)
 const r=s.release
 if(!s.live[r.host])return 'The staging computer is offline. The last result was at '+r.checkedAt+'.'
 if(earlier)return final?'Hold the release update. Staging tested '+observed+'. We still need results for '+r.revision+'.':
  'The last staging report covers an earlier build. At '+r.checkedAt+', '+r.passed+' of '+r.total+' checks had passed on '+observed+'.'
 if(r.failed)return 'The export failed on staging for '+observed+'. Hold the release update.'
 return summary+' on staging for '+observed+' at '+r.checkedAt+'. '+(complete?'Production still needs confirmation.':'The last check is pending.')
}

// The mail thread is a destination. Only this meeting and release can
// supply the New York staging question, even when the local revision matches.
export function stagingStamp(s,id){
 const r=s.release,recap=s.recaps[id],e=recap?.event
 if(!r||!e||e.id!==id||e.account!=='work'||e.adhoc||recap.done||recap.requested||
    !(e.source==='launch'||['design','standup'].includes(id)))return null
 return JSON.stringify([id,e.account,e.title,recap.action,r.version,r.host,!!s.live[r.host],
  r.revision,r.reportRevision,r.checkedAt,r.failed,r.passed,r.total,r.stopped])
}
