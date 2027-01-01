import { TriangleAlert } from 'lucide-react'
import { useEffect, useState } from 'react'
import { getRepeatedQueries } from '../api'
import type { RepeatedQuery, Story } from '../types'
import { readHiddenQueries, writeHiddenQueries } from './hiddenQueryWarnings'
import { formatDuration } from './storyLabels'
import './story-checks.css'

export type StoryQueryWarningsProps = {
  story: Story
  projectRoot: string | null
  onSelectStep: (stepId: string) => void
}

export function StoryQueryWarnings({
  story,
  projectRoot,
  onSelectStep,
}: StoryQueryWarningsProps) {
  const actionId = story.action.id
  const [checked, setChecked] = useState<{ actionId: string; queries: RepeatedQuery[] } | null>(
    null,
  )
  const [hidden, setHidden] = useState(() => readHiddenQueries(projectRoot))
  const mayRepeat = story.steps.filter(({ step }) => step.kind === 'db_query').length > 1

  useEffect(() => {
    if (!mayRepeat) return
    let active = true
    void getRepeatedQueries(actionId)
      .then((queries) => {
        if (active) setChecked({ actionId, queries })
      })
      // The Story itself is still complete and readable without this hint.
      .catch(() => undefined)
    return () => {
      active = false
    }
  }, [actionId, mayRepeat, story])

  const queries = mayRepeat && checked?.actionId === actionId ? checked.queries : []
  const visible = queries.filter((query) => !hidden.includes(query.id))
  const hiddenCount = queries.length - visible.length

  function update(next: string[]) {
    setHidden(next)
    writeHiddenQueries(projectRoot, next)
  }

  if (queries.length === 0) return null
  return (
    <div className="query-warnings" role="group" aria-label="Repeated queries">
      {visible.map((query) => (
        <div key={query.id} className="query-warning">
          <div className="query-warning-head">
            <TriangleAlert size={13} aria-hidden="true" />
            <strong>Same query ran {query.count} times</strong>
            <span>{formatDuration(query.totalDurationMs)} total</span>
            <button
              type="button"
              className="ai-inline-button"
              title="Hide this query in all Stories for this project"
              aria-label={`Hide warning for ${query.statement}`}
              onClick={() => update([...hidden, query.id])}
            >
              Hide
            </button>
          </div>
          <code className="query-warning-sql">{query.statement}</code>
          <p>If it runs in a loop, one query for all rows is often faster.</p>
          <div className="query-warning-lines">
            {query.locations.map((location) => (
              <button
                key={location.stepId}
                type="button"
                className="story-check-link"
                onClick={() => onSelectStep(location.stepId)}
              >
                {location.source
                  ? `${location.source.path}:${location.source.startLine}`
                  : 'Show first query'}
                {query.locations.length > 1 ? ` ×${location.count}` : ''}
              </button>
            ))}
          </div>
        </div>
      ))}
      {hiddenCount > 0 ? (
        <p className="query-warnings-hidden">
          {hiddenCount} repeated-query {hiddenCount === 1 ? 'warning' : 'warnings'} hidden
          <button
            type="button"
            className="story-check-link"
            onClick={() =>
              update(hidden.filter((id) => !queries.some((query) => query.id === id)))
            }
          >
            Show
          </button>
        </p>
      ) : null}
    </div>
  )
}
