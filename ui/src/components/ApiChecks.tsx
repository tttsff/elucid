import { CheckCircle2, Plus, X, XCircle } from 'lucide-react'
import type { ApiCheck, ApiCheckOperator, ApiCheckResult, ApiCheckTarget } from '../types'
import { Button } from './ui/button'

const TARGETS: { value: ApiCheckTarget; label: string }[] = [
  { value: 'status', label: 'Status' },
  { value: 'header', label: 'Header' },
  { value: 'body', label: 'Body field' },
  { value: 'responseTime', label: 'Response time' },
]

const OPERATORS: Record<ApiCheckTarget, { value: ApiCheckOperator; label: string }[]> = {
  status: [
    { value: 'equals', label: 'is' },
    { value: 'notEquals', label: 'is not' },
    { value: 'lessThan', label: 'is less than' },
    { value: 'greaterThan', label: 'is greater than' },
  ],
  header: [
    { value: 'equals', label: 'is' },
    { value: 'notEquals', label: 'is not' },
    { value: 'contains', label: 'contains' },
    { value: 'notContains', label: 'does not contain' },
    { value: 'exists', label: 'exists' },
    { value: 'notExists', label: 'does not exist' },
  ],
  body: [
    { value: 'equals', label: 'is' },
    { value: 'notEquals', label: 'is not' },
    { value: 'contains', label: 'contains' },
    { value: 'notContains', label: 'does not contain' },
    { value: 'exists', label: 'exists' },
    { value: 'notExists', label: 'does not exist' },
    { value: 'lessThan', label: 'is less than' },
    { value: 'greaterThan', label: 'is greater than' },
  ],
  responseTime: [
    { value: 'lessThan', label: 'is less than' },
    { value: 'greaterThan', label: 'is greater than' },
  ],
}

function operatorNeedsValue(operator: ApiCheckOperator): boolean {
  return operator !== 'exists' && operator !== 'notExists'
}

function newCheck(id: string): ApiCheck {
  return { id, target: 'status', property: '', operator: 'equals', expected: '200' }
}

/** Switch target or operator and keep the rest of the check meaningful. */
function adjustCheck(check: ApiCheck, patch: Partial<ApiCheck>): ApiCheck {
  const next = { ...check, ...patch }
  const operators = OPERATORS[next.target]
  if (!operators.some((operator) => operator.value === next.operator)) {
    next.operator = operators[0].value
  }
  if (next.target !== 'header' && next.target !== 'body') next.property = ''
  if (!operatorNeedsValue(next.operator)) next.expected = ''
  if (patch.target === 'responseTime' && !next.expected) next.expected = '1000'
  if (patch.target === 'status' && !next.expected) next.expected = '200'
  return next
}

export type ApiChecksEditorProps = {
  checks: ApiCheck[]
  disabled: boolean
  newId: () => string
  onChange: (checks: ApiCheck[]) => void
}

export function ApiChecksEditor({ checks, disabled, newId, onChange }: ApiChecksEditorProps) {
  function update(id: string, patch: Partial<ApiCheck>) {
    onChange(checks.map((check) => (check.id === id ? adjustCheck(check, patch) : check)))
  }

  return (
    <div className="api-checks-panel">
      <p className="api-muted api-checks-note">
        Checks run after every send and during a collection run. Body fields use paths such as{' '}
        <code>data.items[0].name</code>; leave the path empty to check the whole body. Values may
        use <code>{'{{variables}}'}</code>.
      </p>
      {checks.length === 0 ? (
        <p className="api-muted">No checks yet.</p>
      ) : (
        <div className="api-check-list">
          {checks.map((check, index) => {
            const number = index + 1
            return (
              <div key={check.id} className="api-check-row">
                <select
                  className="api-input"
                  aria-label={`Check ${number} target`}
                  value={check.target}
                  disabled={disabled}
                  onChange={(event) =>
                    update(check.id, { target: event.target.value as ApiCheckTarget })
                  }
                >
                  {TARGETS.map((target) => (
                    <option key={target.value} value={target.value}>
                      {target.label}
                    </option>
                  ))}
                </select>
                {check.target === 'header' || check.target === 'body' ? (
                  <input
                    className="api-input api-check-property"
                    aria-label={`Check ${number} ${check.target === 'header' ? 'header name' : 'field path'}`}
                    placeholder={check.target === 'header' ? 'Content-Type' : 'data.items[0].id'}
                    value={check.property}
                    disabled={disabled}
                    onChange={(event) => update(check.id, { property: event.target.value })}
                  />
                ) : null}
                <select
                  className="api-input"
                  aria-label={`Check ${number} comparison`}
                  value={check.operator}
                  disabled={disabled}
                  onChange={(event) =>
                    update(check.id, { operator: event.target.value as ApiCheckOperator })
                  }
                >
                  {OPERATORS[check.target].map((operator) => (
                    <option key={operator.value} value={operator.value}>
                      {operator.label}
                    </option>
                  ))}
                </select>
                {operatorNeedsValue(check.operator) ? (
                  <input
                    className="api-input api-check-expected"
                    aria-label={`Check ${number} value`}
                    placeholder={
                      check.target === 'status'
                        ? '200 or 2xx'
                        : check.target === 'responseTime'
                          ? 'milliseconds'
                          : 'expected value'
                    }
                    value={check.expected}
                    disabled={disabled}
                    onChange={(event) => update(check.id, { expected: event.target.value })}
                  />
                ) : null}
                <button
                  type="button"
                  className="api-icon-button"
                  onClick={() => onChange(checks.filter((item) => item.id !== check.id))}
                  disabled={disabled}
                  aria-label={`Remove check ${number}`}
                >
                  <X size={14} aria-hidden="true" />
                </button>
              </div>
            )
          })}
        </div>
      )}
      <Button
        variant="ghost"
        size="sm"
        disabled={disabled}
        onClick={() => onChange([...checks, newCheck(newId())])}
      >
        <Plus size={14} aria-hidden="true" />
        Add check
      </Button>
    </div>
  )
}

export function ApiCheckResults({ results }: { results: ApiCheckResult[] }) {
  if (results.length === 0) return null
  const failed = results.filter((result) => !result.passed).length
  return (
    <div className="api-check-results" role="group" aria-label="Check results">
      <p className={`api-check-summary${failed > 0 ? ' is-failed' : ' is-passed'}`}>
        {failed === 0
          ? `All ${results.length} check${results.length === 1 ? '' : 's'} passed`
          : `${failed} of ${results.length} checks failed`}
      </p>
      <ul className="api-check-result-list">
        {results.map((result) => (
          <li key={result.id} className={result.passed ? 'is-passed' : 'is-failed'}>
            {result.passed ? (
              <CheckCircle2 size={14} aria-hidden="true" />
            ) : (
              <XCircle size={14} aria-hidden="true" />
            )}
            <span className="api-visually-hidden">{result.passed ? 'Passed:' : 'Failed:'}</span>
            <span>{result.label}</span>
            {!result.passed && result.actual !== null ? (
              <code title={result.actual}>got {result.actual}</code>
            ) : null}
            {!result.passed && result.message ? <span className="api-muted">{result.message}</span> : null}
          </li>
        ))}
      </ul>
    </div>
  )
}
