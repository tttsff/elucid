import {
  ArrowUpRight,
  CircleAlert,
  LoaderCircle,
  RefreshCw,
} from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { Button } from '@/components/ui/button'
import { getFileOutline, getStructureOverview, getSymbolContext } from '../api'
import type {
  FileState,
  RelatedNode,
  StructureOverview,
  SymbolContext,
  UcmConfidence,
  UcmEdge,
  UcmNode,
  UcmOrigin,
} from '../types'

export type StructurePaneProps = {
  projectRoot: string | null
  indexRevision: number | null
  onOpenCode: (path: string, line: number | null, fileHash?: string | null) => void
  focusNode?: { nodeId: string; file: string } | null
}

type OverviewState = {
  root: string | null
  key: string
  data: StructureOverview | null
  error: string | null
}

type OutlineState = {
  key: string
  data: UcmNode[] | null
  error: string | null
}

type ContextState = {
  key: string
  data: SymbolContext | null
  error: string | null
}

const FILE_STATE_LABELS: Record<FileState, string> = {
  parsed: 'Parsed',
  indexed_text: 'Indexed text',
  catalogued: 'Catalogued',
  excluded: 'Excluded',
  error: 'Error',
}

const ORIGIN_LABELS: Record<UcmOrigin, string> = {
  grammar: 'grammar',
  lsp: 'lsp',
  text: 'text',
  enrichment: 'enrichment',
}

const CONFIDENCE_LABELS: Record<UcmConfidence, string> = {
  resolved: 'resolved',
  syntactic: 'syntax',
  heuristic: 'heuristic',
}

function errorMessage(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return 'The engine reported an unexpected error.'
}

function isUnknownNodeMessage(message: string): boolean {
  return /UCM node is not present in the active index/i.test(message)
}

function nodeFileHash(node: UcmNode): string | null {
  const hash = node.attributes['file.hash']
  return typeof hash === 'string' && hash.length > 0 ? hash : null
}

function overviewFileHash(
  overview: StructureOverview | null,
  path: string | null,
): string | null {
  if (path === null) return null
  return overview?.files.find((file) => file.path === path)?.fileHash ?? null
}

function edgeKindLabel(kind: UcmEdge['kind']): string {
  return kind.replaceAll('_', ' ')
}

function nodeSelectionLabel(node: UcmNode): string {
  return `Select ${node.kind} ${node.name}, ${node.file} line ${node.startLine}, provider ${ORIGIN_LABELS[node.origin]}, confidence ${CONFIDENCE_LABELS[node.confidence]}`
}

function relatedSelectionLabel(related: RelatedNode): string {
  const base = nodeSelectionLabel(related.node)
  if (!related.edge) return base
  return `${base}, ${edgeKindLabel(related.edge.kind)} edge, provider ${ORIGIN_LABELS[related.edge.origin]}, confidence ${CONFIDENCE_LABELS[related.edge.confidence]}`
}

function Provenance({
  origin,
  confidence,
}: {
  origin: UcmOrigin
  confidence: UcmConfidence
}) {
  const provider = ORIGIN_LABELS[origin]
  const confidenceLabel = CONFIDENCE_LABELS[confidence]
  return (
    <span className="structure-provenance">
      <span
        className="structure-chip is-provider"
        aria-label={`Provider: ${provider}`}
      >
        {provider}
      </span>
      <span
        className="structure-chip is-confidence"
        aria-label={`Confidence: ${confidenceLabel}`}
      >
        {confidenceLabel}
      </span>
    </span>
  )
}

function NodeGroup({
  title,
  nodes,
  onSelect,
}: {
  title: string
  nodes: UcmNode[]
  onSelect: (node: UcmNode) => void
}) {
  return (
    <section className="structure-group" aria-label={title}>
      <header className="structure-group-heading">
        <h5>{title}</h5>
        <span>{nodes.length}</span>
      </header>
      {nodes.length === 0 ? (
        <p className="structure-none">None</p>
      ) : (
        <ul className="structure-entry-list">
          {nodes.map((node, index) => (
            <li key={`${node.id}-${index}`}>
              <button
                type="button"
                className="structure-entry"
                aria-label={nodeSelectionLabel(node)}
                onClick={() => onSelect(node)}
              >
                <span className="structure-entry-topline">
                  <span className="structure-entry-name">{node.name}</span>
                  <span className="structure-entry-kind">{node.kind}</span>
                </span>
                <span className="structure-entry-location">
                  {node.file}:{node.startLine}
                </span>
                <Provenance origin={node.origin} confidence={node.confidence} />
              </button>
            </li>
          ))}
        </ul>
      )}
    </section>
  )
}

