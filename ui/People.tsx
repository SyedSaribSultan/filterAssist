import { useState } from 'react'
import { fa, faceUrl, type FaceTag, type Person } from './api'

/** How much of the head around the face box is shown, as a share of the box. */
const ROOM = 0.25

/** A round picture of one face, cut out of the preview the face was found in. */
export function Face({ face, size }: { face: FaceTag; size: number }) {
  return (
    <span className="face" style={{ width: size, height: size }}>
      <img src={faceUrl(face)} alt="" draggable={false} style={{ width: `${100 / (face.w * (1 + 2 * ROOM))}%`, transform: `translate(${-(face.x - ROOM * face.w) * 100}%, ${-(face.y + face.h / 2) * 100}%)` }} />
    </span>
  )
}

interface Props {
  people: Person[]
  selected: number | null
  onSelect: (id: number | null) => void
  /** Names or groups changed, so records and people have to be read again. */
  onChanged: () => void
}

/** Everybody in the folder as a row of faces. Press one to see only their files. */
export function People({ people, selected, onSelect, onChanged }: Props) {
  const [all, setAll] = useState(false)
  const once = people.filter((p) => p.files < 2 && !p.name).length
  const shown = people.filter((p) => all || p.files > 1 || p.name || p.id === selected)
  const current = people.find((p) => p.id === selected)
  const rename = async (name: string) => { if (current && name.trim() !== (current.name ?? '')) { await fa.invoke('name-person', current.id, name); onChanged() } }
  const join = async (kept: number) => { if (current) { await fa.invoke('join-people', current.id, kept); onSelect(kept); onChanged() } }

  return (
    <div className="people">
      <div className="people-row">
        {shown.map((p) => (
          <button key={p.id} className={`person ${p.id === selected ? 'on' : ''}`} onClick={() => onSelect(p.id === selected ? null : p.id)} title={`${p.label}: ${p.files} ${p.files === 1 ? 'file' : 'files'}`}>
            <Face face={p.cover} size={28} /><span className="person-name">{p.label}</span><span className="muted">{p.files}</span>
          </button>
        ))}
        {once > 0 && <button className="person" onClick={() => setAll((v) => !v)}>{all ? 'Hide people seen once' : `${once} seen once`}</button>}
      </div>
      {current && (
        <div className="people-edit">
          <input key={current.id} defaultValue={current.name ?? ''} placeholder="Name this person" onBlur={(e) => rename(e.target.value)} onKeyDown={(e) => { if (e.key === 'Enter') e.currentTarget.blur() }} />
          {people.length > 1 && (
            <select value="" onChange={(e) => join(+e.target.value)} title="Use this when one person was split into two">
              <option value="" disabled>Same person as…</option>
              {people.filter((p) => p.id !== current.id).map((p) => <option key={p.id} value={p.id}>{p.label}</option>)}
            </select>
          )}
        </div>
      )}
    </div>
  )
}
