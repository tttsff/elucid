import {
  BookOpen,
  Braces,
  CircleAlert,
  Clock3,
  FileInput,
  History,
  KeyRound,
  ListChecks,
  LoaderCircle,
  Lock,
  Play,
  Plus,
  RefreshCw,
  Save,
  Send,
  ShieldAlert,
  Trash2,
  X,
} from 'lucide-react'
import { lazy, Suspense, useEffect, useRef, useState } from 'react'
import {
  approveApiPrepared,
  clearApiSecret,
  executeApiPrepared,
  getApiSpecView,
  getApiWorkspace,
  importOpenApi,
  prepareApiRequest,
  runApiPrepared,
  saveApiWorkspace,
  setApiSecret,
} from '../api'
import { errorMessage, formatBytes, statusTone } from '../apiFormat'
import type {
  ApiCollection,
  ApiHttpResponse,
  ApiImportReport,

  ApiCheckResult,
  ApiPreparedView,
  ApiRequestImport,
  ApiRequestInput,
  ApiSavedRequest,
  ApiSecretStatus,
  ApiSpecView,
  ApiVariable,
  ApiWorkspace as ApiWorkspaceData,
} from '../types'
import type { Theme } from '../theme'
import { ApiCheckResults, ApiChecksEditor } from './ApiChecks'
import { ApiCollectionRun, type ApiCollectionRunState, type ApiRunRow } from './ApiCollectionRun'
import { ApiHistoryPanel } from './ApiHistoryPanel'
import { ApiImportPanel } from './ApiImportPanel'
import { Button } from './ui/button'
import { confirmAction } from '../confirm'
import { isImeKey } from '../imeComposition'

const OpenApiDocs = lazy(() => import('./OpenApiDocs'))

const METHODS = ['GET', 'POST', 'PUT', 'PATCH', 'DELETE', 'HEAD', 'OPTIONS']
const BINARY_PREVIEW_LIMIT = 4000

type ApiView = 'client' | 'docs' | 'import' | 'history'
type RequestSection = 'headers' | 'body' | 'checks'
type ResponseSection = 'body' | 'headers'

export type ApiWorkspaceProps = {
  active: boolean
  theme: Theme
  onDirtyChange: (dirty: boolean) => void
}

function newId(prefix: string): string {
  const random = globalThis.crypto?.randomUUID?.()
  return random
    ? `${prefix}-${random}`
    : `${prefix}-${Date.now()}-${Math.random().toString(36).slice(2)}`
}

function uniqueNumberedLabel(
  taken: Iterable<string>,
  base: string,
  open: string,
  close: string,
): string {
  const existing = new Set(taken)
  if (!existing.has(base)) return base
  for (let index = 2; index < 10_000; index += 1) {
    const candidate = `${base}${open}${index}${close}`
    if (!existing.has(candidate)) return candidate
  }
  return `${base}${open}${Date.now()}${close}`
}

function uniqueRequestName(taken: Iterable<string>, base: string): string {
  return uniqueNumberedLabel(taken, base, ' (', ')')
}

function uniqueVariableName(taken: Iterable<string>, base: string): string {
  const existing = new Set(taken)
  if (!existing.has(base)) return base
  for (let index = 2; index < 10_000; index += 1) {
    const candidate = `${base}_${index}`
    if (!existing.has(candidate)) return candidate
  }
  return `${base}_${Date.now()}`
}

function findRequest(workspace: ApiWorkspaceData, id: string | null): ApiSavedRequest | null {
  if (!id) return null
  for (const collection of workspace.collections) {
    const request = collection.requests.find((item) => item.id === id)
    if (request) return request
  }
  return null
}

function requestInput(request: ApiSavedRequest): ApiRequestInput {
  return {
    method: request.method,
    url: request.url,
    headers: request.headers.map((header) => ({ ...header })),
    body: request.body,
  }
}

function isSensitiveHeaderName(name: string): boolean {
  return [
    'authorization',
    'proxy-authorization',
    'cookie',
    'set-cookie',
    'x-api-key',
    'x-auth-token',
    'api-key',
  ].includes(name.trim().toLowerCase())
}

function hasLiteralSensitiveHeader(request: ApiSavedRequest): boolean {
  return request.headers.some(
    (header) =>
      isSensitiveHeaderName(header.name) &&
      header.value.trim().length > 0 &&
      !header.value.includes('{{'),
  )
}

function secretMap(statuses: ApiSecretStatus[]): Record<string, ApiSecretStatus> {
  const next: Record<string, ApiSecretStatus> = {}
  for (const status of statuses) next[status.name] = status
  return next
}

function formatBodyText(text: string): string {
  try {
    return JSON.stringify(JSON.parse(text), null, 2)
  } catch {
    return text
  }
}

function uniqueCollectionName(collections: ApiCollection[], base: string): string {
  return uniqueNumberedLabel(
    collections.map((collection) => collection.name),
    base.trim() || 'Imported API',
    ' (',
    ')',
  )
}

function mergeImport(
  workspace: ApiWorkspaceData,
  imported: {
    collectionName: string
    requests: ApiSavedRequest[]
    suggestedVariables: ApiVariable[]
  },
): { workspace: ApiWorkspaceData; addedVariables: number } {
  const existingNames = new Set(workspace.variables.map((variable) => variable.name))
  const addedVariables = imported.suggestedVariables.filter(
    (variable) => !existingNames.has(variable.name),
  )
  const takenIds = new Set(
    workspace.collections.flatMap((item) => item.requests.map((request) => request.id)),
  )
  const collection: ApiCollection = {
    id: newId('collection'),
    name: uniqueCollectionName(workspace.collections, imported.collectionName),
    // Imports made before this workspace was saved may repeat an id.
    requests: imported.requests.map((request) =>
      takenIds.has(request.id) ? { ...request, id: newId('request') } : request,
    ),
  }
  return {
    workspace: {
      ...workspace,
      collections: [...workspace.collections, collection],
      variables: [...workspace.variables, ...addedVariables],
    },
    addedVariables: addedVariables.length,
  }
}

function statusLabel(status: ApiSecretStatus | undefined): string {
  if (!status?.present) return 'Not set'
  return status.persisted ? 'Stored' : 'Session only'
}