function RelatedGroup({
  title,
  entries,
  onSelect,
}: {
  title: string
  entries: RelatedNode[]
  onSelect: (node: UcmNode) => void
}) {
  return (
    <section className="structure-group" aria-label={title}>
      <header className="structure-group-heading">
        <h5>{title}</h5>
        <span>{entries.length}</span>
      </header>
      {entries.length === 0 ? (
        <p className="structure-none">None</p>
      ) : (
        <ul className="structure-entry-list">
          {entries.map((related, index) => (
            <li key={`${related.node.id}-${index}`}>
              <button
                type="button"
                className="structure-entry"
                aria-label={relatedSelectionLabel(related)}
                onClick={() => onSelect(related.node)}
              >
                <span className="structure-entry-topline">
                  <span className="structure-entry-name">
                    {related.node.name}
                  </span>
                  <span className="structure-entry-kind">
                    {related.node.kind}
                  </span>
                </span>
                <span className="structure-entry-location">
                  {related.node.file}:{related.node.startLine}
                </span>
                <Provenance
                  origin={related.node.origin}
                  confidence={related.node.confidence}
                />
                {related.edge ? (
                  <span
                    className="structure-edge"
                    aria-label={`Edge: ${edgeKindLabel(related.edge.kind)}`}
                  >
                    <span className="structure-edge-kind">
                      {edgeKindLabel(related.edge.kind)}
                    </span>
                    <Provenance
                      origin={related.edge.origin}
                      confidence={related.edge.confidence}
                    />
                  </span>
                ) : null}
              </button>
            </li>
          ))}
        </ul>
      )}
    </section>
  )
}

