import {
  useEffect,
  useId,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
  type ReactNode,
} from 'react'

export type TopbarMenuItem = {
  id: string
  label: string
  icon: ReactNode
  hint?: string
  onSelect: () => void
}

export type TopbarMenuProps = {
  label: string
  icon: ReactNode
  items: TopbarMenuItem[]
}

/** A toolbar trigger that opens a labelled menu of secondary surfaces. */
export function TopbarMenu({ label, icon, items }: TopbarMenuProps) {
  const [open, setOpen] = useState(false)
  const rootRef = useRef<HTMLDivElement | null>(null)
  const triggerRef = useRef<HTMLButtonElement | null>(null)
  const itemRefs = useRef<Array<HTMLButtonElement | null>>([])
  const menuId = useId()

  useEffect(() => {
    if (!open) return
    itemRefs.current[0]?.focus()
    function onPointerDown(event: PointerEvent) {
      if (rootRef.current && !rootRef.current.contains(event.target as Node)) {
        setOpen(false)
      }
    }
    function onKeyDown(event: KeyboardEvent) {
      if (event.key === 'Escape') {
        event.stopPropagation()
        setOpen(false)
        triggerRef.current?.focus()
      }
    }
    document.addEventListener('pointerdown', onPointerDown, true)
    document.addEventListener('keydown', onKeyDown)
    return () => {
      document.removeEventListener('pointerdown', onPointerDown, true)
      document.removeEventListener('keydown', onKeyDown)
    }
  }, [open])

  function focusItem(index: number) {
    const count = items.length
    if (count === 0) return
    itemRefs.current[((index % count) + count) % count]?.focus()
  }

  function handleMenuKeyDown(event: ReactKeyboardEvent<HTMLDivElement>) {
    const current = itemRefs.current.findIndex(
      (element) => element === document.activeElement,
    )
    if (event.key === 'ArrowDown') {
      event.preventDefault()
      focusItem(current + 1)
    } else if (event.key === 'ArrowUp') {
      event.preventDefault()
      focusItem(current - 1)
    } else if (event.key === 'Home') {
      event.preventDefault()
      focusItem(0)
    } else if (event.key === 'End') {
      event.preventDefault()
      focusItem(items.length - 1)
    } else if (event.key === 'Tab') {
      setOpen(false)
    }
  }

  return (
    <div className="topbar-menu-root" ref={rootRef}>
      <button
        ref={triggerRef}
        type="button"
        className={`topbar-action topbar-menu-trigger${open ? ' is-open' : ''}`}
        aria-label={label}
        title={label}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? menuId : undefined}
        onClick={() => setOpen((value) => !value)}
      >
        {icon}
      </button>
      {open ? (
        <div
          className="topbar-menu"
          id={menuId}
          role="menu"
          aria-label={label}
          onKeyDown={handleMenuKeyDown}
        >
          {items.map((item, index) => (
            <button
              key={item.id}
              ref={(element) => {
                itemRefs.current[index] = element
              }}
              type="button"
              role="menuitem"
              className="topbar-menu-item"
              onClick={() => {
                setOpen(false)
                item.onSelect()
              }}
            >
              <span className="topbar-menu-icon" aria-hidden="true">
                {item.icon}
              </span>
              <span className="topbar-menu-label">{item.label}</span>
              {item.hint ? (
                <kbd className="topbar-menu-hint">{item.hint}</kbd>
              ) : null}
            </button>
          ))}
        </div>
      ) : null}
    </div>
  )
}
