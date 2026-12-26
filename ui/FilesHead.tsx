import type { Ref } from 'react'
import { Icon } from './Icon'

export interface Filters { query: string; kind: 'all' | 'photo' | 'video'; state: 'all' | 'described' | 'pending' | 'problem' }
export type Sort = 'name' | 'date' | 'size'
export const NO_FILTERS: Filters = { query: '', kind: 'all', state: 'all' }

interface Props {
  shown: number
  total: number
  videos: number
  problems: number
  filters: Filters
  onFilters: (f: Filters) => void
  sort: Sort
  onSort: (s: Sort) => void
  size: number
  onSize: (n: number) => void
  searchRef: Ref<HTMLInputElement>
}

const KINDS = [['all', 'All'], ['photo', 'Photos'], ['video', 'Videos']] as const

/** How many files there are, and every way to narrow them down, right above them. */
export function FilesHead({ shown, total, videos, problems, filters: f, onFilters, sort, onSort, size, onSize, searchRef }: Props) {
  const plural = total === 1 ? '' : 's'
  const noun = videos === 0 ? `photo${plural}` : videos === total ? `video${plural}` : 'photos and videos'
  return (
    <div className="files-head">
      <h2>{shown === total ? total : `${shown} of ${total}`} {noun}</h2>
      {problems > 0 && f.state !== 'problem' && <button className="btn problems" onClick={() => onFilters({ ...f, state: 'problem' })}>{problems} with a problem</button>}
      <div className="spacer" />
      <label className="search"><Icon name="search" /><input ref={searchRef} placeholder="Search" title="Searches names, people, descriptions, tags and cameras" value={f.query} onChange={(e) => onFilters({ ...f, query: e.target.value })} /></label>
      <div className="seg">{KINDS.map(([kind, label]) => <button key={kind} className={f.kind === kind ? 'on' : ''} onClick={() => onFilters({ ...f, kind })}>{label}</button>)}</div>
      <select value={f.state} onChange={(e) => onFilters({ ...f, state: e.target.value as Filters['state'] })}>
        <option value="all">Described or not</option><option value="described">Described</option><option value="pending">Not described</option><option value="problem">With a problem</option>
      </select>
      <select value={sort} onChange={(e) => onSort(e.target.value as Sort)} title="Order">
        <option value="name">By name</option><option value="date">By time</option><option value="size">By size</option>
      </select>
      <input className="zoom" type="range" min={110} max={420} value={size} onChange={(e) => onSize(+e.target.value)} title="Picture size" />
    </div>
  )
}
