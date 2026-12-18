import { useState } from 'react'
import { connectorSignIn, signInChoices } from '@shared/connector-signin'

/** One live decision below both views, including a CLI running on a headless device. */
export function ConnectorSignIn({ url, disabled, choose, yolo }: {
  url: string
  yolo?: boolean
  disabled: boolean
  choose: (index: number) => void
}) {
  const [browser, setBrowser] = useState<'opening'|'opened'|'failed'>()
  const opened = browser === 'opened' || browser === 'failed'
  const app = connectorSignIn(url)
  if (!app) return null
  const open = async () => {
    if (disabled || browser === 'opening') return
    setBrowser('opening')
    try {
      setBrowser(await window.togle.openExternal(app.url) ? 'opened' : 'failed')
    } catch {
      setBrowser('failed')
    }
  }
  return <section className="task-banner signed-out connector-signin" aria-label="App sign-in">
    <span role="status">{browser === 'failed'
      ? <>Couldn’t open your browser. Sign in using this link, then confirm here. <code>{app.url}</code></>
      : opened
        ? `Finish signing in to ${app.app} on chatgpt.com, then confirm here to let Codex retry.`
        : `Codex needs ${app.app}. ${yolo ? 'YOLO can’t sign you in. ' : ''}Use this session’s account on chatgpt.com.`}</span>
    <span className="row">
      {opened && <button type="button" className="small primary" disabled={disabled} onClick={() => choose(0)}>{signInChoices[0]}</button>}
      <button type="button" className={opened ? 'small' : 'primary small'} disabled={disabled || browser === 'opening'} title={app.url} onClick={open}>
        {browser === 'opening' ? 'Opening…' : opened ? 'Open again' : `Sign in to ${app.app}`}
      </button>
      <button type="button" className="small" disabled={disabled} onClick={() => choose(1)}>{signInChoices[1]}</button>
    </span>
  </section>
}
