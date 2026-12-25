import {
  useEffect,
  useId,
  useRef,
  useState,
  type FormEvent,
} from 'react'
import {
  memorySettings,
  sessionRead,
  sessionSearch,
  setMemorySettings,
} from '../api'
import type {
  MemorySettings,
  SessionRead,
  SessionSearchHit,
  SessionSearchResponse,
} from '../types'

export type SessionHistoryProps = {
  /** App-owned navigation seam; Task 11 performs the guarded project switch. */
  onOpenSession?: (sessionId: string, projectRoot: string | null) => void
  onDirtyChange?: (dirty: boolean) => void
}

const QUERY_MAX_CHARS = 512
const QUERY_LIMIT_NOTE = 20
const READ_PAGE_SIZE = 20

type KnownProject = {
  projectId: string
  label: string
  root?: string
}

function errorText(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return 'The engine reported an unexpected history error.'
}

function scalarCount(value: string): number {
  return Array.from(value).length
}

function formatTimestamp(value: number): string {
  const date = new Date(value)
  if (Number.isNaN(date.getTime())) return 'Unknown time'
  return date.toLocaleString()
}

function roleLabel(role: string): string {
  if (role === 'user') return 'User'
  if (role === 'assistant') return 'Assistant'
  return role
}

function redactionLabel(count: number): string {
  return `${count} redaction${count === 1 ? '' : 's'}`
}

function projectOptionLabel(project: KnownProject): string {
  return project.root
    ? `${project.label} — ${project.root}`
    : project.label
}

function mergeProjects(
  previous: KnownProject[],
  hits: SessionSearchHit[],
): KnownProject[] {
  const byId = new Map(previous.map((project) => [project.projectId, project]))
  for (const hit of hits) {
    const existing = byId.get(hit.projectId)
    byId.set(hit.projectId, {
      projectId: hit.projectId,
      label: hit.projectLabel,
      root: hit.projectRoot ?? existing?.root,
    })
  }
  return Array.from(byId.values()).sort((left, right) => {
    const byLabel = left.label.localeCompare(right.label)
    if (byLabel !== 0) return byLabel
    return (left.root ?? '').localeCompare(right.root ?? '')
  })
}

function openDisabledReason(
  hit: SessionSearchHit,
  onOpenSession: SessionHistoryProps['onOpenSession'],
): string | null {
  if (!hit.projectAvailable) {
    return hit.projectRoot
      ? `The project folder is unavailable at ${hit.projectRoot}.`
      : 'The project folder is unavailable.'
  }
  if (!hit.projectRoot) {
    return 'The project folder location was not recorded for this session.'
  }
  if (!onOpenSession) {
    return 'Opening a session is not available in this build.'
  }
  return null
}

