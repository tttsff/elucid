import { useEffect, useRef, useState } from 'react'

export function GoToLineDialog({
  open,
  onClose,
  onReveal,
}: {
  open: boolean
  onClose: () => void
  onReveal: (line: number, column: number) => void
}) {
  const [line, setLine] = useState(1)
  const [column, setColumn] = useState(1)
  const inputRef = useRef<HTMLInputElement>(null)

  useEffect(() => {
    if (open) {
      setLine(1)
      setColumn(1)
      inputRef.current?.focus()
    }
  }, [open])

  if (!open) return null
  return (
    <div className="palette-backdrop" role="presentation" onClick={onClose}>
      <div
        role="dialog"
        aria-modal="true"
        aria-label="Go to line"
        className="palette go-to-line-dialog"
        onClick={(event) => event.stopPropagation()}
      >
        <form
          onSubmit={(event) => {
            event.preventDefault()
            onReveal(Math.max(1, line), Math.max(1, column))
            onClose()
          }}
        >
          <label>
            Line
            <input
              ref={inputRef}
              type="number"
              min={1}
              value={line}
              onChange={(event) => setLine(Number(event.target.value))}
            />
          </label>
          <label>
            Column
            <input
              type="number"
              min={1}
              value={column}
              onChange={(event) => setColumn(Number(event.target.value))}
            />
          </label>
          <button type="submit">Go to line</button>
          <button type="button" onClick={onClose}>
            Cancel
          </button>
        </form>
      </div>
    </div>
  )
}
