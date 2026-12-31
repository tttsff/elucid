import {
  Bot,
  Braces,
  CircleAlert,
  FileCode2,
  FilePenLine,
  ListTree,
  LoaderCircle,
  Maximize2,
  Check,
  Copy,
  Minimize2,
  PanelRightClose,
} from 'lucide-react'
import {
  useEffect,
  useId,
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent,
  type ReactNode,
} from 'react'
import { highlightCode, shikiLanguageFor, type CodeLineTokens, type CodeToken } from '../syntax'
import { PaneCollapseButton } from './PaneChrome'
import type { Theme } from '../theme'
import type { SourceContent, SourceRef } from '../types'

export type CodeTab = 'code' | 'structure' | 'editor' | 'agent' | 'api'

export type CodePaneProps = {
  source: SourceContent | null
  location: SourceRef | null
  loading?: boolean
  error?: string | null
  drift?: boolean
  emptyReason?: 'none' | 'unresolved-step'
  activeTab: CodeTab
  onTabChange: (tab: CodeTab) => void
  structure: ReactNode
  editor?: ReactNode
  agent?: ReactNode
  api?: ReactNode
  theme?: Theme
  onCollapse?: () => void
  collapseDisabled?: boolean
  zen?: boolean
  onToggleZen?: () => void
  hidden?: boolean
}

function codeTokenStyle(token: CodeToken): CSSProperties {
  const style: CSSProperties = {}
  if (token.color) style.color = token.color
  if (token.italic) style.fontStyle = 'italic'
  if (token.bold) style.fontWeight = 700
  if (token.underline) style.textDecoration = 'underline'
  return style
}

