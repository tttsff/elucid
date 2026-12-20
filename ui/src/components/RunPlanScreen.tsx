import { useState } from 'react'
import { formatArgs, parseArgs } from '../args'
import { Check, Play, Save, Square } from 'lucide-react'
import type {
  PortSpec,
  PrepStep,
  PreviewSpec,
  ReadinessCheck,
  RunNode,
  RunPlan,
  RunPlanView,
  SessionInfo,
} from '../types'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'

export type RunPlanScreenProps = {
  view: RunPlanView | null
  session: SessionInfo | null
  busy: boolean
  stopDisabled?: boolean
  error: string | null
  onSave: (plan: RunPlan) => Promise<RunPlanView>
  onConfirm: () => Promise<RunPlanView>
  onStart: () => Promise<void>
  onStop: () => Promise<void>
}

function clonePlan(plan: RunPlan): RunPlan {
  return JSON.parse(JSON.stringify(plan)) as RunPlan
}

function envToText(env: Record<string, string>): string {
  return Object.entries(env)
    .map(([key, value]) => `${key}=${value}`)
    .join('\n')
}

function textToEnv(value: string): Record<string, string> {
  const env: Record<string, string> = {}
  for (const line of value.split('\n')) {
    const index = line.indexOf('=')
    if (index <= 0) continue
    const key = line.slice(0, index).trim()
    if (!key) continue
    env[key] = line.slice(index + 1)
  }
  return env
}

function readinessLabel(check: ReadinessCheck): string {
  switch (check.kind) {
    case 'tcp':
      return `TCP ${check.port} / ${check.timeoutMs} ms`
    case 'http':
      return `HTTP ${check.port}${check.path} / ${check.timeoutMs} ms`
    case 'log':
      return `Log "${check.pattern}" / ${check.timeoutMs} ms`
    case 'process':
      return `Process / ${check.timeoutMs} ms`
  }
}

function ArgsInput({
  id,
  args,
  onChange,
}: {
  id: string
  args: string[]
  onChange: (args: string[]) => void
}) {
  // Uncontrolled on purpose: keeping the user's raw quoting while they type
  // avoids rewriting unfinished quotes between keystrokes. The screen itself
  // remounts when the saved/detected plan changes, which resets the display
  // from the formatted argument values.
  return (
    <Input
      id={id}
      defaultValue={formatArgs(args)}
      onChange={(event) => onChange(parseArgs(event.target.value))}
      autoComplete="off"
      spellCheck={false}
    />
  )
}

function commandText(node: RunNode): string {
  return formatArgs([node.command.program, ...node.command.args])
}

function sourceLabel(plan: RunPlan): string {
  return plan.source.replaceAll('_', ' ')
}

