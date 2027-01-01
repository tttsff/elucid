import { FileInput, LoaderCircle, Terminal } from 'lucide-react'
import { useState } from 'react'
import { importApiCurl, importApiPostman } from '../api'
import { errorMessage } from '../apiFormat'
import type { ApiRequestImport } from '../types'
import { Button } from './ui/button'

export type ApiImportPanelProps = {
  /** Called with the parsed import; resolves once it is merged into the workspace. */
  onImported: (imported: ApiRequestImport, source: string) => void
  onOpenClient: () => void
  onError: (message: string | null) => void
}

export function ApiImportReportView({
  imported,
  onOpenClient,
}: {
  imported: ApiRequestImport
  onOpenClient: () => void
}) {
  const { report } = imported
  return (
    <div className="api-import-report" role="status">
      <div className="api-import-report-head">
        <strong>
          Imported {report.requestCount} request{report.requestCount === 1 ? '' : 's'} into{' '}
          {imported.collectionName}
        </strong>
        {report.requestCount > 0 ? (
          <Button variant="ghost" size="xs" onClick={onOpenClient}>
            Open Client
          </Button>
        ) : null}
      </div>
      {report.secrets.length > 0 ? (
        <p>
          Credentials were moved to the OS keychain as{' '}
          {report.secrets.map((name, index) => (
            <span key={name}>
              {index > 0 ? ', ' : ''}
              <code>{name}</code>
            </span>
          ))}
          . They are not saved in the project.
        </p>
      ) : null}
      {report.warnings.length > 0 ? (
        <ul className="api-warning-list">
          {report.warnings.map((item) => (
            <li key={item}>{item}</li>
          ))}
        </ul>
      ) : null}
      {report.skipped.length > 0 ? (
        <>
          <p>Not imported:</p>
          <ul className="api-warning-list">
            {report.skipped.map((item) => (
              <li key={item}>{item}</li>
            ))}
          </ul>
        </>
      ) : null}
    </div>
  )
}

export function ApiImportPanel({ onImported, onOpenClient, onError }: ApiImportPanelProps) {
  const [command, setCommand] = useState('')
  const [path, setPath] = useState('')
  const [busy, setBusy] = useState<'curl' | 'postman' | null>(null)
  const [result, setResult] = useState<ApiRequestImport | null>(null)

  async function run(kind: 'curl' | 'postman') {
    setBusy(kind)
    onError(null)
    setResult(null)
    try {
      const imported =
        kind === 'curl' ? await importApiCurl(command) : await importApiPostman(path.trim())
      setResult(imported)
      onImported(imported, kind === 'curl' ? 'cURL' : path.trim())
      if (kind === 'curl' && imported.requests.length > 0) setCommand('')
    } catch (reason) {
      onError(
        errorMessage(
          reason,
          kind === 'curl'
            ? 'The cURL command could not be imported.'
            : 'The Postman collection could not be imported.',
        ),
      )
    } finally {
      setBusy(null)
    }
  }

  return (
    <div className="api-import-panel">
      <div className="api-view-intro">
        <div>
          <p className="api-view-kicker">Import</p>
          <h3>Bring requests from cURL or Postman</h3>
          <p className="api-muted">
            Elucid reads the command or the collection file; it never runs the command in a shell
            and never runs Postman scripts. Credentials become secret variables in the OS keychain.
          </p>
        </div>
      </div>

      <section className="api-import-section" aria-labelledby="api-import-curl-title">
        <h4 id="api-import-curl-title">
          <Terminal size={14} aria-hidden="true" /> cURL command
        </h4>
        <textarea
          className="api-body-input api-import-command"
          aria-label="cURL command"
          spellCheck={false}
          placeholder={"curl -X POST https://api.example.com/items \\\n  -H 'Content-Type: application/json' \\\n  -d '{\"name\":\"Ada\"}'"}
          value={command}
          onChange={(event) => setCommand(event.target.value)}
        />
        <div>
          <Button
            size="sm"
            onClick={() => void run('curl')}
            disabled={busy !== null || !command.trim()}
          >
            {busy === 'curl' ? (
              <LoaderCircle className="spin" size={14} aria-hidden="true" />
            ) : (
              <Terminal size={14} aria-hidden="true" />
            )}
            {busy === 'curl' ? 'Importing…' : 'Import command'}
          </Button>
        </div>
      </section>

      <section className="api-import-section" aria-labelledby="api-import-postman-title">
        <h4 id="api-import-postman-title">
          <FileInput size={14} aria-hidden="true" /> Postman collection
        </h4>
        <p className="api-muted">
          Project-relative path to a collection exported as v2.0 or v2.1 JSON. Folders become part
          of the request names.
        </p>
        <div className="api-docs-load-row">
          <label className="api-field api-field-grow">
            <span>Collection path</span>
            <input
              className="api-input"
              placeholder="postman/orders.postman_collection.json"
              value={path}
              onChange={(event) => setPath(event.target.value)}
            />
          </label>
          <Button
            size="sm"
            onClick={() => void run('postman')}
            disabled={busy !== null || !path.trim()}
          >
            {busy === 'postman' ? (
              <LoaderCircle className="spin" size={14} aria-hidden="true" />
            ) : (
              <FileInput size={14} aria-hidden="true" />
            )}
            {busy === 'postman' ? 'Importing…' : 'Import collection'}
          </Button>
        </div>
      </section>

      {result ? <ApiImportReportView imported={result} onOpenClient={onOpenClient} /> : null}
    </div>
  )
}