export function ApiWorkspace({ active, theme, onDirtyChange }: ApiWorkspaceProps) {
  const [workspace, setWorkspace] = useState<ApiWorkspaceData | null>(null)
  const [fileHash, setFileHash] = useState<string | null>(null)
  const [exists, setExists] = useState(false)
  const [secretStatuses, setSecretStatuses] = useState<Record<string, ApiSecretStatus>>({})
  const [loading, setLoading] = useState(true)
  const [saving, setSaving] = useState(false)
  const [dirty, setDirty] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [notice, setNotice] = useState<string | null>(null)
  const [view, setView] = useState<ApiView>('client')
  const [selectedRequestId, setSelectedRequestId] = useState<string | null>(null)
  const [requestSection, setRequestSection] = useState<RequestSection>('headers')
  const [responseSection, setResponseSection] = useState<ResponseSection>('body')
  const [response, setResponse] = useState<ApiHttpResponse | null>(null)
  const [prepared, setPrepared] = useState<ApiPreparedView | null>(null)
  const [preparedWarnings, setPreparedWarnings] = useState<string[]>([])
  const [sending, setSending] = useState(false)
  const [secretDrafts, setSecretDrafts] = useState<Record<string, string>>({})
  const [secretBusy, setSecretBusy] = useState<string | null>(null)
  const [specPath, setSpecPath] = useState('')
  const [specView, setSpecView] = useState<ApiSpecView | null>(null)
  const [specLoading, setSpecLoading] = useState(false)
  const [importing, setImporting] = useState(false)
  const [importReport, setImportReport] = useState<ApiImportReport | null>(null)
  const [loadRevision, setLoadRevision] = useState(0)
  const [checkResults, setCheckResults] = useState<ApiCheckResult[] | null>(null)
  const [run, setRun] = useState<ApiCollectionRunState | null>(null)
  const runStopRef = useRef(false)
  const runApprovalRef = useRef<((trusted: boolean) => void) | null>(null)
  const loadedRef = useRef(false)
  const workspaceRef = useRef(workspace)
  workspaceRef.current = workspace
  const selectedRequestIdRef = useRef(selectedRequestId)
  selectedRequestIdRef.current = selectedRequestId
  const specPathRef = useRef(specPath)
  specPathRef.current = specPath

  useEffect(() => {
    if (!active || loadedRef.current) return
    let cancelled = false
    void getApiWorkspace()
      .then((next) => {
        if (cancelled) return
        loadedRef.current = true
        setWorkspace(next.workspace)
        setFileHash(next.fileHash)
        setExists(next.exists)
        setSecretStatuses(secretMap(next.secrets))
        setSelectedRequestId(null)
        setResponse(null)
        setCheckResults(null)
        setPrepared(null)
        setPreparedWarnings([])
        setLoading(false)
        setError(null)
      })
      .catch((reason: unknown) => {
        if (cancelled) return
        loadedRef.current = false
        setLoading(false)
        setError(errorMessage(reason, 'The API workspace could not be loaded.'))
      })
    return () => {
      cancelled = true
    }
  }, [active, loadRevision])

  useEffect(() => {
    onDirtyChange(dirty)
  }, [dirty, onDirtyChange])

  useEffect(() => {
    return () => onDirtyChange(false)
  }, [onDirtyChange])

  const selectedRequest = workspace ? findRequest(workspace, selectedRequestId) : null
  const literalSensitiveHeader = selectedRequest ? hasLiteralSensitiveHeader(selectedRequest) : false
  const docsLoaded = Boolean(specView && specView.path === specPath.trim())
  const canImport = Boolean(
    specView &&
      specView.kind === 'openapi' &&
      docsLoaded &&
      !importing &&
      !specLoading,
  )

  function markEdited() {
    setDirty(true)
    setPrepared(null)
    setPreparedWarnings([])
    setNotice(null)
  }

  function updateSelectedRequest(update: (request: ApiSavedRequest) => ApiSavedRequest) {
    if (!selectedRequestId) return
    setWorkspace((current) => {
      if (!current) return current
      return {
        ...current,
        collections: current.collections.map((collection) => ({
          ...collection,
          requests: collection.requests.map((request) =>
            request.id === selectedRequestId ? update(request) : request,
          ),
        })),
      }
    })
    markEdited()
  }

  function selectRequest(id: string) {
    if (id !== selectedRequestId) {
      setSelectedRequestId(id)
      setResponse(null)
      setCheckResults(null)
      setPrepared(null)
      setPreparedWarnings([])
      setRequestSection('headers')
      setResponseSection('body')
      setError(null)
    }
    setView('client')
  }

  function createRequest(collectionId?: string) {
    if (!workspace) return
    let next = workspace
    let targetId = collectionId ?? next.collections[0]?.id
    if (!targetId) {
      targetId = newId('collection')
      next = {
        ...next,
        collections: [
          ...next.collections,
          { id: targetId, name: 'Requests', requests: [] },
        ],
      }
    } else if (!next.collections.some((collection) => collection.id === targetId)) {
      targetId = next.collections[0]?.id
    }
    if (!targetId) return
    const target = next.collections.find((collection) => collection.id === targetId)
    if (!target) return
    const request: ApiSavedRequest = {
      id: newId('request'),
      name: uniqueRequestName(
        target.requests.map((item) => item.name),
        'New request',
      ),
      method: 'GET',
      url: '',
      headers: [],
      body: null,
      sourceSpec: null,
      checks: [],
    }
    next = {
      ...next,
      collections: next.collections.map((collection) =>
        collection.id === targetId
          ? { ...collection, requests: [...collection.requests, request] }
          : collection,
      ),
    }
    setWorkspace(next)
    setSelectedRequestId(request.id)
    setView('client')
    setResponse(null)
    setCheckResults(null)
    setPrepared(null)
    setPreparedWarnings([])
    setRequestSection('headers')
    setResponseSection('body')
    setDirty(true)
    setError(null)
    setNotice(null)
  }

  async function deleteSelectedRequest() {
    if (!selectedRequest) return
    if (!(await confirmAction(`Delete request "${selectedRequest.name}"?`))) return
    const id = selectedRequest.id
    setWorkspace((current) => {
      if (!current) return current
      return {
        ...current,
        collections: current.collections.map((collection) => ({
          ...collection,
          requests: collection.requests.filter((request) => request.id !== id),
        })),
      }
    })
    setSelectedRequestId(null)
    setResponse(null)
    setCheckResults(null)
    setPrepared(null)
    setPreparedWarnings([])
    setDirty(true)
    setNotice(null)
  }

  function addHeader() {
    updateSelectedRequest((request) => ({
      ...request,
      headers: [...request.headers, { name: '', value: '' }],
    }))
  }

  function updateHeader(index: number, field: 'name' | 'value', value: string) {
    updateSelectedRequest((request) => ({
      ...request,
      headers: request.headers.map((header, headerIndex) =>
        headerIndex === index ? { ...header, [field]: value } : header,
      ),
    }))
  }

  function removeHeader(index: number) {
    updateSelectedRequest((request) => ({
      ...request,
      headers: request.headers.filter((_, headerIndex) => headerIndex !== index),
    }))
  }

  function setBodyEnabled(enabled: boolean) {
    updateSelectedRequest((request) => {
      if (!enabled) return { ...request, body: null }
      const hasContentType = request.headers.some(
        (header) => header.name.trim().toLowerCase() === 'content-type',
      )
      return {
        ...request,
        body: request.body ?? '',
        headers: hasContentType
          ? request.headers
          : [...request.headers, { name: 'Content-Type', value: 'application/json' }],
      }
    })
  }

  function addVariable(secret: boolean) {
    if (!workspace) return
    const name = uniqueVariableName(
      workspace.variables.map((variable) => variable.name),
      secret ? 'secret' : 'variable',
    )
    setWorkspace({
      ...workspace,
      variables: [...workspace.variables, { name, value: null, secret }],
    })
    markEdited()
  }

  function updateVariable(index: number, patch: Partial<ApiVariable>) {
    setWorkspace((current) => {
      if (!current) return current
      return {
        ...current,
        variables: current.variables.map((variable, variableIndex) =>
          variableIndex === index ? { ...variable, ...patch } : variable,
        ),
      }
    })
    markEdited()
  }

  async function removeVariable(index: number) {
    if (!workspace) return
    const variable = workspace.variables[index]
    if (!variable) return
    const status = secretStatuses[variable.name]
    if (variable.secret && status?.present) {
      if (
        !(await confirmAction(
          `Remove secret variable "${variable.name}" and clear its stored secret?`,
        ))
      ) {
        return
      }
      setSecretBusy(variable.name)
      setError(null)
      try {
        await clearApiSecret(variable.name)
      } catch (reason) {
        setError(errorMessage(reason, 'The stored secret could not be cleared.'))
        setSecretBusy(null)
        return
      }
      setSecretBusy(null)
      setSecretStatuses((current) => {
        const next = { ...current }
        delete next[variable.name]
        return next
      })
    }
    setWorkspace((current) => {
      if (!current) return current
      return {
        ...current,
        variables: current.variables.filter((_, variableIndex) => variableIndex !== index),
      }
    })
    setSecretDrafts((current) => {
      const next = { ...current }
      delete next[variable.name]
      return next
    })
    markEdited()
  }

  async function setSecretValue(name: string) {
    const value = secretDrafts[name] ?? ''
    if (!value) {
      setError(`Enter a secret value for ${name} before saving it.`)
      return
    }
    setSecretBusy(name)
    setError(null)
    setNotice(null)
    try {
      const status = await setApiSecret(name, value)
      setSecretStatuses((current) => ({ ...current, [name]: status }))
      setSecretDrafts((current) => ({ ...current, [name]: '' }))
      setNotice(
        status.persisted
          ? `Secret ${name} stored in the OS keychain.`
          : `Secret ${name} kept for this session only; the OS keychain was unavailable.`,
      )
    } catch (reason) {
      setError(errorMessage(reason, 'The secret could not be stored.'))
    } finally {
      setSecretBusy(null)
    }
  }

  async function clearSecretValue(name: string) {
    if (!(await confirmAction(`Clear the stored secret for ${name}?`))) return
    setSecretBusy(name)
    setError(null)
    setNotice(null)
    try {
      const status = await clearApiSecret(name)
      setSecretStatuses((current) => ({ ...current, [name]: status }))
      setNotice(`Secret ${name} cleared.`)
    } catch (reason) {
      setError(errorMessage(reason, 'The stored secret could not be cleared.'))
    } finally {
      setSecretBusy(null)
    }
  }

  async function saveWorkspace() {
    if (!workspace || saving || loading) return
    setSaving(true)
    setError(null)
    setNotice(null)
    try {
      const next = await saveApiWorkspace({ workspace, expectedHash: fileHash })
      const editedSince = workspaceRef.current !== workspace
      if (!editedSince) setWorkspace(next.workspace)
      setFileHash(next.fileHash)
      setExists(next.exists)
      setSecretStatuses(secretMap(next.secrets))
      setDirty(editedSince)
      setNotice('API workspace saved.')
    } catch (reason) {
      setError(errorMessage(reason, 'The API workspace could not be saved.'))
    } finally {
      setSaving(false)
    }
  }

  async function reloadWorkspace() {
    if (saving) return
    if (
      dirty &&
      !(await confirmAction(
        'Discard unsaved API workspace changes and reload from disk?',
      ))
    ) {
      return
    }
    loadedRef.current = false
    setWorkspace(null)
    setSelectedRequestId(null)
    setResponse(null)
    setCheckResults(null)
    setPrepared(null)
    setPreparedWarnings([])
    setSecretDrafts({})
    setImportReport(null)
    setDirty(false)
    setError(null)
    setNotice(null)
    setLoading(true)
    setLoadRevision((current) => current + 1)
  }

  async function sendRequest() {
    if (!selectedRequest || !workspace || sending || prepared) return
    if (!selectedRequest.url.trim()) {
      setError('Enter a request URL before sending.')
      return
    }
    const stillSelected = () => selectedRequestIdRef.current === selectedRequest.id
    setSending(true)
    setError(null)
    setNotice(null)
    setResponse(null)
    setCheckResults(null)
    setPreparedWarnings([])
    setResponseSection('body')
    setCheckResults(null)
    try {
      const next = await prepareApiRequest({
        request: requestInput(selectedRequest),
        variables: workspace.variables,
        title: selectedRequest.name,
      })
      if (!stillSelected()) return
      setPreparedWarnings(next.warnings)
      if (next.requiresApproval) {
        setPrepared(next)
        return
      }
      await showRunResult(next.preparedId, selectedRequest)
    } catch (reason) {
      if (stillSelected()) {
        setError(errorMessage(reason, 'The request could not be sent.'))
      }
    } finally {
      setSending(false)
    }
  }

  /** Send an approved request; requests with checks also get their results. */
  async function showRunResult(preparedId: string, request: ApiSavedRequest) {
    const stillSelected = () => selectedRequestIdRef.current === request.id
    const checks = request.checks ?? []
    if (checks.length === 0 || !workspace) {
      const result = await executeApiPrepared(preparedId)
      if (stillSelected()) setResponse(result)
      return
    }
    const result = await runApiPrepared({
      preparedId,
      checks,
      variables: workspace.variables,
    })
    if (stillSelected()) {
      setResponse(result.response)
      setCheckResults(result.checks)
    }
  }

  async function approveAndSend() {
    if (!prepared || sending || !selectedRequest) return
    const id = prepared.preparedId
    const requestId = selectedRequestId
    const stillSelected = () => selectedRequestIdRef.current === requestId
    setSending(true)
    setError(null)
    setNotice(null)
    setResponse(null)
    setCheckResults(null)
    try {
      await approveApiPrepared(id)
      await showRunResult(id, selectedRequest)
    } catch (reason) {
      if (stillSelected()) {
        setError(errorMessage(reason, 'The request could not be sent.'))
      }
    } finally {
      setPrepared((current) => (current?.preparedId === id ? null : current))
      setSending(false)
    }
  }

  function cancelApproval() {
    setPrepared(null)
    setPreparedWarnings([])
  }

  function openView(next: ApiView) {
    if (next === 'docs' && !specPath && selectedRequest?.sourceSpec) {
      setSpecPath(selectedRequest.sourceSpec)
    }
    setView(next)
  }

  function handleSpecPathChange(value: string) {
    setSpecPath(value)
    if (specView && specView.path !== value.trim()) {
      setSpecView(null)
      setImportReport(null)
    }
  }

  async function loadSpec() {
    const path = specPath.trim()
    if (!path) {
      setError('Enter a project-relative OpenAPI document path.')
      return
    }
    setSpecLoading(true)
    setError(null)
    setNotice(null)
    try {
      const next = await getApiSpecView(path)
      if (specPathRef.current.trim() !== path) return
      setSpecView(next)
      setSpecPath(path)
      setImportReport(null)
    } catch (reason) {
      setError(errorMessage(reason, 'The OpenAPI document could not be loaded.'))
    } finally {
      setSpecLoading(false)
    }
  }

  async function importSpec() {
    if (!workspace || !specView || specView.kind !== 'openapi' || importing) return
    setImporting(true)
    setError(null)
    setNotice(null)
    try {
      const result = await importOpenApi(specView.path)
      setImportReport(result.report)
      if (result.requests.length > 0) {
        const merged = mergeImport(workspaceRef.current ?? workspace, result)
        setWorkspace(merged.workspace)
        setSelectedRequestId(result.requests[0]?.id ?? null)
        setResponse(null)
        setCheckResults(null)
        setPrepared(null)
        setPreparedWarnings([])
        setDirty(true)
        setNotice(
          `Imported ${result.requests.length} request${result.requests.length === 1 ? '' : 's'} from ${specView.title}. Save the workspace to keep them.`,
        )
      } else {
        setNotice('No requests were imported. Review the report below.')
      }
    } catch (reason) {
      setError(errorMessage(reason, 'The OpenAPI operations could not be imported.'))
    } finally {
      setImporting(false)
    }
  }

  function openClientFromImport() {
    setView('client')
  }

  function mergeRequestImport(imported: ApiRequestImport, source: string) {
    if (!workspace || imported.requests.length === 0) return
    const merged = mergeImport(workspace, {
      collectionName: imported.collectionName,
      requests: imported.requests,
      suggestedVariables: imported.variables,
    })
    setWorkspace(merged.workspace)
    setSelectedRequestId(merged.workspace.collections.at(-1)?.requests[0]?.id ?? null)
    setResponse(null)
    setCheckResults(null)
    setCheckResults(null)
    setPrepared(null)
    setPreparedWarnings([])
    setDirty(true)
    const secrets = imported.report.secrets.length
    if (secrets > 0) {
      // The engine stored these before returning; saving refreshes whether
      // the OS keychain kept them.
      setSecretStatuses((current) => {
        const next = { ...current }
        for (const name of imported.report.secrets) {
          next[name] = { name, present: true, persisted: current[name]?.persisted ?? false }
        }
        return next
      })
    }
    setNotice(
      `Imported ${imported.requests.length} request${imported.requests.length === 1 ? '' : 's'} from ${source}${
        secrets > 0 ? `; ${secrets} secret${secrets === 1 ? '' : 's'} moved to the keychain` : ''
      }. Save the workspace to keep them.${
        imported.report.warnings.some((warning) => warning.includes('scripts'))
          ? ' Postman scripts were skipped; see the Import tab.'
          : ''
      }`,
    )
  }

  /**
   * Run every request of a collection in order. A request passes when all its
   * checks pass, or, without checks, when the status is below 400. The run
   * stops to ask before contacting an origin that is not trusted yet.
   */
  async function runCollection(collection: ApiCollection) {
    if (!workspace || run?.running || sending || collection.requests.length === 0) return
    runStopRef.current = false
    const variables = workspace.variables
    const base: ApiCollectionRunState = {
      collectionId: collection.id,
      collectionName: collection.name,
      total: collection.requests.length,
      rows: [],
      running: true,
      stopped: false,
      approval: null,
    }
    setRun(base)
    setView('client')
    setError(null)
    setNotice(null)
    const rows: ApiRunRow[] = []
    let stopped = false
    for (const request of collection.requests) {
      if (runStopRef.current) {
        stopped = true
        break
      }
      const row: ApiRunRow = {
        requestId: request.id,
        name: request.name,
        method: request.method,
        outcome: 'error',
        status: null,
        durationMs: null,
        checks: [],
        error: null,
      }
      try {
        const preparedRequest = await prepareApiRequest({
          request: requestInput(request),
          variables,
          title: request.name,
        })
        if (preparedRequest.requiresApproval) {
          setRun({ ...base, rows: [...rows], approval: preparedRequest })
          const trusted = await new Promise<boolean>((resolve) => {
            runApprovalRef.current = resolve
          })
          runApprovalRef.current = null
          if (!trusted) {
            stopped = true
            break
          }
          await approveApiPrepared(preparedRequest.preparedId)
        }
        setRun({ ...base, rows: [...rows], approval: null })
        const checks = request.checks ?? []
        const result = await runApiPrepared({
          preparedId: preparedRequest.preparedId,
          checks,
          variables,
        })
        row.status = result.response.status
        row.durationMs = result.response.durationMs
        row.checks = result.checks
        const passed =
          checks.length > 0
            ? result.checks.every((check) => check.passed)
            : result.response.status < 400
        row.outcome = passed ? 'passed' : 'failed'
      } catch (reason) {
        row.error = errorMessage(reason, 'The request could not be sent.')
      }
      rows.push(row)
      setRun({ ...base, rows: [...rows] })
    }
    if (stopped) {
      for (const request of collection.requests.slice(rows.length)) {
        rows.push({
          requestId: request.id,
          name: request.name,
          method: request.method,
          outcome: 'skipped',
          status: null,
          durationMs: null,
          checks: [],
          error: null,
        })
      }
    }
    setRun({ ...base, rows, running: false, stopped, approval: null })
  }

  function stopRun() {
    runStopRef.current = true
    runApprovalRef.current?.(false)
  }

  function answerRunApproval(trusted: boolean) {
    runApprovalRef.current?.(trusted)
  }

  if (!workspace) {
    return (
      <div className="api-workspace">
        <div className="api-workspace-state">
          {loading ? (
            <div className="api-state" role="status">
              <LoaderCircle className="spin" size={20} aria-hidden="true" />
              Loading the API workspace…
            </div>
          ) : (
            <div className="api-state api-state-error" role="alert">
              <CircleAlert size={22} aria-hidden="true" />
              <p>{error ?? 'The API workspace could not be loaded.'}</p>
              <Button variant="outline" size="sm" onClick={() => void reloadWorkspace()}>
                Try again
              </Button>
            </div>
          )}
        </div>
      </div>
    )
  }

  const preparedClasses =
    prepared?.addressClasses.map((item) => item.label).join(', ') ?? 'unknown'

  return (
    <div className="api-workspace">
      <div className="api-toolbar">
        <div className="api-view-tabs" role="group" aria-label="API views">
          <button
            type="button"
            className={`api-view-tab${view === 'client' ? ' is-active' : ''}`}
            aria-pressed={view === 'client'}
            onClick={() => openView('client')}
          >
            <Send size={14} aria-hidden="true" />
            Client
          </button>
          <button
            type="button"
            className={`api-view-tab${view === 'docs' ? ' is-active' : ''}`}
            aria-pressed={view === 'docs'}
            onClick={() => openView('docs')}
          >
            <BookOpen size={14} aria-hidden="true" />
            OpenAPI docs
          </button>
          <button
            type="button"
            className={`api-view-tab${view === 'import' ? ' is-active' : ''}`}
            aria-pressed={view === 'import'}
            onClick={() => openView('import')}
          >
            <FileInput size={14} aria-hidden="true" />
            Import
          </button>
          <button
            type="button"
            className={`api-view-tab${view === 'history' ? ' is-active' : ''}`}
            aria-pressed={view === 'history'}
            onClick={() => openView('history')}
          >
            <History size={14} aria-hidden="true" />
            History
          </button>
        </div>
        <div className="api-toolbar-actions">
          <span className="api-file-label" title=".engine/api/workspace.json">
            .engine/api/workspace.json
          </span>
          <span className={`api-save-state${dirty ? ' is-dirty' : ''}`}>
            {dirty ? 'Unsaved changes' : exists ? 'Saved' : 'New workspace'}
          </span>
          <Button
            variant="ghost"
            size="sm"
            onClick={() => void reloadWorkspace()}
            disabled={saving || loading}
          >
            <RefreshCw size={14} aria-hidden="true" />
            Reload
          </Button>
          <Button
            variant="outline"
            size="sm"
            onClick={() => void saveWorkspace()}
            disabled={!dirty || saving || loading}
          >
            {saving ? (
              <LoaderCircle className="spin" size={14} aria-hidden="true" />
            ) : (
              <Save size={14} aria-hidden="true" />
            )}
            {saving ? 'Saving…' : 'Save workspace'}
          </Button>
        </div>
      </div>

      {error ? (
        <div className="api-alert api-alert-error" role="alert">
          <CircleAlert size={16} aria-hidden="true" />
          <span>{error}</span>
          <button
            type="button"
            className="api-alert-dismiss"
            onClick={() => setError(null)}
            aria-label="Dismiss error"
          >
            <X size={14} aria-hidden="true" />
          </button>
        </div>
      ) : null}
      {notice ? (
        <div className="api-alert api-alert-notice" role="status">
          <span>{notice}</span>
          <button
            type="button"
            className="api-alert-dismiss"
            onClick={() => setNotice(null)}
            aria-label="Dismiss notice"
          >
            <X size={14} aria-hidden="true" />
          </button>
        </div>
      ) : null}

      <div className="api-body">
        <aside className="api-sidebar" aria-label="Requests and variables">
          <div className="api-sidebar-scroll">
            <div className="api-sidebar-head">
              <div>
                <p className="api-view-kicker">Collections</p>
                <h3>Requests</h3>
              </div>
              <Button
                variant="ghost"
                size="sm"
                onClick={() => createRequest()}
                aria-label="New request"
              >
                <Plus size={15} aria-hidden="true" />
                New
              </Button>
            </div>

            {workspace.collections.length === 0 ? (
              <p className="api-sidebar-empty api-muted">
                <strong>No requests yet.</strong> Use New, import an OpenAPI 3
                document from the docs tab, or import cURL or Postman from the Import tab.
              </p>
            ) : (
              <div className="api-collections">
                {workspace.collections.map((collection) => (
                  <section key={collection.id} className="api-collection">
                    <div className="api-collection-head">
                      <h4>{collection.name}</h4>
                      <div className="api-collection-actions">
                        <button
                          type="button"
                          className="api-icon-button"
                          onClick={() => void runCollection(collection)}
                          disabled={
                            collection.requests.length === 0 || sending || Boolean(run?.running)
                          }
                          aria-label={`Run collection ${collection.name}`}
                          title="Run every request and its checks"
                        >
                          <Play size={14} aria-hidden="true" />
                        </button>
                        <button
                          type="button"
                          className="api-icon-button"
                          onClick={() => createRequest(collection.id)}
                          aria-label={`New request in ${collection.name}`}
                        >
                          <Plus size={14} aria-hidden="true" />
                        </button>
                      </div>
                    </div>
                    {collection.requests.length === 0 ? (
                      <p className="api-muted api-collection-empty">No requests</p>
                    ) : (
                      <ul className="api-request-list">
                        {collection.requests.map((request) => (
                          <li key={request.id}>
                            <button
                              type="button"
                              className={`api-request-item${selectedRequestId === request.id ? ' is-selected' : ''}`}
                              aria-pressed={selectedRequestId === request.id}
                              onClick={() => selectRequest(request.id)}
                            >
                              <span
                                className={`api-method api-method-${request.method.toLowerCase()}`}
                              >
                                {request.method}
                              </span>
                              <span className="api-request-name">
                                {request.name || 'Untitled request'}
                              </span>
                            </button>
                          </li>
                        ))}
                      </ul>
                    )}
                  </section>
                ))}
              </div>
            )}

            <details className="api-variables" open>
              <summary>
                <KeyRound size={14} aria-hidden="true" />
                Variables
                <span className="api-count">{workspace.variables.length}</span>
              </summary>
              <p className="api-variables-note">
                Use <code>{'{{name}}'}</code> in the URL, headers or body. Secret values live in
                the OS keychain and are never written to the workspace file.
              </p>
              {workspace.variables.length === 0 ? (
                <p className="api-muted api-variables-empty">No variables yet.</p>
              ) : (
                <div className="api-variable-list">
                  {workspace.variables.map((variable, index) =>
                    variable.secret ? (
                      <div key={`secret-${index}`} className="api-variable-row api-secret-row">
                        <div className="api-secret-head">
                          <span className="api-secret-name">
                            <Lock size={12} aria-hidden="true" />
                            {variable.name}
                          </span>
                          <span
                            className={`api-secret-status${secretStatuses[variable.name]?.present ? ' is-set' : ''}`}
                          >
                            {statusLabel(secretStatuses[variable.name])}
                          </span>
                          <button
                            type="button"
                            className="api-icon-button"
                            onClick={() => void removeVariable(index)}
                            disabled={secretBusy === variable.name}
                            aria-label={`Remove secret variable ${variable.name}`}
                          >
                            <X size={13} aria-hidden="true" />
                          </button>
                        </div>
                        <div className="api-secret-entry">
                          <input
                            type="password"
                            className="api-input api-secret-input"
                            aria-label={`Secret value for ${variable.name}`}
                            placeholder={
                              secretStatuses[variable.name]?.present
                                ? 'Replace stored secret'
                                : 'Enter a secret'
                            }
                            value={secretDrafts[variable.name] ?? ''}
                            disabled={secretBusy === variable.name}
                            onChange={(event) =>
                              setSecretDrafts((current) => ({
                                ...current,
                                [variable.name]: event.target.value,
                              }))
                            }
                            onKeyDown={(event) => {
                              if (event.key === 'Enter' && !isImeKey(event)) {
                                event.preventDefault()
                                void setSecretValue(variable.name)
                              }
                            }}
                          />
                          <button
                            type="button"
                            className="api-mini-button"
                            onClick={() => void setSecretValue(variable.name)}
                            disabled={
                              !(secretDrafts[variable.name] ?? '') ||
                              secretBusy === variable.name
                            }
                          >
                            Set
                          </button>
                          <button
                            type="button"
                            className="api-mini-button"
                            onClick={() => void clearSecretValue(variable.name)}
                            disabled={
                              !secretStatuses[variable.name]?.present ||
                              secretBusy === variable.name
                            }
                          >
                            Clear
                          </button>
                        </div>
                      </div>
                    ) : (
                      <div key={`plain-${index}`} className="api-variable-row">
                        <input
                          className="api-input api-variable-name"
                          aria-label={`Variable name ${index + 1}`}
                          value={variable.name}
                          onChange={(event) =>
                            updateVariable(index, { name: event.target.value })
                          }
                        />
                        <input
                          className="api-input api-variable-value"
                          aria-label={`Value for ${variable.name || `variable ${index + 1}`}`}
                          value={variable.value ?? ''}
                          placeholder={variable.value === null ? 'Not set' : ''}
                          onChange={(event) =>
                            updateVariable(index, { value: event.target.value })
                          }
                        />
                        <button
                          type="button"
                          className="api-icon-button"
                          onClick={() => void removeVariable(index)}
                          aria-label={`Remove variable ${variable.name || index + 1}`}
                        >
                          <X size={13} aria-hidden="true" />
                        </button>
                      </div>
                    ),
                  )}
                </div>
              )}
              <div className="api-variable-actions">
                <Button variant="ghost" size="sm" onClick={() => addVariable(false)}>
                  <Braces size={13} aria-hidden="true" />
                  Add variable
                </Button>
                <Button variant="ghost" size="sm" onClick={() => addVariable(true)}>
                  <Lock size={13} aria-hidden="true" />
                  Add secret
                </Button>
              </div>
            </details>
          </div>
        </aside>

        <section className="api-main" aria-label="API workspace">
          {view === 'client' && run ? (
            <ApiCollectionRun
              run={run}
              onStop={stopRun}
              onApprove={() => answerRunApproval(true)}
              onCancelApproval={() => answerRunApproval(false)}
              onClose={() => setRun(null)}
              onSelectRequest={(id) => {
                setRun(null)
                selectRequest(id)
              }}
            />
          ) : view === 'client' ? (
            selectedRequest ? (
              <div className="api-client-view">
                <section className="api-request-pane" aria-label="Request">
                  <div className="api-request-head">
                    <div className="api-request-title">
                      <label className="api-field api-field-grow">
                        <span>Request name</span>
                        <input
                          className="api-input"
                          value={selectedRequest.name}
                          onChange={(event) =>
                            updateSelectedRequest((request) => ({
                              ...request,
                              name: event.target.value,
                            }))
                          }
                        />
                      </label>
                      <Button
                        variant="ghost"
                        size="sm"
                        onClick={() => void deleteSelectedRequest()}
                        aria-label={`Delete request ${selectedRequest.name}`}
                      >
                        <Trash2 size={14} aria-hidden="true" />
                        Delete
                      </Button>
                    </div>
                    {selectedRequest.sourceSpec ? (
                      <p className="api-source-line">
                        Imported from <code>{selectedRequest.sourceSpec}</code>
                      </p>
                    ) : null}
                  </div>

                  <div className="api-url-row">
                    <select
                      className="api-input api-method-select"
                      aria-label="HTTP method"
                      value={selectedRequest.method}
                      disabled={sending}
                      onChange={(event) =>
                        updateSelectedRequest((request) => ({
                          ...request,
                          method: event.target.value,
                        }))
                      }
                    >
                      {METHODS.map((method) => (
                        <option key={method} value={method}>
                          {method}
                        </option>
                      ))}
                    </select>
                    <input
                      className="api-input api-url-input"
                      aria-label="Request URL"
                      placeholder="https://api.example.com/{{path}}"
                      value={selectedRequest.url}
                      disabled={sending}
                      onChange={(event) =>
                        updateSelectedRequest((request) => ({
                          ...request,
                          url: event.target.value,
                        }))
                      }
                      onKeyDown={(event) => {
                        if (event.key === 'Enter' && !isImeKey(event)) {
                          event.preventDefault()
                          void sendRequest()
                        }
                      }}
                    />
                    <Button
                      size="sm"
                      onClick={() => void sendRequest()}
                      disabled={
                        !selectedRequest.url.trim() || sending || prepared !== null
                      }
                    >
                      {sending ? (
                        <LoaderCircle className="spin" size={14} aria-hidden="true" />
                      ) : (
                        <Send size={14} aria-hidden="true" />
                      )}
                      {sending ? 'Sending…' : 'Send'}
                    </Button>
                  </div>

                  {literalSensitiveHeader ? (
                    <div className="api-inline-warning" role="note">
                      <ShieldAlert size={14} aria-hidden="true" />
                      Sensitive header values are never written to the workspace file. Use{' '}
                      <code>{'{{variable}}'}</code> and store the value as a secret.
                    </div>
                  ) : null}

                  {prepared ? (
                    <div className="api-approval" role="group" aria-label="Destination approval">
                      <div className="api-approval-copy">
                        <ShieldAlert size={18} aria-hidden="true" />
                        <div>
                          <strong>Trust {prepared.origin}?</strong>
                          <p>
                            This request will contact {preparedClasses}. Elucid remembers this
                            approval for the project until you revoke it in History.
                          </p>
                        </div>
                      </div>
                      {preparedWarnings.length > 0 ? (
                        <ul className="api-warning-list">
                          {preparedWarnings.map((warning) => (
                            <li key={warning}>{warning}</li>
                          ))}
                        </ul>
                      ) : null}
                      <div className="api-approval-actions">
                        <Button
                          size="sm"
                          onClick={() => void approveAndSend()}
                          disabled={sending}
                        >
                          {sending ? (
                            <LoaderCircle className="spin" size={14} aria-hidden="true" />
                          ) : (
                            <ShieldAlert size={14} aria-hidden="true" />
                          )}
                          {sending ? 'Sending…' : 'Trust and send'}
                        </Button>
                        <Button
                          variant="ghost"
                          size="sm"
                          onClick={cancelApproval}
                          disabled={sending}
                        >
                          Cancel
                        </Button>
                      </div>
                    </div>
                  ) : null}

                  {preparedWarnings.length > 0 && !prepared ? (
                    <div className="api-inline-warning" role="note">
                      <CircleAlert size={14} aria-hidden="true" />
                      <span>
                        Prepared request warnings: {preparedWarnings.join(' ')}
                      </span>
                    </div>
                  ) : null}

                  <div className="api-request-tabs" role="group" aria-label="Request sections">
                    <button
                      type="button"
                      className={`api-subtab${requestSection === 'headers' ? ' is-active' : ''}`}
                      aria-pressed={requestSection === 'headers'}
                      onClick={() => setRequestSection('headers')}
                    >
                      Headers
                      <span className="api-count">{selectedRequest.headers.length}</span>
                    </button>
                    <button
                      type="button"
                      className={`api-subtab${requestSection === 'body' ? ' is-active' : ''}`}
                      aria-pressed={requestSection === 'body'}
                      onClick={() => setRequestSection('body')}
                    >
                      Body
                    </button>
                    <button
                      type="button"
                      className={`api-subtab${requestSection === 'checks' ? ' is-active' : ''}`}
                      aria-pressed={requestSection === 'checks'}
                      onClick={() => setRequestSection('checks')}
                    >
                      <ListChecks size={13} aria-hidden="true" />
                      Checks
                      <span className="api-count">{selectedRequest.checks?.length ?? 0}</span>
                    </button>
                  </div>

                  {requestSection === 'checks' ? (
                    <ApiChecksEditor
                      checks={selectedRequest.checks ?? []}
                      disabled={sending}
                      newId={() => newId('check')}
                      onChange={(checks) =>
                        updateSelectedRequest((request) => ({ ...request, checks }))
                      }
                    />
                  ) : requestSection === 'headers' ? (
                    <div className="api-headers-panel">
                      {selectedRequest.headers.length > 0 ? (
                        <div className="api-header-table">
                          <div className="api-header-labels" aria-hidden="true">
                            <span>Header</span>
                            <span>Value</span>
                            <span />
                          </div>
                          {selectedRequest.headers.map((header, index) => (
                            <div key={index} className="api-header-row">
                              <input
                                className="api-input"
                                aria-label={`Header name ${index + 1}`}
                                placeholder="Content-Type"
                                value={header.name}
                                onChange={(event) =>
                                  updateHeader(index, 'name', event.target.value)
                                }
                              />
                              <input
                                className="api-input"
                                aria-label={`Header value ${index + 1}`}
                                placeholder="application/json"
                                value={header.value}
                                onChange={(event) =>
                                  updateHeader(index, 'value', event.target.value)
                                }
                              />
                              <button
                                type="button"
                                className="api-icon-button"
                                onClick={() => removeHeader(index)}
                                aria-label={`Remove header ${index + 1}`}
                              >
                                <X size={14} aria-hidden="true" />
                              </button>
                            </div>
                          ))}
                        </div>
                      ) : (
                        <p className="api-muted">No headers yet.</p>
                      )}
                      <Button variant="ghost" size="sm" onClick={addHeader}>
                        <Plus size={14} aria-hidden="true" />
                        Add header
                      </Button>
                    </div>
                  ) : (
                    <div className="api-body-panel">
                      <label className="api-checkbox">
                        <input
                          type="checkbox"
                          checked={selectedRequest.body !== null}
                          onChange={(event) => setBodyEnabled(event.target.checked)}
                        />
                        Include request body
                      </label>
                      <textarea
                        className="api-body-input"
                        aria-label="Request body"
                        spellCheck={false}
                        placeholder={
                          selectedRequest.body === null
                            ? 'Enable the body to edit it.'
                            : '{}'
                        }
                        value={selectedRequest.body ?? ''}
                        disabled={selectedRequest.body === null}
                        onChange={(event) =>
                          updateSelectedRequest((request) => ({
                            ...request,
                            body: event.target.value,
                          }))
                        }
                      />
                      <p className="api-muted api-body-hint">
                        Variables such as <code>{'{{token}}'}</code> are resolved by Elucid
                        immediately before the request is sent.
                      </p>
                    </div>
                  )}
                </section>

                <section className="api-response-pane" aria-label="Response">
                  <div className="api-response-head">
                    <div>
                      <p className="api-view-kicker">Response</p>
                      <h3>{response ? 'Result' : 'Waiting for a request'}</h3>
                    </div>
                    {response ? (
                      <span
                        className={`api-status api-status-${statusTone(response.status)}`}
                      >
                        {response.status} {response.statusText}
                      </span>
                    ) : null}
                  </div>
                  {sending ? (
                    <div className="api-state" role="status">
                      <LoaderCircle className="spin" size={18} aria-hidden="true" />
                      Sending the request…
                    </div>
                  ) : response ? (
                    <div className="api-response-content">
                      <div className="api-response-meta">
                        <span>
                          <Clock3 size={13} aria-hidden="true" /> {response.durationMs} ms
                        </span>
                        <span>{formatBytes(response.bodyBytes)}</span>
                        <code title={response.finalUrl}>{response.finalUrl}</code>
                      </div>
                      {checkResults ? <ApiCheckResults results={checkResults} /> : null}
                      <div className="api-request-tabs" role="group" aria-label="Response sections">
                        <button
                          type="button"
                          className={`api-subtab${responseSection === 'body' ? ' is-active' : ''}`}
                          aria-pressed={responseSection === 'body'}
                          onClick={() => setResponseSection('body')}
                        >
                          Body
                        </button>
                        <button
                          type="button"
                          className={`api-subtab${responseSection === 'headers' ? ' is-active' : ''}`}
                          aria-pressed={responseSection === 'headers'}
                          onClick={() => setResponseSection('headers')}
                        >
                          Headers
                          <span className="api-count">{response.headers.length}</span>
                        </button>
                      </div>
                      {responseSection === 'body' ? (
                        response.bodyText !== null ? (
                          response.bodyText.trim() === '' ? (
                            <p className="api-muted">Empty response body.</p>
                          ) : (
                            <pre className="api-response-body">
                              {formatBodyText(response.bodyText)}
                            </pre>
                          )
                        ) : response.bodyBase64 !== null ? (
                          <div>
                            <p className="api-muted">
                              Binary response ({formatBytes(response.bodyBytes)}). Showing a
                              base64 preview.
                            </p>
                            <pre className="api-response-body">
                              {response.bodyBase64.slice(0, BINARY_PREVIEW_LIMIT)}
                              {response.bodyBase64.length > BINARY_PREVIEW_LIMIT ? '\n…' : ''}
                            </pre>
                          </div>
                        ) : (
                          <p className="api-muted">No response body.</p>
                        )
                      ) : response.headers.length === 0 ? (
                        <p className="api-muted">No response headers.</p>
                      ) : (
                        <div className="api-response-headers">
                          {response.headers.map((header, index) => (
                            <div key={index} className="api-response-header-row">
                              <span>{header.name}</span>
                              <code>{header.value}</code>
                            </div>
                          ))}
                        </div>
                      )}
                    </div>
                  ) : (
                    <div className="api-empty-card api-response-empty">
                      <Braces size={20} aria-hidden="true" />
                      <p>Send the request to inspect the status, headers and body.</p>
                    </div>
                  )}
                </section>
              </div>
            ) : (
              <div className="api-empty-main">
                <Braces size={26} aria-hidden="true" />
                <h3>Start with a request</h3>
                <p>
                  Create a request or import an OpenAPI 3 document. Elucid sends through its
                  native HTTP runner, and a new origin always asks before it is contacted.
                </p>
                <Button size="sm" onClick={() => createRequest()}>
                  <Plus size={14} aria-hidden="true" />
                  New request
                </Button>
              </div>
            )
          ) : view === 'import' ? (
            <ApiImportPanel
              onImported={mergeRequestImport}
              onOpenClient={() => setView('client')}
              onError={setError}
            />
          ) : view === 'docs' ? (
            <div className="api-docs-panel">
              <div className="api-view-intro">
                <div>
                  <p className="api-view-kicker">OpenAPI</p>
                  <h3>Read the contract before you send</h3>
                  <p className="api-muted">
                    Project-relative paths only. External $refs are rejected, and Try-it and
                    authentication are disabled in this read-only view.
                  </p>
                </div>
              </div>
              <div className="api-docs-load-row">
                <label className="api-field api-field-grow">
                  <span>Specification path</span>
                  <input
                    className="api-input"
                    placeholder="openapi.yaml"
                    value={specPath}
                    onChange={(event) => handleSpecPathChange(event.target.value)}
                  />
                </label>
                <Button
                  variant="outline"
                  size="sm"
                  onClick={() => void loadSpec()}
                  disabled={specLoading || !specPath.trim()}
                >
                  {specLoading ? (
                    <LoaderCircle className="spin" size={14} aria-hidden="true" />
                  ) : (
                    <BookOpen size={14} aria-hidden="true" />
                  )}
                  {specLoading ? 'Loading…' : 'Load docs'}
                </Button>
                <Button
                  size="sm"
                  onClick={() => void importSpec()}
                  disabled={!canImport}
                >
                  {importing ? (
                    <LoaderCircle className="spin" size={14} aria-hidden="true" />
                  ) : (
                    <Plus size={14} aria-hidden="true" />
                  )}
                  {importing ? 'Importing…' : 'Import operations'}
                </Button>
              </div>

              {specView ? (
                <div className="api-docs-summary">
                  <div>
                    <strong>{specView.title}</strong>
                    <span>{specView.path}</span>
                  </div>
                  <span>
                    {specView.kind === 'swagger' ? 'Swagger' : 'OpenAPI'}{' '}
                    {specView.specVersion}
                  </span>
                  <span>{specView.operationCount} operations</span>
                  {specView.kind === 'swagger' ? (
                    <span className="api-muted">
                      Docs can render Swagger 2.0; request import supports OpenAPI 3.x.
                    </span>
                  ) : null}
                </div>
              ) : null}

              {importReport ? (
                <div className="api-import-report" role="status">
                  <div className="api-import-report-head">
                    <strong>
                      Imported {importReport.requestCount} request
                      {importReport.requestCount === 1 ? '' : 's'} from{' '}
                      {importReport.operationCount} operation
                      {importReport.operationCount === 1 ? '' : 's'}
                    </strong>
                    <Button variant="ghost" size="xs" onClick={openClientFromImport}>
                      Open Client
                    </Button>
                  </div>
                  {importReport.missingVariables.length > 0 ? (
                    <p>
                      Variables that may need values:{' '}
                      {importReport.missingVariables.map((name, index) => (
                        <span key={name}>
                          {index > 0 ? ', ' : ''}
                          <code>{name}</code>
                        </span>
                      ))}
                    </p>
                  ) : null}
                  {importReport.skipped.length > 0 ? (
                    <ul className="api-warning-list">
                      {importReport.skipped.map((item) => (
                        <li key={item}>{item}</li>
                      ))}
                    </ul>
                  ) : null}
                  {importReport.warnings.length > 0 ? (
                    <ul className="api-warning-list">
                      {importReport.warnings.map((item) => (
                        <li key={item}>{item}</li>
                      ))}
                    </ul>
                  ) : null}
                </div>
              ) : null}

              {specView ? (
                <div className="api-docs-frame">
                  <Suspense
                    fallback={
                      <div className="api-state" role="status">
                        <LoaderCircle className="spin" size={18} aria-hidden="true" />
                        Loading the documentation renderer…
                      </div>
                    }
                  >
                    <OpenApiDocs spec={specView.spec} theme={theme} />
                  </Suspense>
                </div>
              ) : (
                <div className="api-empty-card api-docs-empty">
                  <BookOpen size={20} aria-hidden="true" />
                  <p>
                    Enter a project-relative OpenAPI or Swagger document and load it to browse
                    its operations and import OpenAPI 3 operations as requests.
                  </p>
                </div>
              )}
            </div>
          ) : (
            <ApiHistoryPanel onError={setError} />
          )}
        </section>
      </div>
    </div>
  )
}
