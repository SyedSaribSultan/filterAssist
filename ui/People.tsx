import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import { fa, faceUrl, type FaceTag, type Person } from './api'
import { Icon } from './Icon'
import { Popover } from './Popover'

/** How much of the head around the face box is shown, as a share of the box. */
const ROOM = 0.25
/** Width of one person plus the gap after it. The same numbers are in styles.css. */
const STEP = 96
/** People seen in one file only are folded away once there are more of them than this. */
const FEW = 6

/** A round picture of one face, cut out of the preview the face was found in. */
export function Face({ face, size }: { face: FaceTag; size: number }) {
  return (
    <span className="face" style={{ width: size, height: size }}>
      <img src={faceUrl(face)} alt="" draggable={false} style={{ width: `${100 / (face.w * (1 + 2 * ROOM))}%`, transform: `translate(${-(face.x - ROOM * face.w) * 100}%, ${-(face.y + face.h / 2) * 100}%)` }} />
    </span>
  )
}

function Tile({ person: p, on, disabled, onPress }: { person: Person; on?: boolean; disabled?: boolean; onPress: () => void }) {
  return (
    <button className={`person ${on ? 'on' : ''}`} disabled={disabled} aria-pressed={on} onClick={onPress} title={p.label}>
      <Face face={p.cover} size={64} /><span className="person-name">{p.label}</span><span className="muted">{p.files} {p.files === 1 ? 'file' : 'files'}</span>
    </button>
  )
}

/** Where the search for people is. */
export type Hunt = 'waiting' | 'looking' | 'done' | 'cut' | 'off' | 'failed'

interface Props {
  people: Person[]
  /** Everybody seen so far while faces are being looked for. */
  soFar: Person[]
  hunt: Hunt
  chosen: Person | null
  onChoose: (id: number | null) => void
  /** Names or groups changed, so records and people have to be read again. */
  onChanged: () => void
  onFind: () => void
  onRetry: () => void
}

/** Everybody in the folder, above the pictures. Press a face to see only that person's files. */
export function People({ people, soFar, hunt, chosen, onChoose, onChanged, onFind, onRetry }: Props) {
  const [all, setAll] = useState(false)
  const [room, setRoom] = useState(1)
  const row = useRef<HTMLDivElement>(null)
  useLayoutEffect(() => {
    const el = row.current!
    const watch = new ResizeObserver(() => setRoom(Math.max(1, Math.floor((el.clientWidth + 4) / STEP))))
    watch.observe(el)
    return () => watch.disconnect()
  }, [])

  const list = soFar.length ? soFar : people
  const saved = new Set(people.map((p) => p.id))
  const often = list.filter((p) => p.files > 1 || p.name)
  const main = often.length && list.length - often.length > FEW ? often : list
  let shown = all ? list : main.slice(0, room)
  // The chosen person stays in sight.
  if (chosen && !shown.some((p) => p.id === chosen.id)) shown = [...shown.slice(0, room - 1), chosen]

  const ghosts = !list.length && (hunt === 'waiting' || hunt === 'looking')
  const note: Record<Hunt, ReactNode> = {
    waiting: list.length || 'Faces come after the previews',
    looking: list.length ? `${list.length} so far, still looking…` : 'Looking for faces…',
    done: list.length || 'No faces in these pictures',
    cut: list.length ? `${list.length} so far. Stopped before everybody was found` : 'Stopped before everybody was found',
    off: 'Finding people is switched off',
    failed: 'Faces could not be looked for. The first time needs the internet.',
  }

  return (
    <section className="people">
      <div className="people-head">
        <h2>People</h2><span className="muted">{note[hunt]}</span>
        <div className="spacer" />
        {hunt === 'off' && <button className="btn" onClick={onFind}>Find people</button>}
        {hunt === 'failed' && <button className="btn" onClick={onRetry}>Try again</button>}
        {(all || shown.length < list.length) && list.length > 0 && <button className="btn" onClick={() => setAll((v) => !v)}>{all ? 'Show fewer' : `Show all ${list.length}`}</button>}
      </div>
      <div className="people-row" ref={row}>
        {ghosts && Array.from({ length: Math.min(6, room) }, (_, i) => <span key={i} className="person"><span className="face ghost" /></span>)}
        {shown.map((p) => <Tile key={p.id} person={p} on={p.id === chosen?.id} disabled={!saved.has(p.id)} onPress={() => onChoose(p.id === chosen?.id ? null : p.id)} />)}
      </div>
      {chosen && <Chosen key={chosen.id} person={chosen} others={people.filter((p) => p.id !== chosen.id)} onChoose={onChoose} onChanged={onChanged} />}
    </section>
  )
}

/** What can be done with the person whose files are showing. */
function Chosen({ person, others, onChoose, onChanged }: { person: Person; others: Person[]; onChoose: (id: number | null) => void; onChanged: () => void }) {
  const [name, setName] = useState(person.name ?? '')
  const [twin, setTwin] = useState<Person | null>(null)
  useEffect(() => setName(person.name ?? ''), [person.name])
  const save = () => fa.invoke('name-person', person.id, name.trim()).then(onChanged)
  const join = (kept: number) => fa.invoke('join-people', person.id, kept).then(() => { onChoose(kept); onChanged() })

  if (twin) return (
    <div className="chosen">
      <Face face={person.cover} size={28} /><Face face={twin.cover} size={28} />
      <span className="chosen-text">Are {person.label} and {twin.label} the same person? This cannot be undone.</span>
      <div className="spacer" />
      <button className="btn" onClick={() => setTwin(null)}>Cancel</button>
      <button className="btn primary" onClick={() => join(twin.id)}>Yes, put them together</button>
    </div>
  )
  return (
    <div className="chosen">
      <span className="chosen-text">Showing only {person.label}</span>
      <form className="row" onSubmit={(e) => { e.preventDefault(); save() }}>
        <input value={name} onChange={(e) => setName(e.target.value)} placeholder="Give this person a name" />
        {name.trim() !== (person.name ?? '') && <button className="btn primary">Save</button>}
      </form>
      {others.length > 0 && (
        <Popover label="Same person as…" title="For one person who was found twice">
          {(close) => (<>
            <h3>Who is this the same person as?</h3>
            <div className="picker">{others.map((p) => <Tile key={p.id} person={p} onPress={() => { close(); setTwin(p) }} />)}</div>
          </>)}
        </Popover>
      )}
      <div className="spacer" />
      <button className="btn" onClick={() => onChoose(null)}><Icon name="close" />Show everybody</button>
    </div>
  )
}
