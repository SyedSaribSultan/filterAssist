import { useEffect, useRef, useState, type ReactNode } from 'react'

interface Props {
  className?: string
  title?: string
  /** What the button shows. */
  label: ReactNode
  children: (close: () => void) => ReactNode
}

/** A button with a panel under it. A press outside or Esc closes the panel. */
export function Popover({ className = 'btn', title, label, children }: Props) {
  const [open, setOpen] = useState(false)
  const ref = useRef<HTMLSpanElement>(null)
  useEffect(() => {
    if (!open) return
    const onPress = (e: PointerEvent) => { if (!ref.current?.contains(e.target as Node)) setOpen(false) }
    // Caught on the way down, so this Esc closes only the panel and nothing behind it.
    const onKey = (e: KeyboardEvent) => { if (e.key === 'Escape') { e.stopPropagation(); setOpen(false) } }
    document.addEventListener('pointerdown', onPress, true)
    window.addEventListener('keydown', onKey, true)
    return () => { document.removeEventListener('pointerdown', onPress, true); window.removeEventListener('keydown', onKey, true) }
  }, [open])
  return (
    <span className="popover" ref={ref}>
      <button className={className} title={title} aria-expanded={open} onClick={() => setOpen((v) => !v)}>{label}</button>
      {open && <div className="popover-panel">{children(() => setOpen(false))}</div>}
    </span>
  )
}
