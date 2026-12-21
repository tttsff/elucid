import type { KeyboardEvent as ReactKeyboardEvent } from 'react'
import { ChevronDown, ChevronUp, X } from 'lucide-react'
import type { TerminalSearchOptions } from './TerminalView'

export type TerminalSearchBarProps = {
  query: string
  options: TerminalSearchOptions
  onQueryChange(query: string): void
  onOptionsChange(options: TerminalSearchOptions): void
  onNext(): void
  onPrevious(): void
  onClose(): void
}

export function TerminalSearchBar({
  query,
  options,
  onQueryChange,
  onOptionsChange,
  onNext,
  onPrevious,
  onClose,
}: TerminalSearchBarProps) {
  function toggle(key: keyof TerminalSearchOptions) {
    onOptionsChange({ ...options, [key]: !options[key] })
  }

  function handleKeyDown(event: ReactKeyboardEvent<HTMLDivElement>) {
    if (event.key === 'Escape') {
      event.preventDefault()
      onClose()
    } else if (event.key === 'Enter') {
      event.preventDefault()
      onNext()
    }
  }

  return (
    <div
      className="terminal-search-bar"
      role="search"
      aria-label="Terminal search"
      onKeyDown={handleKeyDown}
    >
      <input
        className="terminal-search-input"
        aria-label="Search query"
        type="text"
        value={query}
        placeholder="Search"
        onChange={(event) => onQueryChange(event.target.value)}
        autoFocus
      />
      <button
        type="button"
        className="terminal-search-action"
        aria-label="Previous match"
        title="Previous match"
        onClick={onPrevious}
      >
        <ChevronUp size={13} aria-hidden="true" />
      </button>
      <button
        type="button"
        className="terminal-search-action"
        aria-label="Next match"
        title="Next match"
        onClick={onNext}
      >
        <ChevronDown size={13} aria-hidden="true" />
      </button>
      <button
        type="button"
        className="terminal-search-toggle"
        aria-label="Match case"
        aria-pressed={options.caseSensitive}
        onClick={() => toggle('caseSensitive')}
      >
        Aa
      </button>
      <button
        type="button"
        className="terminal-search-toggle"
        aria-label="Match whole word"
        aria-pressed={options.wholeWord}
        onClick={() => toggle('wholeWord')}
      >
        W
      </button>
      <button
        type="button"
        className="terminal-search-toggle"
        aria-label="Use regular expression"
        aria-pressed={options.regex}
        onClick={() => toggle('regex')}
      >
        .*
      </button>
      <button
        type="button"
        className="terminal-search-action"
        aria-label="Close search"
        title="Close search"
        onClick={onClose}
      >
        <X size={13} aria-hidden="true" />
      </button>
    </div>
  )
}
