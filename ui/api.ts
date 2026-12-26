import { convertFileSrc, invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWebview } from '@tauri-apps/api/webview'

export interface Analysis {
  caption: string; description: string; tags: string[]; visible_text: string
  shot_type: string; setting: string; lighting: string; colors: string[]; people: number
}
/** One face in a file. The box is in fractions of `image`, a picture in the thumbs folder. */
export interface FaceTag { id: number; person_id: number; person: string; image: string; x: number; y: number; w: number; h: number }
/** `label` is the name, or "Person 7" until somebody gives one. */
export interface Person { id: number; name: string | null; label: string; files: number; cover: FaceTag }
export interface FileRecord {
  id: number; path: string; name: string; ext: string; kind: 'image' | 'raw' | 'video'
  size: number; mtime: number; width: number | null; height: number | null; duration: number | null
  taken_at: string | null; camera: string | null; lens: string | null; meta: Record<string, unknown>
  has_thumb: boolean; status: string; analysis: Analysis | null; inherited_from: string | null
  edited: boolean; model: string | null; described_at: string | null; error: string | null
  faces: FaceTag[]
}
export interface Progress { stage: string; done: number; total: number; message?: string | null; changed: string[]; people: Person[] }
export interface RunOptions { describe: boolean; redescribe?: boolean; only?: string[] }
export interface Model {
  id: string; name: string; family: string; repo: string; file: string; mmproj: string
  sizeMB: number; minRamGB: number; license: string; video: boolean; blurb: string; tier: string
  custom: boolean; installed: boolean
  /** Measured on this computer: by the check after download, or by the last describe run. */
  speed: { secondsPerPhoto: number; photos: number; source: 'check' | 'run' } | null
}
export interface Settings {
  modelId: string | null; backend: 'auto' | 'cuda' | 'cpu'; endpoint: string; endpointModel: string
  detail: 'brief' | 'standard' | 'rich'; language: string; groupBursts: boolean; faces: boolean; pace: 'auto' | 'cool' | 'fast'
  recentFolders: string[]
}
export interface AppState {
  settings: Settings
  hardware: { ramGB: number; cores: number; platform: string; arch: string; cpu: string }
  recommended: string
  recommendedReason: string
  root: string | null
  running: boolean
  debug: boolean
  models: Model[]
  /** Folders opened before, newest first. `here` is false when one cannot be reached now. */
  recents: { path: string; here: boolean }[]
}
export interface Opened { root: string; records: FileRecord[] }

/** Argument names for each backend command, in call order. */
const ARGS: Record<string, string[]> = {
  state: [], initial: [], 'pick-folder': [], 'open-folder': ['dir'], records: ['paths'], run: ['opts'], stop: [],
  edit: ['path', 'analysis'], settings: ['patch'], 'model-download': ['id'], 'model-cancel': ['id'], 'model-remove': ['id'],
  'model-add': ['repo'], reveal: ['path'], 'open-file': ['path'], 'open-url': ['url'], debug: ['text'],
  people: [], 'name-person': ['id', 'name'], 'join-people': ['gone', 'kept'],
}

export const fa = {
  invoke<T = any>(channel: string, ...args: unknown[]): Promise<T> {
    if (channel === 'copy') return navigator.clipboard.writeText(String(args[0])) as Promise<any>
    const names = ARGS[channel] ?? []
    return invoke<T>(channel.replace(/-/g, '_'), Object.fromEntries(names.map((n, i) => [n, args[i] ?? null])))
  },
  /** Subscribe to a backend event. Returns a function that unsubscribes. */
  on(channel: string, fn: (payload: any) => void): () => void {
    const pending = listen(channel, (e) => fn(e.payload))
    return () => { pending.then((off) => off()) }
  },
  /** Folders dropped onto the window. */
  onDrop(fn: (paths: string[]) => void, onHover: (over: boolean) => void): () => void {
    const pending = getCurrentWebview().onDragDropEvent((e) => {
      if (e.payload.type === 'drop') { onHover(false); fn(e.payload.paths) }
      else onHover(e.payload.type !== 'leave')
    })
    return () => { pending.then((off) => off()) }
  },
  platform: /Mac/i.test(navigator.userAgent) ? 'darwin' : /Win/i.test(navigator.userAgent) ? 'win32' : 'linux',
}

export const folderName = (path: string) => path.split(/[\\/]/).filter(Boolean).pop() ?? path

let base = ''
/** Tell the URL helpers which folder is open. */
export function setBase(root: string) { base = root.replace(/[\\/]+$/, '') }
export const thumbUrl = (r: FileRecord) => `${convertFileSrc(`${base}/.filterassist/thumbs/${r.id}.jpg`)}?v=${r.mtime}`
export const previewUrl = (r: FileRecord) => `${convertFileSrc(`${base}/.filterassist/thumbs/${r.id}_p.jpg`)}?v=${r.mtime}`
export const faceUrl = (f: FaceTag) => convertFileSrc(`${base}/.filterassist/thumbs/${f.image}`)
export const fileUrl = (r: FileRecord) => convertFileSrc(`${base}/${r.path}`)

export function fmtSize(b: number) { return b > 1e9 ? (b / 1e9).toFixed(2) + ' GB' : b > 1e6 ? (b / 1e6).toFixed(1) + ' MB' : Math.ceil(b / 1e3) + ' KB' }
export function fmtDuration(s: number | null) {
  if (!s) return ''
  const m = Math.floor(s / 60), sec = Math.floor(s % 60)
  return `${m}:${String(sec).padStart(2, '0')}`
}
export function factList(r: FileRecord): string[] {
  const m = r.meta as Record<string, any>
  const t = typeof m.ExposureTime === 'number' ? (m.ExposureTime >= 1 ? `${m.ExposureTime}s` : `1/${Math.round(1 / m.ExposureTime)}s`) : null
  return [
    r.width && r.height ? `${r.width} × ${r.height}` : null,
    r.duration ? fmtDuration(r.duration) : null,
    m.VideoFrameRate ? `${+Number(m.VideoFrameRate).toFixed(2)} fps` : null,
    r.camera, r.lens,
    m.FocalLength ? `${Math.round(m.FocalLength)}mm` : null,
    m.FNumber ? `f/${m.FNumber}` : null, t,
    m.ISO ? `ISO ${m.ISO}` : null,
    fmtSize(r.size),
  ].filter(Boolean) as string[]
}
export function agentBrief(root: string, count: number) {
  return `The folder "${root}" contains ${count} photo and video files that have already been analysed by a local vision model.\n\nRead "${root}/INDEX.md" first: it lists every file with its technical facts and a description of what it shows. For searching or filtering, use "${root}/index.jsonl" (one JSON object per line with path, caption, description, tags, visible_text, shot_type, setting, lighting, colors, people, who, metadata). "who" lists the people in a file: faces were grouped by how they look, so the same label in two files is the same person. Use these instead of opening the media files themselves.`
}
