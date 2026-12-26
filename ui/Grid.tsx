import { memo, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import { fmtDuration, thumbUrl, type FileRecord } from './api'

interface Props {
  records: FileRecord[]
  size: number
  selected: string | null
  onSelect: (path: string) => void
  onOpen: (path: string) => void
  /** Shown when there is no file to show. */
  children: ReactNode
}

const GAP = 6
const PAD = 14

/** Windowed grid: only the rows on screen exist in the page, so tens of thousands of files stay smooth. */
export function Grid({ records, size, selected, onSelect, onOpen, children }: Props) {
  const ref = useRef<HTMLDivElement>(null)
  const [width, setWidth] = useState(800)
  const [height, setHeight] = useState(600)
  const [scroll, setScroll] = useState(0)

  useLayoutEffect(() => {
    const el = ref.current!
    const ro = new ResizeObserver(() => { setWidth(el.clientWidth); setHeight(el.clientHeight) })
    ro.observe(el)
    return () => ro.disconnect()
  }, [])

  const cols = Math.max(1, Math.floor((width - PAD * 2 + GAP) / (size + GAP)))
  const cell = (width - PAD * 2 - GAP * (cols - 1)) / cols
  const rowH = cell + GAP
  const rows = Math.ceil(records.length / cols)
  const first = Math.max(0, Math.floor((scroll - PAD) / rowH) - 2)
  const last = Math.min(rows, Math.ceil((scroll + height) / rowH) + 2)

  useEffect(() => { document.documentElement.dataset.cols = String(cols) }, [cols])

  // Keep the selected tile in view when moving with the keyboard.
  useEffect(() => {
    if (!selected) return
    const i = records.findIndex((r) => r.path === selected)
    if (i < 0) return
    const top = PAD + Math.floor(i / cols) * rowH
    const el = ref.current!
    if (top < el.scrollTop) el.scrollTop = top - GAP
    else if (top + cell > el.scrollTop + el.clientHeight) el.scrollTop = top + cell - el.clientHeight + GAP
  }, [selected]) // eslint-disable-line

  const tiles = []
  for (let row = first; row < last; row++) {
    for (let c = 0; c < cols; c++) {
      const r = records[row * cols + c]
      if (!r) break
      tiles.push(<Tile key={r.path} r={r} x={PAD + c * (cell + GAP)} y={PAD + row * rowH} size={cell} selected={r.path === selected} onSelect={onSelect} onOpen={onOpen} />)
    }
  }

  return (
    <div className="grid" ref={ref} onScroll={(e) => setScroll(e.currentTarget.scrollTop)}>
      {records.length === 0 ? <div className="empty">{children}</div> : <div style={{ height: PAD * 2 + rows * rowH - GAP, position: 'relative' }}>{tiles}</div>}
    </div>
  )
}

const Tile = memo(function Tile({ r, x, y, size, selected, onSelect, onOpen }: { r: FileRecord; x: number; y: number; size: number; selected: boolean; onSelect: (p: string) => void; onOpen: (p: string) => void }) {
  return (
    <button className={`tile ${selected ? 'sel' : ''}`} style={{ transform: `translate(${x}px, ${y}px)`, width: size, height: size }} onClick={() => onSelect(r.path)} onDoubleClick={() => onOpen(r.path)} title={r.analysis?.caption || r.name}>
      {r.has_thumb ? <img src={thumbUrl(r)} loading="lazy" draggable={false} alt="" /> : <span className="noprev">{r.error ? 'No preview' : r.ext.toUpperCase()}</span>}
      <span className="badges">
        {r.kind === 'video' && <b>{fmtDuration(r.duration) || 'Video'}</b>}
        {r.kind === 'raw' && <b>RAW</b>}
      </span>
      <span className={`state ${r.analysis ? 'ok' : r.error ? 'bad' : ''}`} />
      {size > 150 && <span className="name">{r.name}</span>}
    </button>
  )
})
