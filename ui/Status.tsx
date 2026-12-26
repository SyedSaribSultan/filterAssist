import type { Progress } from './api'
import { Icon } from './Icon'

const STAGE: Record<string, string> = { tools: 'Setting up', scan: 'Looking for photos and videos', metadata: 'Reading file details', previews: 'Making previews', faces: 'Finding faces', people: 'Grouping people', describe: 'Describing', export: 'Saving' }

export const stageName = (p: Progress | null) => (p && STAGE[p.stage]) || STAGE.scan

export function Meter({ progress }: { progress: Progress | null }) {
  if (!progress || progress.total < 2) return null
  return <span className="meter"><span style={{ width: `${(progress.done / progress.total) * 100}%` }} /></span>
}

interface Props {
  /** Name of the folder that is being opened while the work on the old one ends. */
  opening: string | null
  running: boolean
  stopped: boolean
  progress: Progress | null
  total: number
  described: number
  pending: number
  /** A model or a server is there to describe with. */
  ready: boolean
  onStop: () => void
  onContinue: () => void
  onDescribe: () => void
  onSettings: () => void
}

/** What is going on, in one line, with at most one button: the next thing to do. */
export function Status(s: Props) {
  if (s.opening) return <div className="status">Opening {s.opening}…</div>
  if (s.running && s.stopped) return <div className="status">Stopping…</div>
  if (s.running) {
    const p = s.progress
    const count = p && p.total > 1 && p.stage !== 'tools' ? ` · ${p.done} of ${p.total}` : ''
    const text = p?.stage === 'tools' && p.message ? p.message : `${stageName(p)}${count}${p?.stage === 'describe' && p.message ? ` · ${p.message}` : ''}`
    return <div className="status"><span className="status-text" title={text}>{text}</span><Meter progress={p} /><button className="btn" onClick={s.onStop}>Stop</button></div>
  }
  if (s.stopped) return <div className="status muted">Stopped<button className="btn primary" onClick={s.onContinue}>Continue</button></div>
  if (s.pending > 0 && !s.ready) return <div className="status muted"><span className="status-text">Describing needs a model</span><button className="btn primary" onClick={s.onSettings}>Choose a model</button></div>
  if (s.pending > 0) return <div className="status muted"><span className="status-text">{s.pending} not described yet</span><button className="btn primary" onClick={s.onDescribe}>{s.described ? 'Describe the rest' : 'Describe all'}</button></div>
  if (s.described > 0) return <div className="status done"><Icon name="check" />All described</div>
  return null
}