export function StructurePane({
  projectRoot,
  indexRevision,
  onOpenCode,
  focusNode = null,
}: StructurePaneProps) {
  const [overviewState, setOverviewState] = useState<OverviewState | null>(null)
  const [selectedFile, setSelectedFile] = useState<string | null>(
    () => focusNode?.file ?? null,
  )
  const [outlineState, setOutlineState] = useState<OutlineState | null>(null)
  const [selectedNodeId, setSelectedNodeId] = useState<string | null>(
    () => focusNode?.nodeId ?? null,
  )
  const [contextState, setContextState] = useState<ContextState | null>(null)
  const [overviewRetry, setOverviewRetry] = useState(0)
  const [outlineRetry, setOutlineRetry] = useState(0)
  const [contextRetry, setContextRetry] = useState(0)
  const [contextSelection, setContextSelection] = useState(0)
  const lastRootRef = useRef<string | null>(projectRoot)
  const selectedFileRef = useRef<string | null>(focusNode?.file ?? null)

  const focusNodeFile = focusNode?.file
  const focusNodeId = focusNode?.nodeId

  useEffect(() => {
    if (focusNodeFile === undefined || focusNodeId === undefined) return
    setSelectedFile(focusNodeFile)
    setSelectedNodeId(focusNodeId)
    selectedFileRef.current = focusNodeFile
  }, [focusNodeFile, focusNodeId])
  const focusContextAfterLoadRef = useRef(false)
  const contextHeadingRef = useRef<HTMLHeadingElement | null>(null)

  const overviewKey = `${projectRoot ?? 'none'}:${
    indexRevision ?? 'none'
  }:${overviewRetry}`
  const overviewCurrent =
    projectRoot !== null &&
    overviewState !== null &&
    overviewState.root === projectRoot &&
    overviewState.key === overviewKey
      ? overviewState
      : null
  const overview = overviewCurrent?.data ?? null
  const overviewError = overviewCurrent?.error ?? null
  const overviewLoading = projectRoot !== null && overviewCurrent === null
  const visibleSelectedFile =
    selectedFile !== null &&
    overview?.files.some((file) => file.path === selectedFile)
      ? selectedFile
      : null
  const outlineKey = `${projectRoot ?? 'none'}:${
    indexRevision ?? 'none'
  }:${visibleSelectedFile ?? 'none'}:${outlineRetry}`
  const outlineCurrent =
    visibleSelectedFile !== null &&
    outlineState !== null &&
    outlineState.key === outlineKey
      ? outlineState
      : null
  const outline = outlineCurrent?.data ?? null
  const outlineError = outlineCurrent?.error ?? null
  const outlineLoading = visibleSelectedFile !== null && outlineCurrent === null

  const contextKey = `${projectRoot ?? 'none'}:${
    indexRevision ?? 'none'
  }:${selectedNodeId ?? 'none'}:${contextSelection}:${contextRetry}`
  const contextCurrent =
    selectedNodeId !== null &&
    contextState !== null &&
    contextState.key === contextKey
      ? contextState
      : null
  const context = contextCurrent?.data ?? null
  const contextError = contextCurrent?.error ?? null
  const contextLoading =
    selectedNodeId !== null && projectRoot !== null && contextCurrent === null

  useEffect(() => {
    if (!projectRoot) return
    let active = true
    const key = overviewKey
    void getStructureOverview()
      .then((data) => {
        if (!active) return
        const rootChanged = lastRootRef.current !== projectRoot
        lastRootRef.current = projectRoot
        setOverviewState({ root: projectRoot, key, data, error: null })
        if (rootChanged) {
          selectedFileRef.current = null
          focusContextAfterLoadRef.current = false
          setSelectedFile(null)
          setSelectedNodeId(null)
          setOutlineState(null)
          setContextState(null)
          return
        }
        if (
          selectedFileRef.current !== null &&
          !data.files.some((file) => file.path === selectedFileRef.current)
        ) {
          selectedFileRef.current = null
          focusContextAfterLoadRef.current = false
          setSelectedFile(null)
          setSelectedNodeId(null)
          setOutlineState(null)
          setContextState(null)
        }
      })
      .catch((error) => {
        if (!active) return
        setOverviewState({
          root: projectRoot,
          key,
          data: null,
          error: errorMessage(error),
        })
      })
    return () => {
      active = false
    }
  }, [projectRoot, overviewKey])

  useEffect(() => {
    if (!projectRoot || visibleSelectedFile === null) return
    let active = true
    const key = outlineKey
    void getFileOutline(visibleSelectedFile)
      .then((data) => {
        if (!active) return
        setOutlineState({ key, data, error: null })
      })
      .catch((error) => {
        if (!active) return
        setOutlineState({ key, data: null, error: errorMessage(error) })
      })
    return () => {
      active = false
    }
  }, [projectRoot, visibleSelectedFile, outlineKey])

  useEffect(() => {
    if (!projectRoot || overview === null || selectedNodeId === null) return
    let active = true
    const key = contextKey
    void getSymbolContext(selectedNodeId)
      .then((data) => {
        if (!active) return
        setContextState({ key, data, error: null })
      })
      .catch((error) => {
        if (!active) return
        setContextState({ key, data: null, error: errorMessage(error) })
      })
    return () => {
      active = false
    }
  }, [projectRoot, overview, selectedNodeId, contextKey])

  useEffect(() => {
    if (!focusContextAfterLoadRef.current || contextCurrent === null) return
    const activeElement = document.activeElement
    const focusLost =
      activeElement === null ||
      activeElement === document.body ||
      activeElement === document.documentElement ||
      !activeElement.isConnected
    if (focusLost) contextHeadingRef.current?.focus()
    focusContextAfterLoadRef.current = false
  }, [contextCurrent])

  function selectFile(path: string) {
    selectedFileRef.current = path
    focusContextAfterLoadRef.current = false
    setSelectedFile(path)
    setSelectedNodeId(null)
    setContextState(null)
    setOutlineRetry(0)
  }

  function selectNode(node: UcmNode, fromContext = false) {
    focusContextAfterLoadRef.current = fromContext
    setContextSelection((value) => value + 1)
    setSelectedNodeId(node.id)
    setContextState(null)
    if (overview?.files.some((file) => file.path === node.file)) {
      selectedFileRef.current = node.file
      setSelectedFile(node.file)
      setOutlineRetry(0)
    } else {
      selectedFileRef.current = null
      setSelectedFile(null)
      setOutlineRetry(0)
    }
  }

  function clearSelectedNode() {
    focusContextAfterLoadRef.current = false
    setSelectedNodeId(null)
    setContextState(null)
  }

  const selectedFileLabel = visibleSelectedFile
  const showingContext = selectedNodeId !== null

  return (
    <section className="structure-pane" aria-label="Structure navigation">
      {projectRoot === null ? (
        <div className="structure-empty" role="status">
          <h3>No project open</h3>
          <p>Open a project to inspect its files, symbols and relationships.</p>
        </div>
      ) : overviewLoading ? (
        <div className="structure-loading" role="status">
          <LoaderCircle className="spin" size={16} aria-hidden="true" />
          Loading structure…
        </div>
      ) : overviewError ? (
        <div className="structure-state structure-error" role="alert">
          <CircleAlert size={18} aria-hidden="true" />
          <h3>Could not load structure</h3>
          <p>{overviewError}</p>
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => setOverviewRetry((value) => value + 1)}
          >
            <RefreshCw size={13} aria-hidden="true" />
            Retry structure
          </Button>
        </div>
      ) : overview === null || overview.files.length === 0 ? (
        <div className="structure-empty" role="status">
          <h3>
            {indexRevision === null
              ? 'No committed index yet.'
              : 'No indexed files.'}
          </h3>
          <p>
            {indexRevision === null
              ? 'Structure navigation becomes available when the first index is ready.'
              : 'The active index contains no semantic files to navigate.'}
          </p>
        </div>
      ) : (
        <>
          <header className="structure-summary">
            <div>
              <p className="structure-eyebrow">Active index</p>
              <h3>Project structure</h3>
              <code className="structure-root" title={overview.root}>
                {overview.root}
              </code>
            </div>
            <div className="structure-summary-stats">
              <span>{overview.files.length} files</span>
              <span>{overview.totalSymbols} symbols</span>
            </div>
          </header>

          <section className="structure-block" aria-label="Architecture">
            <header className="structure-block-heading">
              <h4>Architecture</h4>
              <span>{overview.architecture.length} groups</span>
            </header>
            {overview.architecture.length === 0 ? (
              <p className="structure-muted">No architecture groups.</p>
            ) : (
              <ul className="structure-architecture">
                {overview.architecture.map((group) => (
                  <li key={`${group.key}:${group.language ?? 'none'}`}>
                    <span className="structure-architecture-key">{group.key}</span>
                    <span className="structure-tag">{group.language ?? 'unknown'}</span>
                    <span>{group.files} files</span>
                    <span>{group.nodes} nodes</span>
                  </li>
                ))}
              </ul>
            )}
          </section>

          <div className="structure-layout">
            <div className="structure-navigator">
              <section className="structure-block" aria-label="Files">
                <header className="structure-block-heading">
                  <h4>Files</h4>
                  <span>{overview.files.length}</span>
                </header>
                <ul className="structure-file-list">
                  {overview.files.map((file) => (
                    <li key={file.path}>
                      <button
                        type="button"
                        className="structure-file"
                        aria-label={`${file.path}, ${file.language ?? 'unknown language'}, ${FILE_STATE_LABELS[file.state]}, ${file.symbols} ${file.symbols === 1 ? 'symbol' : 'symbols'}`}
                        aria-pressed={visibleSelectedFile === file.path}
                        onClick={() => selectFile(file.path)}
                      >
                        <span className="structure-file-path">{file.path}</span>
                        <span className="structure-file-meta">
                          <span>{file.language ?? '—'}</span>
                          <span className={`structure-file-state is-${file.state}`}>
                            {FILE_STATE_LABELS[file.state]}
                          </span>
                          <span>
                            {file.symbols} {file.symbols === 1 ? 'symbol' : 'symbols'}
                          </span>
                        </span>
                      </button>
                    </li>
                  ))}
                </ul>
              </section>

              {selectedFileLabel !== null ? (
                <section className="structure-block" aria-label="Outline">
                  <header className="structure-block-heading">
                    <h4>Outline</h4>
                    <code title={selectedFileLabel}>{selectedFileLabel}</code>
                  </header>
                  {outlineLoading ? (
                    <div className="structure-loading" role="status">
                      <LoaderCircle className="spin" size={14} aria-hidden="true" />
                      Loading outline…
                    </div>
                  ) : outlineError ? (
                    <div className="structure-inline-error" role="alert">
                      <h5>Could not load outline</h5>
                      <p>{outlineError}</p>
                      <Button
                        type="button"
                        variant="outline"
                        size="xs"
                        onClick={() => setOutlineRetry((value) => value + 1)}
                      >
                        Retry outline
                      </Button>
                    </div>
                  ) : outline && outline.length === 0 ? (
                    <p className="structure-muted">No symbols in this file.</p>
                  ) : (
                    <ul className="structure-outline">
                      {(outline ?? []).map((node) => (
                        <li key={node.id}>
                          <button
                            type="button"
                            className="structure-symbol"
                            aria-label={`${node.kind} ${node.name}, line ${node.startLine}`}
                            aria-current={
                              selectedNodeId === node.id ? 'true' : undefined
                            }
                            onClick={() => selectNode(node)}
                          >
                            <span className="structure-symbol-kind">{node.kind}</span>
                            <span className="structure-symbol-name">{node.name}</span>
                            <span className="structure-symbol-line">
                              {node.startLine}
                            </span>
                          </button>
                        </li>
                      ))}
                    </ul>
                  )}
                </section>
              ) : null}
            </div>

            <div className="structure-detail">
              {!showingContext && visibleSelectedFile === null ? (
                <div className="structure-detail-empty" role="status">
                  <h3>Select a file</h3>
                  <p>Choose a file to inspect its symbols and relationships.</p>
                </div>
              ) : !showingContext ? (
                <div className="structure-detail-empty" role="status">
                  <h3>Select a symbol</h3>
                  <p>
                    Choose a symbol from the outline to inspect definitions,
                    callers and impact.
                  </p>
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    onClick={() =>
                      onOpenCode(
                        visibleSelectedFile ?? '',
                        null,
                        overviewFileHash(overview, visibleSelectedFile),
                      )
                    }
                  >
                    <ArrowUpRight size={14} aria-hidden="true" />
                    Open source
                  </Button>
                </div>
              ) : contextLoading ? (
                <div className="structure-loading" role="status">
                  <LoaderCircle className="spin" size={15} aria-hidden="true" />
                  Loading symbol context…
                </div>
              ) : contextError ? (
                isUnknownNodeMessage(contextError) ? (
                  <div className="structure-state structure-error" role="alert">
                    <CircleAlert size={17} aria-hidden="true" />
                    <h3 ref={contextHeadingRef} tabIndex={-1}>Unknown symbol</h3>
                    <p>This symbol is no longer in the active index.</p>
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      onClick={clearSelectedNode}
                    >
                      Clear selection
                    </Button>
                  </div>
                ) : (
                  <div className="structure-state structure-error" role="alert">
                    <CircleAlert size={17} aria-hidden="true" />
                    <h3 ref={contextHeadingRef} tabIndex={-1}>Could not load symbol context</h3>
                    <p>{contextError}</p>
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      onClick={() => setContextRetry((value) => value + 1)}
                    >
                      Retry context
                    </Button>
                  </div>
                )
              ) : context ? (
                <section className="structure-context" aria-label="Symbol context">
                  <header className="structure-context-header">
                    <div className="structure-context-title">
                      <p className="structure-eyebrow">
                        {context.node.kind} · {context.node.file}:
                        {context.node.startLine}
                      </p>
                      <h4 ref={contextHeadingRef} tabIndex={-1}>{context.node.name}</h4>
                      {context.node.qualifiedName ? (
                        <code className="structure-qualified">
                          {context.node.qualifiedName}
                        </code>
                      ) : null}
                    </div>
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      onClick={() =>
                        onOpenCode(context.node.file, context.node.startLine, nodeFileHash(context.node))
                      }
                    >
                      <ArrowUpRight size={14} aria-hidden="true" />
                      Open source
                    </Button>
                  </header>
                  <Provenance
                    origin={context.node.origin}
                    confidence={context.node.confidence}
                  />
                  <div className="structure-groups">
                    <NodeGroup
                      title="Definitions"
                      nodes={context.definitions}
                      onSelect={(node) => selectNode(node, true)}
                    />
                    <RelatedGroup
                      title="References"
                      entries={context.references}
                      onSelect={(node) => selectNode(node, true)}
                    />
                    <RelatedGroup
                      title="Callers"
                      entries={context.callers}
                      onSelect={(node) => selectNode(node, true)}
                    />
                    <RelatedGroup
                      title="Callees"
                      entries={context.callees}
                      onSelect={(node) => selectNode(node, true)}
                    />
                    <RelatedGroup
                      title="Imports"
                      entries={context.imports}
                      onSelect={(node) => selectNode(node, true)}
                    />
                    <RelatedGroup
                      title="Type references"
                      entries={context.types}
                      onSelect={(node) => selectNode(node, true)}
                    />
                    <RelatedGroup
                      title="Dependencies"
                      entries={context.dependencies}
                      onSelect={(node) => selectNode(node, true)}
                    />
                    <RelatedGroup
                      title="Dependents"
                      entries={context.dependents}
                      onSelect={(node) => selectNode(node, true)}
                    />
                    <NodeGroup
                      title="Impact"
                      nodes={context.impact}
                      onSelect={(node) => selectNode(node, true)}
                    />
                  </div>
                </section>
              ) : (
                <div className="structure-detail-empty" role="status">
                  <h3>Select a symbol</h3>
                  <p>Choose a symbol from the outline.</p>
                </div>
              )}
            </div>
          </div>
        </>
      )}
    </section>
  )
}
