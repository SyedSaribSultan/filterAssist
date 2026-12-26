import { fa, folderName } from './api'
import { Icon } from './Icon'
import { Popover } from './Popover'

interface Props {
  root: string
  /** Other folders that were open before and can be reached now. */
  others: string[]
  running: boolean
  onPick: () => void
  onOpen: (dir: string) => void
  onRescan: () => void
}

/** The open folder's name, and every way to another folder under it. */
export function FolderMenu({ root, others, running, onPick, onOpen, onRescan }: Props) {
  const item = (close: () => void, act: () => void) => () => { close(); act() }
  return (
    <Popover className="btn folder" title={root} label={<><Icon name="folder" /><span className="folder-name">{folderName(root)}</span><Icon name="down" /></>}>
      {(close) => (
        <div className="menu">
          <button onClick={item(close, onPick)}><Icon name="plus" /><span>Open another folder…</span><kbd>{fa.platform === 'darwin' ? '⌘O' : 'Ctrl+O'}</kbd></button>
          <button onClick={item(close, () => fa.invoke('reveal', ''))}><Icon name="folder" /><span>{fa.platform === 'darwin' ? 'Show in Finder' : 'Show in folder'}</span></button>
          <button onClick={item(close, onRescan)} disabled={running}><Icon name="search" /><span>Look for new files</span></button>
          {others.length > 0 && <h3>Your folders</h3>}
          {others.map((dir) => <button key={dir} onClick={item(close, () => onOpen(dir))} title={dir}><Icon name="folder" /><span>{folderName(dir)}</span></button>)}
          {running && <p className="muted small">Opening another folder stops the work here. What is done stays done.</p>}
        </div>
      )}
    </Popover>
  )
}