export function RunPlanScreen({
  view,
  session,
  busy,
  stopDisabled = false,
  error,
  onSave,
  onConfirm,
  onStart,
  onStop,
}: RunPlanScreenProps) {
  const [draft, setDraft] = useState<RunPlan | null>(() =>
    view?.saved ? clonePlan(view.saved) : null,
  )
  const [dirty, setDirty] = useState(false)
  const [confirmed, setConfirmed] = useState(
    view?.saved ? !view.confirmationRequired : false,
  )
  const [localError, setLocalError] = useState<string | null>(null)

  const saved = view?.saved ?? null
  const candidates = view?.detected?.candidates ?? []
  const canConfirm = saved !== null && !busy && !dirty && !confirmed
  const canStart =
    saved !== null &&
    confirmed &&
    !dirty &&
    session === null &&
    !busy

  function updateDraft(update: (plan: RunPlan) => void) {
    if (!draft) return
    const next = clonePlan(draft)
    update(next)
    setDraft(next)
    setDirty(true)
    setLocalError(null)
  }

  function updateNode(index: number, update: (node: RunNode) => void) {
    updateDraft((plan) => {
      const node = plan.nodes[index]
      if (node) update(node)
    })
  }

  function updatePrep(index: number, update: (prep: PrepStep) => void) {
    updateDraft((plan) => {
      const prep = plan.prep[index]
      if (prep) update(prep)
    })
  }

  function updatePort(index: number, portIndex: number, update: (port: PortSpec) => void) {
    updateNode(index, (node) => {
      const port = node.ports[portIndex]
      if (port) update(port)
    })
  }

  async function save(plan: RunPlan) {
    setLocalError(null)
    try {
      const next = await onSave(plan)
      setDirty(false)
      setConfirmed(!next.confirmationRequired)
    } catch (saveError) {
      setLocalError(saveError instanceof Error ? saveError.message : String(saveError))
    }
  }

  async function confirm() {
    setLocalError(null)
    try {
      const next = await onConfirm()
      setConfirmed(!next.confirmationRequired)
    } catch (confirmError) {
      setLocalError(confirmError instanceof Error ? confirmError.message : String(confirmError))
    }
  }

  async function start() {
    setLocalError(null)
    try {
      await onStart()
    } catch (startError) {
      setLocalError(startError instanceof Error ? startError.message : String(startError))
    }
  }

  async function stop() {
    setLocalError(null)
    try {
      await onStop()
    } catch (stopError) {
      setLocalError(stopError instanceof Error ? stopError.message : String(stopError))
    }
  }

  return (
    <section className="plan-screen" aria-label="Run plan">
      <header className="section-head">
        <p className="section-kicker">Execution</p>
        <h2 className="section-title">Run plan</h2>
      </header>

      {!view ? (
        <p className="plan-empty">Open a project to inspect its run plans.</p>
      ) : (
        <>
          {view.changed ? (
            <div className="plan-changed" role="status">
              <p>
                Detection changed since this plan was saved. Saved edits are kept, but
                Start requires a new confirmation.
              </p>
              {saved?.detectedFingerprint && view.detected ? (
                <p className="plan-fingerprint">
                  Detection {saved.detectedFingerprint.slice(0, 8)} →{' '}
                  {view.detected.fingerprint.slice(0, 8)}
                </p>
              ) : null}
              {view.diff.length > 0 ? (
                <ul className="plan-diff">
                  {view.diff.map((entry, index) => (
                    <li key={`${entry.field}-${index}`}>
                      <strong>{entry.field}</strong>
                      <span>saved: {entry.saved ?? 'none'}</span>
                      <span>detected: {entry.detected ?? 'none'}</span>
                    </li>
                  ))}
                </ul>
              ) : (
                <p>No executable command or evidence differs; detection inputs changed.</p>
              )}
            </div>
          ) : null}
          {view.detected?.warnings.length ? (
            <ul className="plan-warnings" aria-label="Detection warnings">
              {view.detected.warnings.map((warning, index) => (
                <li key={`${warning}-${index}`}>{warning}</li>
              ))}
            </ul>
          ) : null}

          {!saved ? (
            <div className="plan-detected">
              <p className="plan-note">
                {candidates.length > 0
                  ? 'Review a detected plan and its evidence before anything runs.'
                  : 'No runnable commands detected. Use the manual command form below.'}
              </p>
              {candidates.map((candidate, index) => (
                <article key={`${candidate.title}-${index}`} className="plan-candidate">
                  <h3>{candidate.title}</h3>
                  <p className="plan-candidate-source">{sourceLabel(candidate)}</p>
                  <ul className="plan-candidate-commands">
                    {candidate.nodes.map((node) => (
                      <li key={node.id}>
                        <code>{commandText(node)}</code>
                        {node.ports.length > 0
                          ? ` · ${node.ports.map((port) => `${port.name}:${port.preferred}`).join(' ')}`
                          : ''}
                      </li>
                    ))}
                  </ul>
                  <EvidenceList nodes={candidate.nodes} />
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    disabled={busy}
                    onClick={() => void save(candidate)}
                  >
                    <Check aria-hidden="true" />
                    Use this plan
                  </Button>
                </article>
              ))}
            </div>
          ) : (
            <div className="plan-saved">
              <div className="plan-saved-head">
                <div>
                  <p className="plan-source">
                    Saved · {sourceLabel(saved)} · {saved.nodes.length} node
                    {saved.nodes.length === 1 ? '' : 's'}
                  </p>
                  <p
                    className={`plan-confirmation${confirmed ? '' : ' is-required'}`}
                  >
                    {confirmed
                      ? 'Plan confirmed'
                      : 'Confirmation required before starting'}
                  </p>
                </div>
                <span className="plan-fingerprint" title={saved.confirmedFingerprint ?? undefined}>
                  {saved.confirmedFingerprint ? 'confirm ' : 'fingerprint '}
                  {(saved.confirmedFingerprint ?? saved.detectedFingerprint ?? '—').slice(0, 8)}
                </span>
              </div>

              {draft ? (
                <form
                  className="plan-editor"
                  onSubmit={(event) => {
                    event.preventDefault()
                    void save(draft)
                  }}
                >
                  <label className="form-label" htmlFor="plan-title">
                    Plan title
                  </label>
                  <Input
                    id="plan-title"
                    value={draft.title}
                    onChange={(event) =>
                      updateDraft((plan) => {
                        plan.title = event.target.value
                      })
                    }
                    autoComplete="off"
                    spellCheck={false}
                  />

                  {draft.nodes.map((node, index) => (
                    <fieldset key={node.id} className="plan-node">
                      <legend>
                        {node.label} <span>{node.kind}</span>
                      </legend>
                      <label className="form-label" htmlFor={`node-label-${node.id}`}>
                        Label
                      </label>
                      <Input
                        id={`node-label-${node.id}`}
                        value={node.label}
                        onChange={(event) =>
                          updateNode(index, (current) => {
                            current.label = event.target.value
                          })
                        }
                      />
                      <div className="plan-row">
                        <div>
                          <label className="form-label" htmlFor={`node-program-${node.id}`}>
                            Program
                          </label>
                          <Input
                            id={`node-program-${node.id}`}
                            value={node.command.program}
                            onChange={(event) =>
                              updateNode(index, (current) => {
                                current.command.program = event.target.value
                              })
                            }
                            autoComplete="off"
                            spellCheck={false}
                          />
                        </div>
                        <div>
                          <label className="form-label" htmlFor={`node-args-${node.id}`}>
                            Arguments
                          </label>
                          <ArgsInput
                            id={`node-args-${node.id}`}
                            args={node.command.args}
                            onChange={(nextArgs) =>
                              updateNode(index, (current) => {
                                current.command.args = nextArgs
                              })
                            }
                          />
                        </div>
                      </div>
                      <label className="form-label" htmlFor={`node-cwd-${node.id}`}>
                        Working directory
                      </label>
                      <Input
                        id={`node-cwd-${node.id}`}
                        value={node.cwd}
                        onChange={(event) =>
                          updateNode(index, (current) => {
                            current.cwd = event.target.value
                          })
                        }
                      />
                      <label className="form-label" htmlFor={`node-env-${node.id}`}>
                        Environment (KEY=VALUE per line)
                      </label>
                      <textarea
                        id={`node-env-${node.id}`}
                        className="plan-textarea"
                        value={envToText(node.env)}
                        onChange={(event) =>
                          updateNode(index, (current) => {
                            current.env = textToEnv(event.target.value)
                          })
                        }
                        rows={2}
                      />
                      <div className="plan-ports">
                        <span className="form-label">Ports</span>
                        {node.ports.length === 0 ? <span className="plan-note">none</span> : null}
                        {node.ports.map((port, portIndex) => (
                          <div key={port.name} className="plan-port-row">
                            <span>{port.name}</span>
                            <label className="visually-hidden" htmlFor={`port-${node.id}-${port.name}`}>
                              Preferred port for {port.name}
                            </label>
                            <Input
                              id={`port-${node.id}-${port.name}`}
                              type="number"
                              value={port.preferred}
                              onChange={(event) =>
                                updatePort(index, portIndex, (current) => {
                                  current.preferred = Number(event.target.value) || 0
                                })
                              }
                            />
                            <Input
                              aria-label={`Port environment variable for ${port.name}`}
                              value={port.env}
                              onChange={(event) =>
                                updatePort(index, portIndex, (current) => {
                                  current.env = event.target.value
                                })
                              }
                              placeholder="PORT"
                            />
                          </div>
                        ))}
                      </div>
                      <div className="plan-dependencies">
                        <span className="form-label">Depends on</span>
                        {draft.nodes
                          .filter((candidate) => candidate.id !== node.id)
                          .map((candidate) => (
                            <label key={candidate.id} className="plan-check">
                              <input
                                type="checkbox"
                                checked={node.dependsOn.includes(candidate.id)}
                                onChange={(event) =>
                                  updateNode(index, (current) => {
                                    current.dependsOn = event.target.checked
                                      ? [...current.dependsOn, candidate.id]
                                      : current.dependsOn.filter(
                                          (dependency) => dependency !== candidate.id,
                                        )
                                  })
                                }
                              />
                              {candidate.id}
                            </label>
                          ))}
                      </div>
                      <ul className="plan-readiness">
                        {node.readiness.map((check, index) => (
                          <li key={`${index}-${readinessLabel(check)}`}>{readinessLabel(check)}</li>
                        ))}
                      </ul>
                      <EvidenceList nodes={[node]} />
                    </fieldset>
                  ))}

                  {draft.prep.map((prep, index) => (
                    <fieldset key={`${prep.label}-${index}`} className="plan-node">
                      <legend>Prep · {prep.label}</legend>
                      <label className="form-label" htmlFor={`prep-label-${index}`}>
                        Label
                      </label>
                      <Input
                        id={`prep-label-${index}`}
                        value={prep.label}
                        onChange={(event) =>
                          updatePrep(index, (current) => {
                            current.label = event.target.value
                          })
                        }
                      />
                      <div className="plan-row">
                        <div>
                          <label className="form-label" htmlFor={`prep-program-${index}`}>
                            Program
                          </label>
                          <Input
                            id={`prep-program-${index}`}
                            value={prep.command.program}
                            onChange={(event) =>
                              updatePrep(index, (current) => {
                                current.command.program = event.target.value
                              })
                            }
                          />
                        </div>
                        <div>
                          <label className="form-label" htmlFor={`prep-args-${index}`}>
                            Arguments
                          </label>
                          <ArgsInput
                            id={`prep-args-${index}`}
                            args={prep.command.args}
                            onChange={(nextArgs) =>
                              updatePrep(index, (current) => {
                                current.command.args = nextArgs
                              })
                            }
                          />
                        </div>
                      </div>
                      <label className="form-label" htmlFor={`prep-cwd-${index}`}>
                        Working directory
                      </label>
                      <Input
                        id={`prep-cwd-${index}`}
                        value={prep.cwd}
                        onChange={(event) =>
                          updatePrep(index, (current) => {
                            current.cwd = event.target.value
                          })
                        }
                      />
                      <label className="form-label" htmlFor={`prep-env-${index}`}>
                        Environment (KEY=VALUE per line)
                      </label>
                      <textarea
                        id={`prep-env-${index}`}
                        className="plan-textarea"
                        value={envToText(prep.env)}
                        onChange={(event) =>
                          updatePrep(index, (current) => {
                            current.env = textToEnv(event.target.value)
                          })
                        }
                        rows={2}
                      />
                    </fieldset>
                  ))}

                  {draft.preview ? (
                    <PreviewTarget preview={draft.preview} />
                  ) : (
                    <p className="plan-note">No preview target; the App pane uses the terminal.</p>
                  )}

                  <div className="plan-actions">
                    <Button
                      type="submit"
                      variant="secondary"
                      size="sm"
                      disabled={busy || !dirty}
                    >
                      <Save aria-hidden="true" />
                      Save plan
                    </Button>
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      disabled={!canConfirm}
                      onClick={() => void confirm()}
                    >
                      <Check aria-hidden="true" />
                      Confirm
                    </Button>
                    <Button
                      type="button"
                      size="sm"
                      className="plan-start"
                      disabled={!canStart}
                      onClick={() => void start()}
                    >
                      <Play aria-hidden="true" />
                      Start plan
                    </Button>
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      disabled={stopDisabled || session === null}
                      onClick={() => void stop()}
                    >
                      <Square aria-hidden="true" />
                      Stop
                    </Button>
                  </div>
                  {dirty ? (
                    <p className="plan-dirty" role="status">
                      Unsaved edits. Save and confirm before starting.
                    </p>
                  ) : null}
                </form>
              ) : null}
            </div>
          )}

          {saved && candidates.length > 0 ? (
            <details className="plan-candidates">
              <summary>Detected candidates ({candidates.length})</summary>
              {candidates.map((candidate, index) => (
                <article key={`${candidate.title}-${index}`} className="plan-candidate">
                  <h3>{candidate.title}</h3>
                  <p className="plan-candidate-source">{sourceLabel(candidate)}</p>
                  <ul className="plan-candidate-commands">
                    {candidate.nodes.map((node) => (
                      <li key={node.id}>
                        <code>{commandText(node)}</code>
                      </li>
                    ))}
                  </ul>
                  <EvidenceList nodes={candidate.nodes} />
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    disabled={busy}
                    onClick={() => void save(candidate)}
                  >
                    <Check aria-hidden="true" />
                    Use this plan
                  </Button>
                </article>
              ))}
            </details>
          ) : null}
        </>
      )}

      {error || localError ? (
        <p className="form-error" role="alert">
          {localError ?? error}
        </p>
      ) : null}
    </section>
  )
}

function EvidenceList({ nodes }: { nodes: RunNode[] }) {
  const evidence = nodes.flatMap((node) =>
    node.evidence.map((entry) => ({ ...entry, node: node.id })),
  )
  if (evidence.length === 0) {
    return <p className="plan-note">No file evidence.</p>
  }
  return (
    <ul className="plan-evidence">
      {evidence.map((entry, index) => (
        <li key={`${entry.node}-${entry.path}-${entry.line ?? 0}-${index}`}>
          <code>
            {entry.path}
            {entry.line !== null ? `:${entry.line}` : ''}
          </code>{' '}
          {entry.summary}
        </li>
      ))}
    </ul>
  )
}

function PreviewTarget({ preview }: { preview: PreviewSpec }) {
  return (
    <p className="plan-preview">
      Preview: <code>{preview.nodeId}</code> · port <code>{preview.port}</code> ·{' '}
      <code>{preview.path}</code>
    </p>
  )
}
