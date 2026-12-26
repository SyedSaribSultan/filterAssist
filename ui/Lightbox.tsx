import { previewUrl, type FileRecord } from './api'
import { Icon } from './Icon'

export function Lightbox({ record: r, onClose, onStep, position }: { record: FileRecord; onClose: () => void; onStep: (d: number) => void; position: string }) {
  return (
    <div className="lightbox" onClick={onClose}>
      {r.has_thumb ? <img src={previewUrl(r)} alt="" /> : <div className="noprev big">No preview available</div>}
      <button className="nav shut" onClick={onClose} title="Close (Esc)"><Icon name="close" /></button>
      <button className="nav prev" onClick={(e) => { e.stopPropagation(); onStep(-1) }} title="Previous (←)">‹</button>
      <button className="nav next" onClick={(e) => { e.stopPropagation(); onStep(1) }} title="Next (→)">›</button>
      <div className="lightbox-info" onClick={(e) => e.stopPropagation()}>
        <strong>{r.name}</strong><span className="muted">{position}</span>
        {r.analysis && <p>{r.analysis.description || r.analysis.caption}</p>}
      </div>
    </div>
  )
}