export function SessionHistory({
  onOpenSession,
  onDirtyChange,
}: SessionHistoryProps) {
  const [settings, setSettings] = useState<MemorySettings | null>(null)
  const [settingsChecked, setSettingsChecked] = useState(false)
  const [settingsLoading, setSettingsLoading] = useState(true)
  const [settingsLoadError, setSettingsLoadError] = useState<string | null>(null)
  const [settingsSaveError, setSettingsSaveError] = useState<string | null>(
    null,
  )
  const [settingsSaving, setSettingsSaving] = useState(false)
  const [settingsAttempt, setSettingsAttempt] = useState(0)

  const [queryInput, setQueryInput] = useState('')
  const [submittedQuery, setSubmittedQuery] = useState('')
  const [projectFilterId, setProjectFilterId] = useState('')
  const [knownProjects, setKnownProjects] = useState<KnownProject[]>([])
  const [searchLoading, setSearchLoading] = useState(false)
  const [searchError, setSearchError] = useState<string | null>(null)
  const [searchResponse, setSearchResponse] =
    useState<SessionSearchResponse | null>(null)

  const [read, setRead] = useState<SessionRead | null>(null)
  const [readLoading, setReadLoading] = useState(false)
  const [readError, setReadError] = useState<string | null>(null)
  const [notice, setNotice] = useState<string | null>(null)

  const headingRef = useRef<HTMLHeadingElement | null>(null)
  const settingsCheckboxRef = useRef<HTMLInputElement | null>(null)
  const settingsSaveErrorRef = useRef<HTMLDivElement | null>(null)
  const searchErrorRef = useRef<HTMLDivElement | null>(null)
  const readErrorRef = useRef<HTMLDivElement | null>(null)
  const readHeadingRef = useRef<HTMLHeadingElement | null>(null)
  const readTriggerRef = useRef<HTMLElement | null>(null)
  const readJustOpenedRef = useRef(false)
  const readRequestRef = useRef(0)
  const settingsSaveSuccessRef = useRef(false)
  const dirtyCallback = useRef(onDirtyChange)

  const headingId = useId()
  const settingsWarningId = useId()
  const settingsHelpId = useId()
  const settingsCheckboxId = useId()
  const settingsSaveErrorId = useId()
  const queryId = useId()
  const queryCountId = useId()
  const projectFilterIdValue = useId()
  const searchErrorId = useId()
  const readErrorId = useId()
  const openReasonBaseId = useId()

  const settingsDirty =
    settings !== null &&
    settingsChecked !== settings.crossProjectRecallEnabled
  const dirty = settingsDirty

  useEffect(() => {
    dirtyCallback.current = onDirtyChange
  })

  useEffect(() => {
    dirtyCallback.current?.(dirty)
  }, [dirty])

  useEffect(
    () => () => {
      dirtyCallback.current?.(false)
    },
    [],
  )

  useEffect(() => {
    let active = true
    void memorySettings()
      .then((next) => {
        if (!active) return
        setSettings(next)
        setSettingsChecked(next.crossProjectRecallEnabled)
        setSettingsLoadError(null)
        setSettingsLoading(false)
      })
      .catch((failure: unknown) => {
        if (!active) return
        setSettingsLoadError(errorText(failure))
        setSettingsLoading(false)
      })
    return () => {
      active = false
    }
  }, [settingsAttempt])

  useEffect(() => {
    if (searchError) searchErrorRef.current?.focus()
  }, [searchError])

  useEffect(() => {
    if (readError) readErrorRef.current?.focus()
  }, [readError])

  useEffect(() => {
    if (!read || !readJustOpenedRef.current) return
    readJustOpenedRef.current = false
    readHeadingRef.current?.focus()
  }, [read])

  useEffect(() => {
    if (!settingsSaveError) return
    settingsSaveErrorRef.current?.focus()
  }, [settingsSaveError])

  useEffect(() => {
    if (!settingsSaveSuccessRef.current || settingsSaving) return
    settingsSaveSuccessRef.current = false
    if (settingsSaveError) return
    settingsCheckboxRef.current?.focus()
  }, [settingsSaving, settingsSaveError])

  const pendingLabel = settingsSaving
    ? 'Saving memory settings…'
    : searchLoading
      ? 'Searching retained sessions…'
      : readLoading
        ? 'Reading retained session messages…'
        : null

  async function saveSettings(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!settings || !settingsDirty || settingsSaving) return
    setSettingsSaving(true)
    setSettingsSaveError(null)
    setNotice(null)
    settingsSaveSuccessRef.current = false
    try {
      const next = await setMemorySettings({
        crossProjectRecallEnabled: settingsChecked,
      })
      setSettings(next)
      setSettingsChecked(next.crossProjectRecallEnabled)
      setNotice('Memory settings saved.')
      settingsSaveSuccessRef.current = true
    } catch (failure) {
      setSettingsSaveError(errorText(failure))
    } finally {
      setSettingsSaving(false)
    }
  }

  async function performSearch(query: string, projectId: string) {
    if (searchLoading) return
    setSearchLoading(true)
    setSearchError(null)
    setNotice(null)
    setSearchResponse(null)
    try {
      const response = await sessionSearch({
        query,
        projectId: projectId.length > 0 ? projectId : null,
      })
      setSearchResponse(response)
      setKnownProjects((previous) => mergeProjects(previous, response.hits))
      setNotice(
        `Found ${response.hits.length} retained session hit${response.hits.length === 1 ? '' : 's'}.`,
      )
    } catch (failure) {
      setSearchError(errorText(failure))
    } finally {
      setSearchLoading(false)
    }
  }

  function submitSearch(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (searchLoading) return
    const query = queryInput.trim()
    const chars = scalarCount(query)
    if (chars > QUERY_MAX_CHARS) {
      setSearchError(
        `Search query is ${chars} characters; the limit is ${QUERY_MAX_CHARS}.`,
      )
      return
    }
    if (query.length === 0) {
      setSearchError('Enter a search query to search retained sessions.')
      return
    }
    setSubmittedQuery(query)
    void performSearch(query, projectFilterId)
  }

  function clearSearch() {
    setQueryInput('')
    setSubmittedQuery('')
    setProjectFilterId('')
    setSearchResponse(null)
    setSearchError(null)
    setNotice(null)
  }

  async function openRead(
    hit: SessionSearchHit,
    trigger: HTMLElement | null,
  ) {
    if (readLoading) return
    const request = ++readRequestRef.current
    readTriggerRef.current = trigger
    readJustOpenedRef.current = true
    setReadError(null)
    setReadLoading(true)
    setRead(null)
    setNotice(null)
    try {
      const page = await sessionRead({ sessionId: hit.sessionId })
      if (request !== readRequestRef.current) return
      setRead(page)
      setNotice(
        `Read ${page.messages.length} message${page.messages.length === 1 ? '' : 's'} from ${page.sessionTitle}.`,
      )
    } catch (failure) {
      if (request !== readRequestRef.current) return
      readJustOpenedRef.current = false
      setReadError(errorText(failure))
    } finally {
      if (request === readRequestRef.current) setReadLoading(false)
    }
  }

  async function loadReadPage(sessionId: string, offset: number) {
    if (readLoading) return
    const request = ++readRequestRef.current
    setReadLoading(true)
    setReadError(null)
    setNotice(null)
    try {
      const page = await sessionRead({
        sessionId,
        offset,
        limit: read?.limit ?? READ_PAGE_SIZE,
      })
      if (request !== readRequestRef.current) return
      setRead(page)
      const first = page.messages.length > 0 ? page.offset + 1 : page.offset
      const last = page.offset + page.messages.length
      setNotice(
        page.messages.length > 0
          ? `Loaded messages ${first}–${last} of ${page.total}.`
          : `No messages on page starting at ${page.offset}.`,
      )
    } catch (failure) {
      if (request !== readRequestRef.current) return
      setReadError(errorText(failure))
    } finally {
      if (request === readRequestRef.current) setReadLoading(false)
    }
  }

  function closeRead() {
    readRequestRef.current += 1
    const trigger = readTriggerRef.current
    readTriggerRef.current = null
    readJustOpenedRef.current = false
    setRead(null)
    setReadError(null)
    setReadLoading(false)
    if (trigger && trigger.isConnected) {
      trigger.focus()
    } else {
      headingRef.current?.focus()
    }
  }

  const projectFilterValue =
    projectFilterId && knownProjects.some((project) => project.projectId === projectFilterId)
      ? projectFilterId
      : ''

  return (
    <div
      className="skills-manager session-history"
      role="region"
      aria-labelledby={headingId}
      aria-busy={settingsLoading || settingsSaving || searchLoading || readLoading}
    >
      <h2
        ref={headingRef}
        id={headingId}
        className="skills-manager-heading"
        tabIndex={-1}
      >
        Session history
      </h2>
      <p
        className="ai-success skills-announcer"
        role="status"
        aria-live="polite"
      >
        {pendingLabel ?? notice ?? ''}
      </p>

      <section
        className="skills-section"
        aria-label="Agent cross-project recall setting"
      >
        <div className="ai-section-head">
          <h3>Agent cross-project recall</h3>
        </div>
        <p className="ai-muted">
          This setting controls only the agent&apos;s cross-project
          search_sessions/read_session tools. The user-driven History search and
          read below are not gated by it.
        </p>
        {settingsLoading ? (
          <p className="ai-muted">Loading memory settings…</p>
        ) : settingsLoadError ? (
          <>
            <div className="skills-error-summary" role="alert">
              Memory settings could not be loaded: {settingsLoadError}
            </div>
            <button
              type="button"
              className="ai-small-button"
              onClick={() => {
                setSettingsLoading(true)
                setSettingsLoadError(null)
                setSettingsAttempt((previous) => previous + 1)
              }}
            >
              Retry memory settings
            </button>
          </>
        ) : settings ? (
          <form
            className="session-history-settings"
            aria-label="Agent cross-project recall settings"
            onSubmit={(event) => void saveSettings(event)}
          >
            <p
              id={settingsWarningId}
              className="ai-warning"
              role="note"
              aria-label="Cross-project recall warning"
            >
              {settings.crossProjectRecallWarning}
            </p>
            <p id={settingsHelpId} className="ai-muted">
              Default:{' '}
              {settings.crossProjectRecallDefault ? 'on' : 'off'} · requires
              explicit all_projects:{' '}
              {settings.crossProjectRecallRequiresExplicitAllProjects
                ? 'yes'
                : 'no'}{' '}
              · History search gated:{' '}
              {settings.historySearchGated ? 'yes' : 'no'}.
            </p>
            <label className="ai-check" htmlFor={settingsCheckboxId}>
              <input
                ref={settingsCheckboxRef}
                id={settingsCheckboxId}
                type="checkbox"
                checked={settingsChecked}
                disabled={settingsSaving}
                aria-describedby={`${settingsWarningId} ${settingsHelpId}`}
                onChange={(event) => {
                  setSettingsChecked(event.target.checked)
                  setSettingsSaveError(null)
                }}
              />
              <span>Enable agent cross-project recall</span>
            </label>
            <dl className="skills-meta">
              <div>
                <dt>Current setting</dt>
                <dd>
                  {settings.crossProjectRecallEnabled ? 'Enabled' : 'Disabled'}
                </dd>
              </div>
              <div>
                <dt>Default</dt>
                <dd>
                  {settings.crossProjectRecallDefault ? 'Enabled' : 'Disabled'}
                </dd>
              </div>
              <div>
                <dt>Setting key</dt>
                <dd>
                  <code>{settings.crossProjectRecallSettingKey}</code>
                </dd>
              </div>
              <div>
                <dt>Requires explicit all_projects</dt>
                <dd>
                  {settings.crossProjectRecallRequiresExplicitAllProjects
                    ? 'Yes'
                    : 'No'}
                </dd>
              </div>
              <div>
                <dt>History search gated by this setting</dt>
                <dd>{settings.historySearchGated ? 'Yes' : 'No'}</dd>
              </div>
            </dl>
            {settingsSaveError ? (
              <div
                ref={settingsSaveErrorRef}
                id={settingsSaveErrorId}
                className="skills-error-summary"
                role="alert"
                tabIndex={-1}
              >
                <strong>Memory settings save failed:</strong>{' '}
                {settingsSaveError}
              </div>
            ) : null}
            <div className="ai-row">
              <button
                type="submit"
                className="ai-primary-button"
                disabled={settingsSaving || !settingsDirty}
              >
                Save memory settings
              </button>
              <button
                type="button"
                className="ai-small-button"
                disabled={settingsSaving || !settingsDirty}
                onClick={() => {
                  setSettingsChecked(settings.crossProjectRecallEnabled)
                  setSettingsSaveError(null)
                }}
              >
                Revert setting
              </button>
            </div>
          </form>
        ) : null}
      </section>

      <section className="skills-section" aria-label="History search">
        <div className="ai-section-head">
          <h3>History search</h3>
        </div>
        <p className="ai-muted">
          Search retained user and assistant messages across every project.
          History is not gated by the agent cross-project recall setting; tool
          payloads and context rows are never returned. Every hit and read
          message is redacted at this boundary.
        </p>
        <form
          className="memory-search"
          aria-label="Session history search form"
          onSubmit={submitSearch}
        >
          <label className="ai-field" htmlFor={queryId}>
            <span>Search retained sessions</span>
            <input
              id={queryId}
              type="search"
              value={queryInput}
              onChange={(event) => setQueryInput(event.target.value)}
              aria-invalid={searchError !== null ? true : undefined}
              aria-describedby={[
                queryCountId,
                searchError ? searchErrorId : null,
              ]
                .filter((value): value is string => value !== null)
                .join(' ')}
            />
          </label>
          <p id={queryCountId} className="ai-muted">
            {scalarCount(queryInput.trim())} / {QUERY_MAX_CHARS} Unicode
            characters. Searches return at most {QUERY_LIMIT_NOTE} hits.
          </p>
          <label className="ai-field" htmlFor={projectFilterIdValue}>
            <span>Project filter</span>
            <select
              id={projectFilterIdValue}
              value={projectFilterValue}
              onChange={(event) => setProjectFilterId(event.target.value)}
            >
              <option value="">All projects</option>
              {knownProjects.map((project) => (
                <option key={project.projectId} value={project.projectId}>
                  {projectOptionLabel(project)}
                </option>
              ))}
            </select>
          </label>
          {knownProjects.length === 0 ? (
            <p className="ai-muted">
              Project options appear after a search returns retained sessions.
              The filter sends the opaque project id, never a guessed path.
            </p>
          ) : (
            <p className="ai-muted">
              Select a project and search again to apply the opaque project
              filter.
            </p>
          )}
          <div className="ai-row">
            <button
              type="submit"
              className="ai-primary-button"
              disabled={searchLoading}
            >
              Search history
            </button>
            {queryInput.length > 0 ||
            submittedQuery.length > 0 ||
            searchResponse !== null ? (
              <button
                type="button"
                className="ai-small-button"
                disabled={searchLoading}
                onClick={clearSearch}
              >
                Clear search
              </button>
            ) : null}
          </div>
        </form>
        {searchError ? (
          <div
            ref={searchErrorRef}
            id={searchErrorId}
            className="skills-error-summary"
            role="alert"
            tabIndex={-1}
          >
            <strong>Session history search failed:</strong> {searchError}
          </div>
        ) : null}
        {searchLoading ? (
          <p className="ai-muted">Searching retained sessions…</p>
        ) : null}
        {readLoading && !read ? (
          <p className="ai-muted">Reading retained session messages…</p>
        ) : null}
        {readError ? (
          <div
            ref={readErrorRef}
            id={readErrorId}
            className="skills-error-summary"
            role="alert"
            tabIndex={-1}
          >
            <strong>Session read failed:</strong> {readError}
          </div>
        ) : null}
        {read ? (
          <section
            className="skills-panel session-history-read"
            aria-label="Session read"
            aria-busy={readLoading}
          >
            <div className="ai-section-head">
              <h4 ref={readHeadingRef} tabIndex={-1}>
                Session read: {read.sessionTitle}
              </h4>
              <button
                type="button"
                className="ai-small-button"
                onClick={closeRead}
              >
                Close session read
              </button>
            </div>
            <ul className="skills-badges" aria-label="Session read status">
              <li className="skills-badge">{read.projectLabel}</li>
              {!read.projectAvailable ? (
                <li className="skills-badge is-danger">
                  Project unavailable
                </li>
              ) : null}
              {read.redactionCount > 0 ? (
                <li className="skills-badge">
                  {redactionLabel(read.redactionCount)}
                </li>
              ) : null}
            </ul>
            <dl className="skills-meta">
              <div>
                <dt>Session</dt>
                <dd>
                  <code>{read.sessionId}</code>
                </dd>
              </div>
              <div>
                <dt>Project</dt>
                <dd>
                  {read.projectLabel}
                  {read.projectRoot ? (
                    <>
                      {' '}
                      · <code>{read.projectRoot}</code>
                    </>
                  ) : null}
                </dd>
              </div>
              <div>
                <dt>Project available</dt>
                <dd>{read.projectAvailable ? 'Yes' : 'No'}</dd>
              </div>
              <div>
                <dt>Messages on this page</dt>
                <dd>
                  {read.messages.length} of {read.total}
                  {read.total > 0 && read.messages.length > 0
                    ? ` · offsets ${read.offset}–${read.offset + read.messages.length - 1}`
                    : ''}
                </dd>
              </div>
              <div>
                <dt>Has more messages</dt>
                <dd>{read.hasMore ? 'Yes' : 'No'}</dd>
              </div>
              <div>
                <dt>Page limit</dt>
                <dd>{read.limit}</dd>
              </div>
              <div>
                <dt>Session created</dt>
                <dd>{formatTimestamp(read.sessionCreatedAtMs)}</dd>
              </div>
              <div>
                <dt>Session updated</dt>
                <dd>{formatTimestamp(read.sessionUpdatedAtMs)}</dd>
              </div>
              <div>
                <dt>Redactions (title and this page)</dt>
                <dd>{read.redactionCount}</dd>
              </div>
            </dl>
            {read.messages.length === 0 ? (
              <p className="ai-muted skills-empty">
                No user or assistant messages are retained on this page.
              </p>
            ) : (
              <div className="skills-candidates">
                {read.messages.map((message) => (
                  <article
                    key={message.messageId}
                    className="skills-candidate"
                    aria-label={`${roleLabel(message.role)} message at ${formatTimestamp(message.createdAtMs)}`}
                  >
                    <div className="skills-candidate-head">
                      <h4>
                        {roleLabel(message.role)} message ·{' '}
                        {formatTimestamp(message.createdAtMs)}
                      </h4>
                      <ul
                        className="skills-badges"
                        aria-label="Message status"
                      >
                        <li className="skills-badge">
                          {roleLabel(message.role)}
                        </li>
                        {message.truncated ? (
                          <li className="skills-badge is-danger">
                            Truncated
                          </li>
                        ) : null}
                        {message.redactionCount > 0 ? (
                          <li className="skills-badge">
                            {redactionLabel(message.redactionCount)}
                          </li>
                        ) : null}
                      </ul>
                    </div>
                    <pre className="session-history-message">
                      {message.content}
                    </pre>
                    {message.truncated ? (
                      <p className="ai-muted">
                        This message was redacted and then truncated by the
                        recall boundary; the stored message is longer.
                      </p>
                    ) : null}
                  </article>
                ))}
              </div>
            )}
            <div className="ai-row">
              {read.offset > 0 ? (
                <button
                  type="button"
                  className="ai-small-button"
                  onClick={() =>
                    void loadReadPage(
                      read.sessionId,
                      Math.max(0, read.offset - read.limit),
                    )
                  }
                >
                  Previous messages
                </button>
              ) : null}
              {read.hasMore ? (
                <button
                  type="button"
                  className="ai-small-button"
                  onClick={() =>
                    void loadReadPage(
                      read.sessionId,
                      read.offset + read.messages.length,
                    )
                  }
                >
                  Next messages
                </button>
              ) : null}
            </div>
          </section>
        ) : null}
        {searchResponse ? (
          <>
            <p className="ai-muted">
              {searchResponse.hits.length} hit
              {searchResponse.hits.length === 1 ? '' : 's'} ·{' '}
              {redactionLabel(searchResponse.redactionCount)} across titles and
              snippets.
            </p>
            {searchResponse.hits.length === 0 ? (
              <p className="ai-muted skills-empty">
                No retained user or assistant messages match this search
                {projectFilterValue ? ' in the selected project' : ''}.
              </p>
            ) : (
              <div className="skills-candidates" aria-busy={searchLoading}>
                {searchResponse.hits.map((hit, index) => {
                  const reason = openDisabledReason(hit, onOpenSession)
                  const reasonId = `${openReasonBaseId}-${index}`
                  return (
                    <article
                      key={`${hit.messageId}-${index}`}
                      className="skills-candidate"
                      aria-label={`${hit.sessionTitle} in ${hit.projectLabel}`}
                    >
                      <div className="skills-candidate-head">
                        <h4>{hit.sessionTitle}</h4>
                        <ul
                          className="skills-badges"
                          aria-label="History hit status"
                        >
                          <li className="skills-badge">
                            {roleLabel(hit.role)}
                          </li>
                          <li className="skills-badge">{hit.projectLabel}</li>
                          {hit.redactionCount > 0 ? (
                            <li className="skills-badge">
                              {redactionLabel(hit.redactionCount)}
                            </li>
                          ) : null}
                          {!hit.projectAvailable ? (
                            <li className="skills-badge is-danger">
                              Project unavailable
                            </li>
                          ) : null}
                        </ul>
                      </div>
                      <p className="session-history-snippet">{hit.snippet}</p>
                      <dl className="skills-meta">
                        <div>
                          <dt>Project</dt>
                          <dd>
                            {hit.projectLabel}
                            {hit.projectRoot ? (
                              <>
                                {' '}
                                · <code>{hit.projectRoot}</code>
                              </>
                            ) : null}
                          </dd>
                        </div>
                        <div>
                          <dt>Project available</dt>
                          <dd>{hit.projectAvailable ? 'Yes' : 'No'}</dd>
                        </div>
                        <div>
                          <dt>Session</dt>
                          <dd>
                            <code>{hit.sessionId}</code>
                          </dd>
                        </div>
                        <div>
                          <dt>Role</dt>
                          <dd>{roleLabel(hit.role)}</dd>
                        </div>
                        <div>
                          <dt>Date</dt>
                          <dd>{formatTimestamp(hit.createdAtMs)}</dd>
                        </div>
                        <div>
                          <dt>Redactions (title and message)</dt>
                          <dd>{hit.redactionCount}</dd>
                        </div>
                      </dl>
                      <div className="ai-row skills-actions">
                        <button
                          type="button"
                          className="ai-small-button"
                          onClick={(event) =>
                            void openRead(hit, event.currentTarget)
                          }
                        >
                          Read messages
                        </button>
                        <button
                          type="button"
                          className="ai-primary-button"
                          disabled={reason !== null}
                          aria-describedby={reason ? reasonId : undefined}
                          onClick={() => {
                            if (reason) return
                            onOpenSession?.(
                              hit.sessionId,
                              hit.projectRoot ?? null,
                            )
                          }}
                        >
                          Open session
                        </button>
                      </div>
                      {reason ? (
                        <p id={reasonId} className="ai-muted">
                          {reason}
                        </p>
                      ) : null}
                    </article>
                  )
                })}
              </div>
            )}
          </>
        ) : !searchLoading ? (
          <p className="ai-muted skills-empty">
            Enter a query to search retained sessions across projects. User
            History is not gated by the agent cross-project recall setting.
          </p>
        ) : null}
      </section>
    </div>
  )
}