export function CodePane({
  source,
  location,
  loading = false,
  error,
  drift = false,
  emptyReason = 'none',
  activeTab,
  onTabChange,
  structure,
  editor,
  agent,
  api,
  theme = 'dark',
  onCollapse,
  collapseDisabled = false,
  zen = false,
  onToggleZen,
  hidden = false,
}: CodePaneProps) {
  const tabs: CodeTab[] = ['code', 'structure']
  if (editor) tabs.push('editor')
  if (agent) tabs.push('agent')
  if (api) tabs.push('api')
  const workspace = Boolean(editor || agent || api)
  const baseId = useId()
  const tabRefs = useRef<Record<CodeTab, HTMLButtonElement | null>>({
    code: null,
    structure: null,
    editor: null,
    agent: null,
    api: null,
  })
  const previousTabRef = useRef<CodeTab>(activeTab)
  const sourceContent = source?.content ?? null
  const language = source
    ? shikiLanguageFor({ path: source.path, language: location?.language ?? null })
    : null
  const [syntax, setSyntax] = useState<{
    content: string
    language: string
    theme: Theme
    lines: CodeLineTokens[]
  } | null>(null)
  const tokenLines =
    source &&
    syntax &&
    sourceContent !== null &&
    syntax.content === sourceContent &&
    syntax.language === language &&
    syntax.theme === theme
      ? syntax.lines
      : null
  const lines = source ? source.content.split(/\r?\n/) : []
  const fileLevel = location !== null && location.startLine <= 0
  const locationLabel = location
    ? fileLevel
      ? location.path
      : `${location.path}:${location.startLine}`
    : 'No source selected'

  const [copiedPath, setCopiedPath] = useState(false)

  function tabId(tab: CodeTab) {
    return `${baseId}-${tab}-tab`
  }

  function panelId(tab: CodeTab) {
    return `${baseId}-${tab}-panel`
  }

  useEffect(() => {
    if (sourceContent === null || language === null) return
    let cancelled = false
    void highlightCode(sourceContent, language, theme)
      .then((tokenized) => {
        if (!cancelled && tokenized) {
          setSyntax({ content: sourceContent, language, theme, lines: tokenized })
        }
      })
      .catch(() => {
        // Keep the plain-text code view when highlighting is unavailable.
      })
    return () => {
      cancelled = true
    }
  }, [sourceContent, language, theme])

  useEffect(() => {
    const previous = previousTabRef.current
    previousTabRef.current = activeTab
    if (previous === activeTab) return
    const activeElement = document.activeElement
    const previousPanel = document.getElementById(`${baseId}-${previous}-panel`)
    const focusInHiddenPanel =
      activeElement !== null && previousPanel?.contains(activeElement)
    const focusLost =
      activeElement === null ||
      activeElement === document.body ||
      activeElement === document.documentElement ||
      !activeElement.isConnected
    if (focusLost || focusInHiddenPanel) {
      tabRefs.current[activeTab]?.focus()
    }
  }, [activeTab, baseId])

  function handleTabKeyDown(event: KeyboardEvent<HTMLDivElement>) {
    const currentIndex = tabs.indexOf(activeTab)
    let nextIndex: number | null = null
    if (event.key === 'ArrowRight') {
      nextIndex = (currentIndex + 1) % tabs.length
    } else if (event.key === 'ArrowLeft') {
      nextIndex = (currentIndex - 1 + tabs.length) % tabs.length
    } else if (event.key === 'Home') {
      nextIndex = 0
    } else if (event.key === 'End') {
      nextIndex = tabs.length - 1
    }
    if (nextIndex === null) return
    event.preventDefault()
    const nextTab = tabs[nextIndex] ?? activeTab
    onTabChange(nextTab)
    tabRefs.current[nextTab]?.focus()
  }

  return (
    <section
      className="pane code-pane"
      aria-label={workspace ? 'Code workspace' : 'Code and structure'}
      hidden={hidden}
    >
      <header className="pane-header code-header">
        <div>
          <p className="pane-kicker">
            {activeTab === 'api'
              ? 'HTTP & API'
              : activeTab === 'agent'
                ? 'Agent workspace'
                : editor
                  ? 'Source & editing'
                  : 'Read-only'}
          </p>
          <h2 className="pane-title">
            {activeTab === 'api'
              ? 'API workspace'
              : workspace
                ? 'Code workspace'
                : 'Code / Structure'}
          </h2>
        </div>
        <div className="pane-header-actions">
          <span className="pane-count code-location">
            {activeTab === 'code'
              ? locationLabel
              : activeTab === 'editor'
                ? 'Editable files'
                : activeTab === 'agent'
                  ? 'Agent'
                  : activeTab === 'api'
                    ? 'HTTP client'
                    : 'Active index'}
          </span>
          {onToggleZen ? (
            <button
              type="button"
              className="pane-header-button pane-zen-button"
              aria-label={zen ? 'Exit zen mode' : 'Enter zen mode'}
              title={zen ? 'Exit zen mode' : 'Enter zen mode'}
              aria-pressed={zen}
              onClick={onToggleZen}
            >
              {zen ? (
                <Minimize2 size={14} aria-hidden="true" />
              ) : (
                <Maximize2 size={14} aria-hidden="true" />
              )}
            </button>
          ) : null}
          {onCollapse ? (
            <PaneCollapseButton
              label="Source & Editing"
              icon={<PanelRightClose size={14} aria-hidden="true" />}
              onCollapse={onCollapse}
              disabled={collapseDisabled}
            />
          ) : null}
        </div>
      </header>
      <div
        className="code-tabs"
        role="tablist"
        aria-label={workspace ? 'Code workspace tabs' : 'Code and structure tabs'}
        onKeyDown={handleTabKeyDown}
      >
        {tabs.map((tab) => {
          const selected = activeTab === tab
          return (
            <button
              key={tab}
              ref={(element) => {
                tabRefs.current[tab] = element
              }}
              type="button"
              role="tab"
              id={tabId(tab)}
              aria-selected={selected}
              aria-controls={panelId(tab)}
              tabIndex={selected ? 0 : -1}
              className={`code-tab${selected ? ' is-active' : ''}`}
              onClick={() => onTabChange(tab)}
            >
              {tab === 'code' ? (
                <FileCode2 size={14} aria-hidden="true" />
              ) : tab === 'structure' ? (
                <ListTree size={14} aria-hidden="true" />
              ) : tab === 'editor' ? (
                <FilePenLine size={14} aria-hidden="true" />
              ) : tab === 'agent' ? (
                <Bot size={14} aria-hidden="true" />
              ) : (
                <Braces size={14} aria-hidden="true" />
              )}
              {tab === 'code'
                ? 'Code'
                : tab === 'structure'
                  ? 'Structure'
                  : tab === 'editor'
                    ? 'Editor'
                    : tab === 'agent'
                      ? 'Agent'
                      : 'API'}
            </button>
          )
        })}
      </div>

      <div
        id={panelId('code')}
        role="tabpanel"
        aria-labelledby={tabId('code')}
        tabIndex={0}
        className="code-panel"
        hidden={activeTab !== 'code'}
      >
        {location ? (
          <div className="code-source-meta">
            <span>Source: {location.resolution}</span>
            {location.symbol ? <span>{location.symbol}</span> : null}
            <button
              type="button"
              className="code-copy-path"
              aria-label={copiedPath ? 'Copied file path' : 'Copy file path'}
              title={copiedPath ? 'Copied' : `Copy ${location.path}:${location.startLine}`}
              onClick={() => {
                const ref = `${location.path}:${location.startLine}`
                void navigator.clipboard?.writeText(ref).catch(() => undefined)
                setCopiedPath(true)
                window.setTimeout(() => setCopiedPath(false), 1500)
              }}
            >
              {copiedPath ? <Check size={11} aria-hidden="true" /> : <Copy size={11} aria-hidden="true" />}
              {copiedPath ? 'Copied' : 'Copy ref'}
            </button>
            {location.ucmNodeId ? (
              <button
                type="button"
                className="code-ucm-link"
                title={location.ucmNodeId}
                onClick={() => onTabChange('structure')}
              >
                Open UCM node
              </button>
            ) : (
              <span className="code-ucm-unlinked">UCM unlinked</span>
            )}
            {drift ? (
              <span className="code-drift-badge" role="status">
                File changed since capture
              </span>
            ) : null}
          </div>
        ) : null}
        {!location ? (
          emptyReason === 'unresolved-step' ? (
            <div className="empty-state code-empty">
              <span className="empty-icon" aria-hidden="true">
                <FileCode2 size={18} />
              </span>
              <h3>Unknown location</h3>
              <p>
                This step is real evidence, but its code location could not be
                resolved.
              </p>
            </div>
          ) : (
            <div className="empty-state code-empty">
              <span className="empty-icon" aria-hidden="true">
                <FileCode2 size={18} />
              </span>
              <h3>No source selected</h3>
              <p>
                Select a step in Story or choose a file or symbol in Structure
                to read source.
              </p>
            </div>
          )
        ) : loading && !source ? (
          <div className="empty-state code-empty" role="status">
            <span className="empty-icon" aria-hidden="true">
              <LoaderCircle className="spin" size={18} />
            </span>
            <h3>Reading source…</h3>
            <p className="empty-path">{location.path}</p>
          </div>
        ) : error ? (
          <div className="empty-state code-empty" role="alert">
            <span className="empty-icon" aria-hidden="true">
              <CircleAlert size={18} />
            </span>
            <h3>Source unavailable</h3>
            <p>{error}</p>
          </div>
        ) : !source ? (
          <div className="empty-state code-empty" role="status">
            <span className="empty-icon" aria-hidden="true">
              <FileCode2 size={18} />
            </span>
            <h3>Source unavailable</h3>
            <p className="empty-path">{location.path}</p>
          </div>
        ) : (
          <>
            {drift ? (
              <p className="drift-warning" role="status">
                The file has changed since this source was captured. The
                highlighted location may be stale; the recorded evidence remains
                available.
              </p>
            ) : null}
            <div className="code-scroll">
              <div className="code-lines">
              {lines.map((line, index) => {
                const lineNumber = index + 1
                const highlighted =
                  !fileLevel && lineNumber === location.startLine
                const tokens = tokenLines?.[index]
                return (
                  <div
                    key={lineNumber}
                    className="code-line"
                    data-line={lineNumber}
                    data-highlighted={highlighted ? 'true' : undefined}
                    aria-current={highlighted ? 'location' : undefined}
                  >
                    <span
                      className="line-number"
                      data-line-number={lineNumber}
                      aria-hidden="true"
                    >
                      {lineNumber}
                    </span>
                    <code className="line-code">
                      {tokens
                        ? tokens.map((token, tokenIndex) => (
                            <span
                              key={`${lineNumber}-${tokenIndex}`}
                              style={codeTokenStyle(token)}
                            >
                              {token.text}
                            </span>
                          ))
                        : line}
                    </code>
                  </div>
                )
              })}
              </div>
            </div>
          </>
        )}
      </div>

      <div
        id={panelId('structure')}
        role="tabpanel"
        aria-labelledby={tabId('structure')}
        tabIndex={0}
        className="structure-panel-host"
        hidden={activeTab !== 'structure'}
      >
        {structure}
      </div>

      {editor ? (
        <div
          id={panelId('editor')}
          role="tabpanel"
          aria-labelledby={tabId('editor')}
          tabIndex={0}
          className="editor-panel-host"
          hidden={activeTab !== 'editor'}
        >
          {editor}
        </div>
      ) : null}

      {agent ? (
        <div
          id={panelId('agent')}
          role="tabpanel"
          aria-labelledby={tabId('agent')}
          tabIndex={0}
          className="agent-panel-host"
          hidden={activeTab !== 'agent'}
        >
          {agent}
        </div>
      ) : null}
      {api ? (
        <div
          id={panelId('api')}
          role="tabpanel"
          aria-labelledby={tabId('api')}
          tabIndex={0}
          className="api-panel-host"
          hidden={activeTab !== 'api'}
        >
          {api}
        </div>
      ) : null}
    </section>
  )
}
