import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { agentBrief, fa, folderName, setBase, type AppState, type FileRecord, type Opened, type Person, type Progress, type RunOptions } from './api'
import { Detail } from './Detail'
import { FilesHead, NO_FILTERS, type Filters, type Sort } from './FilesHead'
import { FolderMenu } from './FolderMenu'
import { Grid } from './Grid'
import { Home } from './Home'
import { Icon } from './Icon'
import { Lightbox } from './Lightbox'
import { Models } from './Models'
import { People, type Hunt } from './People'
import { Status } from './Status'

/** The parts of a run that come after everybody was found. */
const AFTER_PEOPLE = ['describe', 'export']

function haystack(r: FileRecord) {
  const a = r.analysis
  return [r.path, r.camera, r.lens, r.taken_at, a?.caption, a?.description, a?.tags.join(' '), a?.visible_text, a?.setting, a?.shot_type, a?.lighting, a?.colors.join(' '), r.faces.map((f) => f.person).join(' ')].filter(Boolean).join(' ').toLowerCase()
}

export function App() {
  const [app, setApp] = useState<AppState | null>(null)
  const [root, setRoot] = useState<string | null>(null)
  /** The first page, on top of an open folder. The work on the folder goes on. */
  const [home, setHome] = useState(false)
  const [opening, setOpening] = useState<string | null>(null)
  const [records, setRecords] = useState<Map<string, FileRecord>>(new Map())
  const [people, setPeople] = useState<Person[]>([])
  const [soFar, setSoFar] = useState<Person[]>([])
  const [person, setPerson] = useState<number | null>(null)
  const [running, setRunning] = useState(false)
  const [progress, setProgress] = useState<Progress | null>(null)
  /** Stopped by hand, and whether that was before everybody was found. */
  const [stopped, setStopped] = useState<{ cut: boolean } | null>(null)
  const [noFaces, setNoFaces] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [selected, setSelected] = useState<string | null>(null)
  const [lightbox, setLightbox] = useState(false)
  const [showModels, setShowModels] = useState(false)
  const [filters, setFilters] = useState<Filters>(NO_FILTERS)
  const [sort, setSort] = useState<Sort>('name')
  const [size, setSize] = useState(190)
  const [toast, setToast] = useState<string | null>(null)
  const [dragging, setDragging] = useState(false)
  const searchRef = useRef<HTMLInputElement>(null)
  const openRoot = useRef<string | null>(null)
  const lastRun = useRef<RunOptions>({ describe: false })

  const refreshApp = useCallback(() => fa.invoke<AppState>('state').then(setApp), [])
  const readAll = useCallback(() => {
    // An answer about a folder that is no longer open is dropped.
    const asked = openRoot.current
    fa.invoke<FileRecord[]>('records').then((list) => { if (openRoot.current === asked) setRecords(new Map(list.map((r) => [r.path, r]))) })
    fa.invoke<Person[]>('people').then((list) => { if (openRoot.current === asked) { setPeople(list); setSoFar([]) } })
  }, [])
  const start = useCallback((opts: RunOptions) => {
    lastRun.current = opts
    setStopped(null); setError(null); setNoFaces(false); setSoFar([])
    fa.invoke('run', opts)
  }, [])
  const loadFolder = useCallback((res: Opened | null) => {
    setOpening(null)
    if (!res) return
    openRoot.current = res.root
    setBase(res.root)
    setRoot(res.root)
    setRecords(new Map(res.records.map((r) => [r.path, r])))
    setPeople([]); setSelected(null); setLightbox(false); setProgress(null); setPerson(null); setFilters(NO_FILTERS); setHome(false)
    // People found on an earlier visit show at once; the scan that starts below adds the new ones.
    readAll()
    refreshApp()
    start({ describe: false })
  }, [refreshApp, readAll, start])
  const flash = (m: string) => { setToast(m); setTimeout(() => setToast(null), 2200) }
  const pick = useCallback(() => { fa.invoke<Opened | null>('pick-folder').then(loadFolder) }, [loadFolder])
  const openFolder = useCallback((dir: string, missing = 'That folder is no longer there') => {
    if (dir === openRoot.current) { setHome(false); return }
    fa.invoke<Opened | null>('open-folder', dir).then((res) => { loadFolder(res); if (!res) { flash(missing); refreshApp() } })
  }, [loadFolder, refreshApp])
  const goHome = () => { setHome(true); setSelected(null); refreshApp() }

  useEffect(() => { fa.invoke('initial').then(loadFolder) }, []) // eslint-disable-line

  useEffect(() => {
    refreshApp()
    const offs = [
      fa.on('opening', (dir: string) => setOpening(dir)),
      fa.on('running', (v: boolean) => { setRunning(v); setProgress(null); if (!v) readAll() }),
      fa.on('error', (m: string) => setError(m)),
      fa.on('progress', (p: Progress) => {
        if (p.stage === 'no-faces') { setNoFaces(true); return }
        if (p.stage !== 'export') setProgress(p)
        if (p.people.length) setSoFar(p.people)
        if (!p.changed.length) return
        if (p.changed.includes('*')) readAll()
        else fa.invoke<FileRecord[]>('records', p.changed).then((list) => setRecords((prev) => { const next = new Map(prev); for (const r of list) next.set(r.path, r); return next }))
      }),
    ]
    return () => offs.forEach((off) => off())
  }, [refreshApp, readAll])

  const chosen = people.find((p) => p.id === person) ?? null
  const chosenId = chosen?.id
  const visible = useMemo(() => {
    const words = filters.query.toLowerCase().split(/\s+/).filter(Boolean)
    const list = [...records.values()].filter((r) => {
      if (filters.kind === 'photo' && r.kind === 'video') return false
      if (filters.kind === 'video' && r.kind !== 'video') return false
      if (filters.state === 'described' && !r.analysis) return false
      if (filters.state === 'pending' && (r.analysis || r.status === 'error')) return false
      if (filters.state === 'problem' && !r.error) return false
      if (chosenId !== undefined && !r.faces.some((f) => f.person_id === chosenId)) return false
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
  }, [records, filters, sort, chosenId])

  const index = selected ? visible.findIndex((r) => r.path === selected) : -1
  const current = index >= 0 ? visible[index] : selected ? records.get(selected) ?? null : null
  const step = useCallback((delta: number) => {
    if (!visible.length) return
    const next = visible[Math.max(0, Math.min(visible.length - 1, (index < 0 ? 0 : index + delta)))]
    setSelected(next.path)
  }, [visible, index])
  const atHome = home || !root

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement
      const typing = ['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName)
      if ((e.metaKey || e.ctrlKey) && e.key === 'f') { e.preventDefault(); searchRef.current?.focus(); return }
      if ((e.metaKey || e.ctrlKey) && e.key === 'o') { e.preventDefault(); pick(); return }
      if (e.key === 'Escape') {
        if (typing) target.blur()
        else if (lightbox) setLightbox(false)
        else if (showModels) setShowModels(false)
        else if (selected) setSelected(null)
        else setPerson(null)
        return
      }
      if (typing || showModels || atHome) return
      // Space and Enter press the button that has the focus, unless that button is a picture.
      if ((e.key === ' ' || e.key === 'Enter') && target.closest('button:not(.tile)')) return
      if (e.key === ' ') { e.preventDefault(); if (current) setLightbox((v) => !v) }
      else if (e.key === 'ArrowRight') { e.preventDefault(); step(1) }
      else if (e.key === 'ArrowLeft') { e.preventDefault(); step(-1) }
      else if (e.key === 'ArrowDown' && !lightbox) { e.preventDefault(); step(+(document.documentElement.dataset.cols ?? 1)) }
      else if (e.key === 'ArrowUp' && !lightbox) { e.preventDefault(); step(-(document.documentElement.dataset.cols ?? 1)) }
      else if (e.key === 'Enter' && current) fa.invoke('open-file', current.path)
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [current, selected, lightbox, showModels, atHome, step, pick])

  const model = app?.models.find((m) => m.id === app.settings.modelId)
  const ready = !!app && (!!app.settings.endpoint || !!model?.installed)
  const total = records.size
  const count = useMemo(() => {
    const all = [...records.values()]
    return {
      videos: all.filter((r) => r.kind === 'video').length,
      described: all.filter((r) => r.analysis).length,
      problems: all.filter((r) => r.error).length,
      pending: all.filter((r) => r.has_thumb && !r.analysis).length,
    }
  }, [records])

  const stop = () => { setStopped({ cut: !progress || !AFTER_PEOPLE.includes(progress.stage) }); fa.invoke('stop') }
  const rescan = () => start({ describe: false })
  const findPeople = () => fa.invoke<AppState>('settings', { faces: true }).then((a) => { setApp(a); rescan() })
  const forget = (dir: string) => fa.invoke<AppState>('settings', { recentFolders: app!.recents.map((f) => f.path).filter((p) => p !== dir) }).then(setApp)

  useEffect(() => fa.onDrop((paths) => { if (paths[0]) openFolder(paths[0], 'Drop a folder, not a single file') }, setDragging), [openFolder])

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
  const hunt: Hunt = noFaces ? 'failed'
    : !app.settings.faces ? 'off'
      : running && !(progress && AFTER_PEOPLE.includes(progress.stage)) ? (progress && ['faces', 'people'].includes(progress.stage) ? 'looking' : 'waiting')
        : stopped?.cut ? 'cut' : 'done'
  const modelName = app.settings.endpoint ? 'Own server' : model?.installed ? model.name : null
  const others = app.recents.filter((f) => f.here && f.path !== root).map((f) => f.path)

  return (
    <div className={`app ${fa.platform === 'darwin' ? 'mac' : ''}`}>
      <header className="bar" data-tauri-drag-region>
        {atHome ? <strong data-tauri-drag-region>filterAssist</strong> : (<>
          <button className="btn" onClick={goHome} title="All your folders"><Icon name="home" />Home</button>
          <FolderMenu root={root} others={others} running={running} onPick={pick} onOpen={openFolder} onRescan={rescan} />
        </>)}
        <div className="spacer" data-tauri-drag-region />
        {!atHome && <Status opening={opening && folderName(opening)} running={running} stopped={!!stopped} progress={progress} total={total} described={count.described} pending={count.pending} ready={ready}
          onStop={stop} onContinue={() => start(lastRun.current)} onDescribe={() => start({ describe: true })} onSettings={() => setShowModels(true)} />}
        <button className="btn" onClick={() => setShowModels(true)} title="Models and settings"><Icon name="settings" /><span>Settings{modelName && <span className="model-name"> · {modelName}</span>}</span></button>
        {!atHome && total > 0 && <button className="btn" onClick={() => { fa.invoke('copy', agentBrief(root, total)); flash('Copied. Paste it into Claude or another AI agent') }} title="Copies a short text that tells an AI agent where everything about this folder is"><Icon name="copy" />Copy for AI agent</button>}
      </header>
      {error && (
        <div className="trouble">
          <Icon name="alert" /><span title={error}>{error.split('\n')[0]}</span>
          <div className="spacer" />
          {!running && root && <button className="btn" onClick={() => start(lastRun.current)}>Try again</button>}
          <button className="icon" onClick={() => setError(null)} title="Close"><Icon name="close" /></button>
        </div>
      )}

      {atHome ? (
        <Home recents={app.recents} root={root} opening={opening} running={running} progress={progress} onPick={pick} onOpen={openFolder} onForget={forget} />
      ) : (<>
        {total > 0 && <People key={root} people={people} soFar={soFar} hunt={hunt} chosen={chosen} onChoose={setPerson} onChanged={readAll} onFind={findPeople} onRetry={rescan} />}
        {total > 0 && <FilesHead shown={visible.length} total={total} videos={count.videos} problems={count.problems} filters={filters} onFilters={setFilters} sort={sort} onSort={setSort} size={size} onSize={setSize} searchRef={searchRef} />}
        <main className="body">
          <Grid records={visible} size={size} selected={selected} onSelect={setSelected} onOpen={(p) => { setSelected(p); setLightbox(true) }}>
            {total > 0 ? (<>
              <h2>Nothing matches</h2><p className="muted">No photo or video fits the search and filters.</p>
              <button className="btn" onClick={() => { setFilters(NO_FILTERS); setPerson(null) }}>Clear search and filters</button>
            </>) : running || opening ? <p className="muted">Looking for photos and videos…</p> : (<>
              <h2>No photos or videos in this folder</h2><p className="muted">Folders inside it were looked through too.</p>
              <div className="row"><button className="btn primary" onClick={pick}>Choose another folder</button><button className="btn" onClick={rescan}>Look again</button></div>
            </>)}
          </Grid>
          {current && <Detail key={current.path} record={current} running={running} onClose={() => setSelected(null)} onTag={(query) => setFilters({ ...filters, query })} onPerson={setPerson} onSaved={(r) => setRecords((prev) => new Map(prev).set(r.path, r))} onRedo={() => (ready ? start({ describe: true, redescribe: true, only: [current.path] }) : setShowModels(true))} onZoom={() => setLightbox(true)} flash={flash} />}
        </main>
      </>)}

      {lightbox && current && !atHome && <Lightbox record={current} onClose={() => setLightbox(false)} onStep={step} position={`${index + 1} / ${visible.length}`} />}
      {showModels && <Models app={app} setApp={setApp} onClose={() => setShowModels(false)} />}
      {dragging && <div className="dropzone">Drop a folder to open it</div>}
      {toast && <div className="toast">{toast}</div>}
    </div>
  )
}
