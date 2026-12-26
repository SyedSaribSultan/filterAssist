import { useEffect, useState } from 'react'
import { fa, type AppState, type Settings } from './api'
import { Icon } from './Icon'

interface Dl { received?: number; total?: number; error?: string; checking?: boolean }

const MOD = fa.platform === 'darwin' ? '⌘' : 'Ctrl+'
const KEYS = [['Space', 'See the picture large'], ['Arrows', 'Go from picture to picture'], ['Enter', 'Open the file in its own app'], ['Esc', 'Close, or go one step back'], [`${MOD}F`, 'Search'], [`${MOD}O`, 'Open another folder']]

const seconds = (s: number) => `${s < 10 ? s.toFixed(1) : Math.round(s)} s per photo on this computer`

export function Models({ app, setApp, onClose }: { app: AppState; setApp: (a: AppState) => void; onClose: () => void }) {
  const [dl, setDl] = useState<Record<string, Dl>>({})
  const [repo, setRepo] = useState('')
  const [repoError, setRepoError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const s = app.settings
  const patch = (p: Partial<Settings>) => fa.invoke<AppState>('settings', p).then(setApp)

  useEffect(() => fa.on('model-progress', (p: { id: string; received?: number; total?: number; done?: boolean; error?: string; checking?: boolean }) => {
    setDl((prev) => {
      const next = { ...prev }
      if (p.done) delete next[p.id]
      else next[p.id] = { received: p.received ?? prev[p.id]?.received, total: p.total ?? prev[p.id]?.total, error: p.error, checking: p.checking }
      return next
    })
    if (p.done) fa.invoke<AppState>('state').then(setApp)
  }), [setApp])

  const start = (id: string) => { setDl((d) => ({ ...d, [id]: { received: 0, total: 0 } })); fa.invoke('model-download', id) }
  const add = async () => {
    setBusy(true); setRepoError(null)
    try { setApp(await fa.invoke<AppState>('model-add', repo)); setRepo('') } catch (e: any) { setRepoError(String(e?.message ?? e)) }
    setBusy(false)
  }

  return (
    <div className="modal-back" onClick={onClose}>
      <div className="modal" onClick={(e) => e.stopPropagation()}>
        <div className="modal-head">
          <div><h2>Settings</h2><p className="muted">This computer: {app.hardware.cpu || app.hardware.arch}, {app.hardware.ramGB} GB memory. Models run entirely on this machine.</p></div>
          <button className="icon" onClick={onClose} title="Close (Esc)"><Icon name="close" /></button>
        </div>
        <div className="modal-scroll">
          <h3>Models</h3>
          <div className="models">
            {app.models.map((m) => {
              const d = dl[m.id]
              const checking = !!d?.checking
              const active = d && !d.error && !checking
              const tooBig = m.minRamGB > app.hardware.ramGB
              const selected = s.modelId === m.id && !s.endpoint
              return (
                <div key={m.id} className={`model ${selected ? 'sel' : ''}`}>
                  <div className="model-main">
                    <div className="model-title">
                      <strong>{m.name}</strong>
                      {m.id === app.recommended && <span className="tag good">Recommended for this computer</span>}
                      {tooBig && <span className="tag warn">Needs {m.minRamGB} GB memory</span>}
                      {selected && <span className="tag">In use</span>}
                    </div>
                    <p>{m.blurb}</p>
                    {m.id === app.recommended && <p className="small">{app.recommendedReason}</p>}
                    <p className="muted small">{(m.sizeMB / 1000).toFixed(1)} GB download{m.speed && ` · ${seconds(m.speed.secondsPerPhoto)}`} · {m.license} · <a href={`https://huggingface.co/${m.repo}`} onClick={(e) => { e.preventDefault(); fa.invoke('open-url', `https://huggingface.co/${m.repo}`) }}>{m.repo}</a></p>
                    {active && <div className="meter wide"><div style={{ width: `${d.total ? ((d.received ?? 0) / d.total) * 100 : 0}%` }} /></div>}
                    {active && <p className="muted small">{((d.received ?? 0) / 1e9).toFixed(2)} of {((d.total || m.sizeMB * 1e6) / 1e9).toFixed(2)} GB</p>}
                    {checking && <p className="muted small">Timing one photo to see how fast it is on this computer…</p>}
                    {d?.error && <p className="small err">{d.error === 'Paused' ? 'Paused. Download again to continue where it stopped.' : d.error}</p>}
                  </div>
                  <div className="model-actions">
                    {checking ? null : active ? <button className="btn" onClick={() => fa.invoke('model-cancel', m.id)}>Pause</button>
                      : m.installed ? (<>
                        {!selected && <button className="btn primary" onClick={() => patch({ modelId: m.id, endpoint: '' })}>Use</button>}
                        <button className="btn" onClick={() => fa.invoke<AppState>('model-remove', m.id).then(setApp)}>Remove</button>
                      </>) : (<>
                        <button className="btn primary" onClick={() => start(m.id)}>{d?.error ? 'Continue' : 'Download'}</button>
                        {m.custom && <button className="btn" onClick={() => fa.invoke<AppState>('model-remove', m.id).then(setApp)}>Remove</button>}
                      </>)}
                  </div>
                </div>
              )
            })}
          </div>

          <h3>Add another model</h3>
          <p className="muted small">Paste any Hugging Face repository that contains GGUF files with a vision projector, for example <code>ggml-org/SmolVLM2-2.2B-Instruct-GGUF</code>.</p>
          <div className="row"><input value={repo} onChange={(e) => setRepo(e.target.value)} placeholder="owner/repository" onKeyDown={(e) => e.key === 'Enter' && repo && add()} /><button className="btn" disabled={!repo || busy} onClick={add}>{busy ? 'Checking…' : 'Add'}</button></div>
          {repoError && <p className="small err">{repoError}</p>}

          <h3>Descriptions</h3>
          <div className="form">
            <label>Length<select value={s.detail} onChange={(e) => patch({ detail: e.target.value as Settings['detail'] })}><option value="brief">Brief (1–2 sentences)</option><option value="standard">Standard (3–5 sentences)</option><option value="rich">Rich (6–10 sentences)</option></select></label>
            <label>Language<input value={s.language} onChange={(e) => patch({ language: e.target.value })} /></label>
            <label className="check"><input type="checkbox" checked={s.groupBursts} onChange={(e) => patch({ groupBursts: e.target.checked })} />Describe near-identical frames once (bursts, brackets)</label>
            <label className="check"><input type="checkbox" checked={s.faces} onChange={(e) => patch({ faces: e.target.checked })} />Find faces and group them into people. Applies the next time a folder is looked through</label>
            <label>Pace<select value={s.pace} onChange={(e) => patch({ pace: e.target.value as Settings['pace'] })}><option value="auto">Automatic: adapts to heat, battery and model speed</option><option value="cool">Cool and quiet: always rests, background priority</option><option value="fast">Full speed: rests only if the computer gets hot</option></select></label>
          </div>

          <h3>Advanced</h3>
          <div className="form">
            {fa.platform !== 'darwin' && <label>Processor<select value={s.backend} onChange={(e) => patch({ backend: e.target.value as Settings['backend'] })}><option value="auto">Automatic (graphics card, falls back to CPU)</option><option value="cuda">NVIDIA CUDA (larger download)</option><option value="cpu">CPU only</option></select></label>}
            <label>Use my own server instead<input value={s.endpoint} onChange={(e) => patch({ endpoint: e.target.value })} placeholder="http://localhost:11434 (Ollama, LM Studio…)" /></label>
            {s.endpoint && <label>Model name on that server<input value={s.endpointModel} onChange={(e) => patch({ endpointModel: e.target.value })} placeholder="qwen3.5:4b" /></label>}
          </div>

          <h3>Keys</h3>
          <dl className="kv">{KEYS.map(([key, what]) => <div key={key} style={{ display: 'contents' }}><dt>{key}</dt><dd>{what}</dd></div>)}</dl>
        </div>
      </div>
    </div>
  )
}
