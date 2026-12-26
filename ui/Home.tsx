import { folderName, type AppState, type Progress } from './api'
import { Icon } from './Icon'
import { Meter, stageName } from './Status'

interface Props {
  recents: AppState['recents']
  /** The folder that is open behind this page. Work on it goes on. */
  root: string | null
  opening: string | null
  running: boolean
  progress: Progress | null
  onPick: () => void
  onOpen: (dir: string) => void
  onForget: (dir: string) => void
}

export function Home({ recents, root, opening, running, progress, onPick, onOpen, onForget }: Props) {
  return (
    <main className="home">
      <h1>Make a shoot readable.</h1>
      <p>Pick a folder of photos and videos. It finds the people in them, describes every file, and lets you hand it all to an AI agent. Nothing leaves this computer.</p>
      <button className="btn primary big" onClick={onPick}>Choose a folder</button>
      <p className="muted small">or drop a folder anywhere in this window</p>
      {recents.length > 0 && (
        <section className="folders">
          <h2>Your folders</h2>
          {recents.map(({ path, here }) => (
            <div key={path} className={`folder-row ${path === root ? 'on' : ''}`}>
              <button className="folder-open" onClick={() => onOpen(path)} disabled={!here}>
                <Icon name={here ? 'folder' : 'alert'} />
                <span className="folder-text"><strong>{folderName(path)}</strong><span title={path}>{path}</span></span>
                {!here ? <span className="warn">Not found. Is its drive connected?</span>
                  : path === opening ? <span className="muted">Opening…</span>
                    : path === root && running ? <span className="muted folder-work">{stageName(progress)}<Meter progress={progress} /></span>
                      : path === root && <span className="muted">Open now</span>}
              </button>
              {path !== root && <button className="icon" onClick={() => onForget(path)} title="Take off this list. The folder itself stays."><Icon name="close" /></button>}
            </div>
          ))}
        </section>
      )}
    </main>
  )
}
