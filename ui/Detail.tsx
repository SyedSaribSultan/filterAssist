import { useState } from 'react'
import { fa, factList, fileUrl, previewUrl, type Analysis, type FileRecord } from './api'
import { Icon } from './Icon'
import { Face } from './People'

interface Props {
  record: FileRecord
  running: boolean
  onClose: () => void
  onTag: (tag: string) => void
  /** Show only the files of this person. */
  onPerson: (id: number) => void
  onSaved: (r: FileRecord) => void
  onRedo: () => void
  onZoom: () => void
  flash: (m: string) => void
}

const PLAYABLE = new Set(['mp4', 'm4v', 'webm', 'mov', 'ogv'])
const EMPTY: Analysis = { caption: '', description: '', tags: [], visible_text: '', shot_type: '', setting: '', lighting: '', colors: [], people: 0 }

export function Detail({ record: r, running, onClose, onTag, onPerson, onSaved, onRedo, onZoom, flash }: Props) {
  const a = r.analysis
  const [editing, setEditing] = useState(false)
  const [draft, setDraft] = useState('')
  const [tagDraft, setTagDraft] = useState('')
  const [showAll, setShowAll] = useState(false)
  const [videoFailed, setVideoFailed] = useState(false)

  const save = async () => {
    const tags = tagDraft.split(',').map((t) => t.trim().toLowerCase()).filter(Boolean)
    const next = await fa.invoke<FileRecord>('edit', r.path, { ...(a ?? EMPTY), description: draft.trim(), tags })
    if (next) onSaved(next)
    setEditing(false)
  }
  // A video can show one person in several frames; each person is listed once.
  const faces = r.faces.filter((f, i) => r.faces.findIndex((o) => o.person_id === f.person_id) === i)
  const meta = Object.entries(r.meta).filter(([, v]) => v !== '' && v != null)

  return (
    <aside className="detail">
      <div className="detail-head">
        <strong title={r.path}>{r.name}</strong>
        <button className="icon" onClick={onClose} title="Close (Esc)"><Icon name="close" /></button>
      </div>
      <div className="detail-scroll">
        <div className="stage" onDoubleClick={onZoom}>
          {r.kind === 'video' && PLAYABLE.has(r.ext) && !videoFailed
            ? <video src={fileUrl(r)} poster={r.has_thumb ? previewUrl(r) : undefined} controls preload="none" onError={() => setVideoFailed(true)} />
            : r.has_thumb ? <img src={previewUrl(r)} alt="" onClick={onZoom} /> : <div className="noprev big">No preview available</div>}
        </div>
        <div className="path">{r.path}</div>
        <div className="chips">{factList(r).map((f) => <span key={f}>{f}</span>)}</div>
        {r.taken_at && <div className="muted small">Captured {r.taken_at.replace('T', ' at ')}</div>}

        {faces.length > 0 && (
          <section>
            <h3>People</h3>
            <div className="tags">{faces.map((f) => <button key={f.id} className="who" onClick={() => onPerson(f.person_id)} title="Show only files with this person"><Face face={f} size={22} /><span className="person-name">{f.person}</span></button>)}</div>
          </section>
        )}

        <section>
          <h3>Description {r.edited && <em>edited by you</em>}{r.inherited_from && <em title={r.inherited_from}>shared with a near-identical frame</em>}</h3>
          {editing ? (
            <>
              <textarea value={draft} onChange={(e) => setDraft(e.target.value)} rows={8} autoFocus />
              <label className="small muted">Tags, separated by commas</label>
              <input value={tagDraft} onChange={(e) => setTagDraft(e.target.value)} />
              <div className="row"><button className="btn primary" onClick={save}>Save</button><button className="btn" onClick={() => setEditing(false)}>Cancel</button></div>
            </>
          ) : a ? (
            <>
              {a.caption && <p className="caption">{a.caption}</p>}
              <p>{a.description}</p>
              {a.visible_text && <p className="small"><span className="muted">Text in frame: </span>{a.visible_text}</p>}
              <div className="tags">{a.tags.map((t) => <button key={t} onClick={() => onTag(t)} title="Search for this tag">{t}</button>)}</div>
              <dl className="kv">
                {a.shot_type && <><dt>Shot</dt><dd>{a.shot_type}</dd></>}
                {a.setting && <><dt>Setting</dt><dd>{a.setting}</dd></>}
                {a.lighting && <><dt>Light</dt><dd>{a.lighting}</dd></>}
                {a.colors.length > 0 && <><dt>Colours</dt><dd>{a.colors.join(', ')}</dd></>}
                <dt>People</dt><dd>{a.people}</dd>
                {r.model && <><dt>Written by</dt><dd>{r.model}</dd></>}
              </dl>
            </>
          ) : <p className="muted">{r.error ?? 'Not described yet.'}</p>}
          {!editing && (
            <div className="row">
              <button className="btn" onClick={() => { setDraft(a?.description ?? ''); setTagDraft((a?.tags ?? []).join(', ')); setEditing(true) }}>Edit</button>
              <button className="btn" onClick={onRedo} disabled={running || !r.has_thumb}>{a ? 'Describe again' : 'Describe this'}</button>
              {a && <button className="btn" onClick={() => { fa.invoke('copy', a.description); flash('Description copied') }}>Copy</button>}
            </div>
          )}
        </section>

        <section>
          <div className="row">
            <button className="btn" onClick={() => fa.invoke('open-file', r.path)}>Open</button>
            <button className="btn" onClick={() => fa.invoke('reveal', r.path)}>{fa.platform === 'darwin' ? 'Show in Finder' : 'Show in folder'}</button>
            <button className="btn" onClick={() => { fa.invoke('copy', r.path); flash('Path copied') }}>Copy path</button>
          </div>
        </section>

        {meta.length > 0 && (
          <section>
            <h3><button className="link" onClick={() => setShowAll((v) => !v)}>{showAll ? 'Hide' : 'Show'} all file details ({meta.length})</button></h3>
            {showAll && <dl className="kv">{meta.map(([k, v]) => <div key={k} style={{ display: 'contents' }}><dt>{k}</dt><dd>{Array.isArray(v) ? v.join(', ') : String(v)}</dd></div>)}</dl>}
          </section>
        )}
      </div>
    </aside>
  )
}
