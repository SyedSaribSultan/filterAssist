import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { agentBrief, fa, setBase, type AppState, type FileRecord, type Opened, type Person, type Progress } from './api'
import { Grid } from './Grid'
import { Detail } from './Detail'
import { Lightbox } from './Lightbox'
import { Models } from './Models'
import { People } from './People'

type KindFilter = 'all' | 'photo' | 'video'
type StateFilter = 'all' | 'described' | 'pending' | 'problem'
type Sort = 'name' | 'date' | 'size'

const STAGE_LABEL: Record<string, string> = { tools: 'Setting up', scan: 'Scanning', metadata: 'Reading file details', previews: 'Making previews', faces: 'Finding faces', people: 'Grouping people', describe: 'Describing', export: 'Saving index' }

function haystack(r: FileRecord) {
  const a = r.analysis
  return [r.path, r.camera, r.lens, r.taken_at, a?.caption, a?.description, a?.tags.join(' '), a?.visible_text, a?.setting, a?.shot_type, a?.lighting, a?.colors.join(' '), r.faces.map((f) => f.person).join(' ')].filter(Boolean).join(' ').toLowerCase()
}

export function App() {
  const [app, setApp] = useState<AppState | null>(null)
  const [root, setRoot] = useState<string | null>(null)
  const [records, setRecords] = useState<Map<string, FileRecord>>(new Map())
  const [people, setPeople] = useState<Person[]>([])
  const [person, setPerson] = useState<number | null>(null)
  const [running, setRunning] = useState(false)
  const [progress, setProgress] = useState<Progress | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [selected, setSelected] = useState<string | null>(null)
  const [lightbox, setLightbox] = useState(false)
  const [showModels, setShowModels] = useState(false)
  const [query, setQuery] = useState('')
  const [kind, setKind] = useState<KindFilter>('all')
  const [stateFilter, setStateFilter] = useState<StateFilter>('all')
  const [sort, setSort] = useState<Sort>('name')
  const [size, setSize] = useState(190)
  const [toast, setToast] = useState<string | null>(null)
  const [dragging, setDragging] = useState(false)
  const searchRef = useRef<HTMLInputElement>(null)

  const refreshApp = useCallback(() => fa.invoke<AppState>('state').then(setApp), [])
  const readAll = useCallback(() => {
    fa.invoke<FileRecord[]>('records').then((list) => setRecords(new Map(list.map((r) => [r.path, r]))))
    fa.invoke<Person[]>('people').then(setPeople)
  }, [])
  const loadFolder = useCallback((res: Opened | null) => {
    if (!res) return
    setBase(res.root)
    setRoot(res.root)
    setRecords(new Map(res.records.map((r) => [r.path, r])))
    setSelected(null); setProgress(null); setError(null); setPerson(null)
    // People found on an earlier visit show at once; the scan that starts below adds the new ones.
    fa.invoke<Person[]>('people').then(setPeople)
    refreshApp()
    fa.invoke('run', { describe: false })
  }, [refreshApp])

  useEffect(() => { fa.invoke('initial').then(loadFolder) }, []) // eslint-disable-line

  useEffect(() => {
    refreshApp()
    const offs = [
      fa.on('running', (v: boolean) => { setRunning(v); if (!v) { setProgress(null); readAll() } }),
      fa.on('error', (m: string) => setError(m)),
      fa.on('progress', (p: Progress) => {
        if (p.stage !== 'export') setProgress(p)
        if (!p.changed?.length) return
        if (p.changed.includes('*')) readAll()
        else fa.invoke<FileRecord[]>('records', p.changed).then((list) => setRecords((prev) => { const next = new Map(prev); for (const r of list) next.set(r.path, r); return next }))
      }),
    ]
    return () => offs.forEach((off) => off())
  }, [refreshApp, readAll])

  const visible = useMemo(() => {
    const words = query.toLowerCase().split(/\s+/).filter(Boolean)
    const list = [...records.values()].filter((r) => {
      if (kind === 'photo' && r.kind === 'video') return false
      if (kind === 'video' && r.kind !== 'video') return false
      if (stateFilter === 'described' && !r.analysis) return false
      if (stateFilter === 'pending' && (r.analysis || r.status === 'error')) return false
      if (stateFilter === 'problem' && !r.error) return false
      if (person !== null && !r.faces.some((f) => f.person_id === person)) return false
      if (!words.length) return true
      const h = haystack(r)
      return words.every((w) => h.includes(w))
    })
    const cmp: Record<Sort, (a: FileRecord, b: FileRecord) => number> = {
      name: (a, b) => a.path.localeCompare(b.path, undefined, { numeric: true }),
      date: (a, b) => (a.taken_at ?? '9').localeCompare(b.taken_at ?? '9') || a.path.localeCompare(b.path),
      size: (a, b) => b.size - a.size,
    }
    return list.sort(cmp[sort])
  }, [records, query, kind, stateFilter, sort, person])

  const index = selected ? visible.findIndex((r) => r.path === selected) : -1
  const current = index >= 0 ? visible[index] : selected ? records.get(selected) ?? null : null
  const step = useCallback((delta: number) => {
    if (!visible.length) return
    const next = visible[Math.max(0, Math.min(visible.length - 1, (index < 0 ? 0 : index + delta)))]
    setSelected(next.path)
  }, [visible, index])

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const typing = ['INPUT', 'TEXTAREA', 'SELECT'].includes((e.target as HTMLElement).tagName)
      if ((e.metaKey || e.ctrlKey) && e.key === 'f') { e.preventDefault(); searchRef.current?.focus(); return }
      if ((e.metaKey || e.ctrlKey) && e.key === 'o') { e.preventDefault(); fa.invoke('pick-folder').then(loadFolder); return }
      if (e.key === 'Escape') { if (typing) (e.target as HTMLElement).blur(); else if (lightbox) setLightbox(false); else if (showModels) setShowModels(false); else setSelected(null); return }
      if (typing || showModels) return
      if (e.key === ' ') { e.preventDefault(); if (current) setLightbox((v) => !v) }
      else if (e.key === 'ArrowRight') { e.preventDefault(); step(1) }
      else if (e.key === 'ArrowLeft') { e.preventDefault(); step(-1) }
      else if (e.key === 'ArrowDown' && !lightbox) { e.preventDefault(); step(+(document.documentElement.dataset.cols ?? 1)) }
      else if (e.key === 'ArrowUp' && !lightbox) { e.preventDefault(); step(-(document.documentElement.dataset.cols ?? 1)) }
      else if (e.key === 'Enter' && current) fa.invoke('open-file', current.path)
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [current, lightbox, showModels, step, loadFolder])

  const flash = (m: string) => { setToast(m); setTimeout(() => setToast(null), 2200) }
  const model = app?.models.find((m) => m.id === app.settings.modelId)
  const ready = !!app && (!!app.settings.endpoint || !!model?.installed)
  const total = records.size
  const described = useMemo(() => [...records.values()].filter((r) => r.analysis).length, [records])
  const problems = useMemo(() => [...records.values()].filter((r) => r.error).length, [records])
  const pending = useMemo(() => [...records.values()].filter((r) => r.has_thumb && !r.analysis).length, [records])

  const describeAll = () => { if (!ready) { setShowModels(true); return } setError(null); fa.invoke('run', { describe: true }) }

  useEffect(() => fa.onDrop((paths) => {
    if (paths[0]) fa.invoke<Opened | null>('open-folder', paths[0]).then((res) => (res ? loadFolder(res) : flash('Drop a folder, not a single file')))
  }, setDragging), [loadFolder]) // eslint-disable-line

  // Diagnostics for development: report what the window is showing when FILTERASSIST_DEBUG is set.
  useEffect(() => {
    if (!app?.debug) return
    const timer = setInterval(() => {
      const imgs = [...document.images]
      fa.invoke('debug', `${document.body.innerText}\n---\nimages: ${imgs.length}, loaded: ${imgs.filter((i) => i.complete && i.naturalWidth > 0).length}, first: ${imgs[0]?.src ?? ''}`)
    }, 3000)
    return () => clearInterval(timer)
  }, [app?.debug])

  if (!app) return null
  const mac = fa.platform === 'darwin'

  return (
    <div className={`app ${mac ? 'mac' : ''}`}>
      <header className="bar" data-tauri-drag-region>
        <button className="folder" onClick={() => fa.invoke('pick-folder').then(loadFolder)} title="Open a folder">
          <span className="logo">fA</span>
          <span className="folder-name">{root ? root.split(/[\\/]/).pop() : 'filterAssist'}</span>
        </button>
        {root && (
          <>
            <input ref={searchRef} className="search" placeholder="Search descriptions, tags, cameras…" value={query} onChange={(e) => setQuery(e.target.value)} />
            <div className="seg">
              {(['all', 'photo', 'video'] as const).map((k) => <button key={k} className={kind === k ? 'on' : ''} onClick={() => setKind(k)}>{k === 'all' ? 'All' : k === 'photo' ? 'Photos' : 'Videos'}</button>)}
            </div>
            <select value={stateFilter} onChange={(e) => setStateFilter(e.target.value as StateFilter)} title="Filter by status">
              <option value="all">Any status</option><option value="described">Described</option><option value="pending">Not described</option><option value="problem">Problems</option>
            </select>
            <select value={sort} onChange={(e) => setSort(e.target.value as Sort)} title="Sort">
              <option value="name">By name</option><option value="date">By capture time</option><option value="size">By size</option>
            </select>
            <input className="zoom" type="range" min={110} max={420} value={size} onChange={(e) => setSize(+e.target.value)} title="Thumbnail size" />
          </>
        )}
        <div className="spacer" data-tauri-drag-region />
        <button className="pill" onClick={() => setShowModels(true)} title="Models and settings">
          <span className={`dot ${ready ? 'ok' : 'warn'}`} />{app.settings.endpoint ? 'Custom endpoint' : model ? model.name : 'Choose a model'}
        </button>
        {root && (running
          ? <button className="btn" onClick={() => fa.invoke('stop')}>Stop</button>
          : <button className="btn primary" onClick={describeAll} disabled={!running && pending === 0}>{total > 0 && pending === 0 ? 'All described' : described ? `Describe ${pending} more` : 'Describe all'}</button>)}
        {root && <button className="btn" onClick={() => { fa.invoke('copy', agentBrief(root, total)); flash('Instructions for your AI agent copied') }} title="Copy a short brief you can paste into Claude or another agent">Copy for agent</button>}
      </header>

      {!root ? (
        <Welcome app={app} onPick={() => fa.invoke('pick-folder').then(loadFolder)} onRecent={(dir) => fa.invoke('open-folder', dir).then((res) => (res ? loadFolder(res) : flash('That folder is no longer available')))} onModels={() => setShowModels(true)} ready={ready} />
      ) : (
        <>
        {people.length > 0 && <People people={people} selected={person} onSelect={setPerson} onChanged={readAll} />}
        <main className="body">
          <Grid records={visible} size={size} selected={selected} onSelect={setSelected} onOpen={(p) => { setSelected(p); setLightbox(true) }} empty={total === 0 ? (running ? 'Looking for photos and videos…' : 'No photos or videos found in this folder.') : 'Nothing matches these filters.'} />
          {current && <Detail key={current.path} record={current} running={running} onClose={() => setSelected(null)} onTag={(t) => setQuery(t)} onPerson={setPerson} onSaved={(r) => setRecords((prev) => new Map(prev).set(r.path, r))} onRedo={() => (ready ? fa.invoke('run', { describe: true, redescribe: true, only: [current.path] }) : setShowModels(true))} onZoom={() => setLightbox(true)} flash={flash} />}
        </main>
        </>
      )}

      {root && (
        <footer className="status">
          {error ? <span className="err" title={error}>{error.split('\n')[0]}</span>
            : running && progress ? (
              <>
                <span>{progress.message && progress.stage === 'tools' ? progress.message : STAGE_LABEL[progress.stage]}{progress.total > 1 && progress.stage !== 'tools' ? ` ${progress.done} of ${progress.total}` : ''}{progress.message && progress.stage === 'describe' ? ` · ${progress.message}` : ''}</span>
                <div className="meter"><div style={{ width: `${progress.total ? (progress.done / progress.total) * 100 : 0}%` }} /></div>
              </>
            ) : <span>{visible.length === total ? `${total} files` : `${visible.length} of ${total} files`} · {described} described{problems ? ` · ${problems} with problems` : ''}</span>}
          <div className="spacer" />
          <select className="pace" value={app.settings.pace} onChange={(e) => fa.invoke<AppState>('settings', { pace: e.target.value }).then(setApp)} title="How hard to work the computer. Automatic watches heat, battery and the model's speed, and rests between files when needed. Changes apply to the next run.">
            <option value="auto">Pace: automatic</option><option value="cool">Pace: cool and quiet</option><option value="fast">Pace: full speed</option>
          </select>
          <span className="hint">Space preview · ←→ move · {mac ? '⌘' : 'Ctrl+'}F search</span>
        </footer>
      )}

      {lightbox && current && <Lightbox record={current} onClose={() => setLightbox(false)} onStep={step} position={`${index + 1} / ${visible.length}`} />}
      {showModels && <Models app={app} setApp={setApp} onClose={() => setShowModels(false)} />}
      {dragging && <div className="dropzone">Drop a folder to index it</div>}
      {toast && <div className="toast">{toast}</div>}
    </div>
  )
}

function Welcome({ app, onPick, onRecent, onModels, ready }: { app: AppState; onPick: () => void; onRecent: (dir: string) => void; onModels: () => void; ready: boolean }) {
  return (
    <main className="welcome">
      <h1>Make a shoot readable.</h1>
      <p>Pick a folder of photos and videos. A small AI model on this computer describes every file and writes an index that you can browse here and hand to an AI agent. Nothing leaves your machine.</p>
      <div className="welcome-actions">
        <button className="btn primary big" onClick={onPick}>Choose a folder</button>
        <button className="btn big" onClick={onModels}>{ready ? 'Models and settings' : 'Download a model'}</button>
      </div>
      <p className="muted">or drop a folder anywhere in this window</p>
      {app.settings.recentFolders.length > 0 && (
        <div className="recent">
          <h2>Recent</h2>
          {app.settings.recentFolders.map((dir) => <button key={dir} onClick={() => onRecent(dir)}><strong>{dir.split(/[\\/]/).pop()}</strong><span>{dir}</span></button>)}
        </div>
      )}
    </main>
  )
}
