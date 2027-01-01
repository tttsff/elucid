import { fireEvent, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { readPayload } from '../api'
import { StoryPane } from './StoryPane'
import type { Action, SourceRef, Step, Story, StoryStep } from '../types'

vi.mock('../api', () => ({
  readPayload: vi.fn(),
  getStoryExport: vi.fn(),
  setStoryExport: vi.fn(),
  rotateStoryExportKey: vi.fn(),
}))
const mockReadPayload = vi.mocked(readPayload)

function ref(
  fields: Pick<SourceRef, 'path' | 'startLine' | 'resolution'> &
    Partial<SourceRef>,
): SourceRef {
  return {
    startColumn: 1,
    endLine: null,
    endColumn: null,
    symbol: null,
    language: null,
    resolvedBy: null,
    fileHash: null,
    ...fields,
  }
}

function step(fields: Partial<Step> & Pick<Step, 'id' | 'kind' | 'stage' | 'name'>): Step {
  return {
    traceId: 'trace-click',
    actionId: 'action-1',
    parentId: null,
    service: null,
    status: 'ok',
    error: null,
    startedAtMs: 1000,
    durationMs: 5,
    attributes: {},
    source: null,
    sourceResolution: 'unknown',
    callSite: null,
    frames: [],
    ...fields,
  }
}

const action: Action = {
  id: 'action-1',
  sessionId: 'session-1',
  kind: 'ui',
  label: 'Click "Load order"',
  trigger: 'Load order',
  rootTraceIds: ['trace-click'],
  startedAtMs: 1000,
  endedAtMs: 1600,
  durationMs: 600,
  status: 'completed',
  sourceRefs: [],
}

const uiStep = step({
  id: 'span-ui',
  kind: 'ui_event',
  stage: 'ui',
  name: 'Click "Load order"',
  startedAtMs: 1000,
  durationMs: 2,
})

const fetchStep = step({
  id: 'span-fetch',
  parentId: 'span-ui',
  kind: 'http_client',
  stage: 'network',
  name: 'GET /api/orders/1',
  startedAtMs: 1010,
  durationMs: 18,
  sourceResolution: 'mapped',
  callSite: ref({
    path: 'web/src/App.tsx',
    startLine: 36,
    resolution: 'mapped',
    resolvedBy: 'sourcemap',
    language: 'tsx',
  }),
})

const serverStep = step({
  id: 'span-server',
  parentId: 'span-fetch',
  kind: 'http_server',
  stage: 'backend',
  name: 'GET /api/orders/1',
  startedAtMs: 1020,
  durationMs: 7,
  source: ref({
    path: 'server.mjs',
    startLine: 175,
    resolution: 'direct',
    resolvedBy: 'otlp',
    language: 'javascript',
  }),
  sourceResolution: 'direct',
})

const dbStep = step({
  id: 'span-db',
  parentId: 'span-server',
  kind: 'db_query',
  stage: 'data',
  name: 'SELECT order',
  startedAtMs: 1024,
  durationMs: 2,
  source: ref({
    path: 'server.mjs',
    startLine: 190,
    resolution: 'direct',
    resolvedBy: 'otlp',
    language: 'javascript',
  }),
  sourceResolution: 'direct',
})

const story: Story = {
  action,
  steps: [
    { step: uiStep, title: uiStep.name, depth: 0 },
    { step: fetchStep, title: fetchStep.name, depth: 1 },
    { step: serverStep, title: serverStep.name, depth: 2 },
    { step: dbStep, title: dbStep.name, depth: 3 },
  ] satisfies StoryStep[],
}

describe('StoryPane', () => {
  it('labels runtime queue, cache, cloud and log steps and the cloud stage', () => {
    const queue = step({
      id: 'span-queue',
      kind: 'queue_publish',
      stage: 'external',
      name: 'orders.published',
    })
    const cache = step({
      id: 'span-cache',
      parentId: 'span-queue',
      kind: 'cache',
      stage: 'data',
      name: 'GET order:42',
    })
    const cloud = step({
      id: 'span-cloud',
      parentId: 'span-cache',
      kind: 'cloud_call',
      stage: 'cloud',
      name: 'PutObject orders/42',
    })
    const log = step({
      id: 'span-log',
      parentId: 'span-cloud',
      kind: 'log',
      stage: 'unknown',
      name: 'Order exported',
    })
    const cloudStory: Story = {
      action,
      steps: [
        { step: queue, title: queue.name, depth: 0 },
        { step: cache, title: cache.name, depth: 1 },
        { step: cloud, title: cloud.name, depth: 2 },
        { step: log, title: log.name, depth: 3 },
      ] satisfies StoryStep[],
    }
    render(
      <StoryPane
        actions={[action]}
        selectedActionId={action.id}
        story={cloudStory}
        selectedStepId={null}
        onSelectAction={() => {}}
        onSelectStep={() => {}}
      />,
    )
    expect(screen.getByText('Queue publish')).toBeInTheDocument()
    expect(screen.getByText('Cache')).toBeInTheDocument()
    expect(screen.getByText('Cloud call')).toBeInTheDocument()
    expect(screen.getByText('Log')).toBeInTheDocument()
    expect(screen.getByText('Cloud')).toBeInTheDocument()
  })

  it('labels action kinds and inferred links', () => {
    const inboundAction: Action = {
      ...action,
      id: 'action-inbound',
      kind: 'inbound_request',
      label: 'GET /api/orders/1',
    }
    const linkedStep = step({
      id: 'span-linked',
      kind: 'http_client',
      stage: 'network',
      name: 'GET /api/orders/1',
      links: [
        {
          traceId: 'trace-server',
          spanId: 'span-server',
          provenance: 'inferred',
          reason: 'unique OTLP HTTP server match',
          confidence: 0.6,
        },
      ],
    })
    const linkedStory: Story = {
      action: inboundAction,
      steps: [{ step: linkedStep, title: linkedStep.name, depth: 0 }],
    }
    render(
      <StoryPane
        actions={[inboundAction]}
        selectedActionId={inboundAction.id}
        story={linkedStory}
        selectedStepId={null}
        onSelectAction={() => {}}
        onSelectStep={() => {}}
      />,
    )
    expect(screen.getByText('Inbound request')).toBeInTheDocument()
    expect(screen.getByText('inferred link')).toBeInTheDocument()
  })

  it('renders action, step labels, indentation, and provenance, and reports step selection', () => {
    const onSelectAction = vi.fn()
    const onSelectStep = vi.fn()

    render(
      <StoryPane
        actions={[action]}
        selectedActionId={action.id}
        story={story}
        selectedStepId={null}
        onSelectAction={onSelectAction}
        onSelectStep={onSelectStep}
      />,
    )

    expect(screen.getByText('Completed')).toBeInTheDocument()
    expect(screen.getAllByText('Click "Load order"')).toHaveLength(2)
    expect(screen.getAllByText('GET /api/orders/1')).toHaveLength(2)
    expect(screen.getByText('SELECT order')).toBeInTheDocument()

    expect(screen.getByText('UI event')).toBeInTheDocument()
    expect(screen.getByText('HTTP client')).toBeInTheDocument()
    expect(screen.getByText('HTTP server')).toBeInTheDocument()
    expect(screen.getByText('DB query')).toBeInTheDocument()
    expect(screen.getByText('Network')).toBeInTheDocument()
    expect(screen.getByText('Backend')).toBeInTheDocument()
    expect(screen.getByText('Data')).toBeInTheDocument()

    expect(screen.getByText('observed · unknown')).toBeInTheDocument()
    expect(screen.getByText('observed · mapped')).toBeInTheDocument()
    expect(screen.getAllByText('observed · direct')).toHaveLength(2)
    expect(screen.getByText('web/src/App.tsx:36')).toBeInTheDocument()
    expect(screen.getAllByText('server.mjs:190')).toHaveLength(1)

    const uiRow = screen.getByText('UI event').closest('button')
    const dbRow = screen.getByText('DB query').closest('button')
    expect(uiRow).toHaveAttribute('data-depth', '0')
    expect(dbRow).toHaveAttribute('data-depth', '3')
    expect(uiRow).toHaveStyle({ paddingLeft: '12px' })
    expect(dbRow).toHaveStyle({ paddingLeft: '66px' })

    fireEvent.click(screen.getByText('SELECT order'))
    expect(onSelectStep).toHaveBeenCalledWith('span-db')
    expect(onSelectAction).not.toHaveBeenCalled()
  })

  it('activates a focused step from the keyboard', async () => {
    const onSelectStep = vi.fn()
    const user = userEvent.setup()

    render(
      <StoryPane
        actions={[action]}
        selectedActionId={action.id}
        story={story}
        selectedStepId={null}
        onSelectAction={vi.fn()}
        onSelectStep={onSelectStep}
      />,
    )

    screen.getByText('DB query').closest('button')?.focus()
    await user.keyboard('{Enter}')
    expect(onSelectStep).toHaveBeenCalledWith('span-db')
  })

  it('shows a clear empty state when there are no actions', () => {
    render(
      <StoryPane
        actions={[]}
        selectedActionId={null}
        story={null}
        selectedStepId={null}
        onSelectAction={vi.fn()}
        onSelectStep={vi.fn()}
      />,
    )

    expect(screen.getByText('No actions yet')).toBeInTheDocument()
  })
  it('shows selected-step detail with UCM link, collapsed library frames, raw evidence and no-backend note', () => {
    const detailRef = ref({
      path: 'web/src/checkout.tsx',
      startLine: 12,
      resolution: 'mapped',
      resolvedBy: 'sourcemap',
      fileHash: 'hash-old',
      ucmNodeId: 'fn:checkout',
    })
    const detailed = step({
      id: 'span-detail',
      kind: 'http_client',
      stage: 'network',
      name: 'GET /api/order',
      sourceResolution: 'mapped',
      source: detailRef,
      frames: [
        {
          function: 'checkout',
          file: 'web/src/checkout.tsx',
          line: 12,
          column: 1,
          isApplication: true,
        },
        {
          function: 'invoke',
          file: 'node_modules/agent/index.js',
          line: 4,
          column: 2,
          isApplication: false,
        },
      ],
      links: [
        {
          traceId: 'trace-server',
          spanId: 'span-server',
          provenance: 'inferred',
          reason: 'unique OTLP HTTP server match',
          confidence: 0.6,
        },
      ],
      rawEvidence: {
        source: 'browser',
        receivedAtMs: 1_700_000_000_000,
        payload: { type: 'browser.step', name: 'GET /api/order' },
        truncated: true,
      },
    })
    const detailStory: Story = {
      action,
      steps: [{ step: detailed, title: detailed.name, depth: 0 }],
    }
    render(
      <StoryPane
        actions={[action]}
        selectedActionId={action.id}
        story={detailStory}
        selectedStepId={detailed.id}
        onSelectAction={() => {}}
        onSelectStep={() => {}}
      />,
    )
    const detail = screen.getByRole('region', { name: 'Selected step detail' })
    expect(within(detail).getByText('Source: mapped')).toBeInTheDocument()
    expect(within(detail).getByText('UCM linked')).toBeInTheDocument()
    expect(
      within(detail).getByText('No backend trace observed in this trace.'),
    ).toBeInTheDocument()
    expect(within(detail).getByText('1 library frames')).toBeInTheDocument()
    expect(within(detail).getByText(/Raw evidence/)).toBeInTheDocument()
    expect(within(detail).getByText('truncated')).toBeInTheDocument()
    expect(within(detail).getByText('inferred')).toBeInTheDocument()
  })

  it('previews captured values with redaction, truncation and binary metadata', async () => {
    mockReadPayload.mockResolvedValue({
      hash: 'value-hash',
      mediaType: 'application/json',
      content: Array.from(new TextEncoder().encode('{"token":"[redacted]"}')),
      truncated: false,
      redaction: 'redacted',
    })
    const valuesStep = step({
      id: 'span-values',
      kind: 'http_client',
      stage: 'network',
      name: 'POST /api/login',
      values: [
        {
          hash: 'value-hash',
          mediaType: 'application/json',
          size: 24,
          truncated: false,
          redaction: 'redacted',
          label: 'response body',
          binary: false,
        },
        {
          hash: '',
          mediaType: 'image/png',
          size: 4096,
          truncated: false,
          redaction: 'clean',
          label: 'screenshot',
          binary: true,
        },
      ],
    })
    const valuesStory: Story = {
      action,
      steps: [{ step: valuesStep, title: valuesStep.name, depth: 0 }],
    }
    render(
      <StoryPane
        actions={[action]}
        selectedActionId={action.id}
        story={valuesStory}
        selectedStepId={valuesStep.id}
        onSelectAction={() => {}}
        onSelectStep={() => {}}
      />,
    )
    const detail = screen.getByRole('region', { name: 'Selected step detail' })
    expect(await within(detail).findByText('{"token":"[redacted]"}')).toBeInTheDocument()
    expect(within(detail).getByText('Binary content is metadata-only.')).toBeInTheDocument()
    expect(within(detail).getByText('redacted')).toBeInTheDocument()
    expect(within(detail).getByText('Values')).toBeInTheDocument()
    expect(mockReadPayload).toHaveBeenCalledWith('value-hash')
  })

  it('labels React component, handler and stack without hiding library frames', () => {
    const reactStep = step({
      id: 'span-react',
      kind: 'ui_event',
      stage: 'ui',
      name: 'Click "Load orders"',
      attributes: {
        'react.component': 'App',
        'react.stack': 'App > OrdersPanel',
        'react.handler': 'loadOrders',
      },
    })
    const reactStory: Story = {
      action,
      steps: [{ step: reactStep, title: reactStep.name, depth: 0 }],
    }
    render(
      <StoryPane
        actions={[action]}
        selectedActionId={action.id}
        story={reactStory}
        selectedStepId={reactStep.id}
        onSelectAction={() => {}}
        onSelectStep={() => {}}
      />,
    )
    const detail = screen.getByRole('region', { name: 'Selected step detail' })
    expect(within(detail).getByText('React')).toBeInTheDocument()
    expect(within(detail).getByText('App')).toBeInTheDocument()
    expect(within(detail).getByText('loadOrders')).toBeInTheDocument()
    expect(within(detail).getByText('Stack: App > OrdersPanel')).toBeInTheDocument()
  })


  it('shows the first-run welcome with a project focus action', async () => {
    const onFocusProject = vi.fn()
    const user = userEvent.setup()
    render(
      <StoryPane
        actions={[]}
        selectedActionId={null}
        story={null}
        selectedStepId={null}
        projectOpen={false}
        onFocusProject={onFocusProject}
        onSelectAction={() => undefined}
        onSelectStep={() => undefined}
      />,
    )
    expect(screen.getByText('Open a project to begin')).toBeInTheDocument()
    expect(screen.getByText(/Choose a local project folder/)).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Other agents' })).not.toBeInTheDocument()
    await user.click(
      screen.getByRole('button', { name: 'Choose a project folder' }),
    )
    expect(onFocusProject).toHaveBeenCalled()
  })

  it('offers Story access for other agents when a project is open', () => {
    render(
      <StoryPane
        actions={[action]}
        selectedActionId={action.id}
        story={story}
        selectedStepId={null}
        projectOpen
        onSelectAction={() => undefined}
        onSelectStep={() => undefined}
      />,
    )
    expect(screen.getByRole('button', { name: 'Other agents' })).toBeInTheDocument()
  })

  it('offers the selected action and step to the agent', async () => {
    const onSendToAgent = vi.fn()
    const user = userEvent.setup()
    const props = {
      actions: [action],
      selectedActionId: action.id,
      story,
      selectedStepId: story.steps[0].step.id,
      onSelectAction: () => undefined,
      onSelectStep: () => undefined,
    }
    const { rerender } = render(
      <StoryPane {...props} onSendToAgent={onSendToAgent} />,
    )
    await user.click(screen.getByRole('button', { name: 'Send to agent' }))
    expect(onSendToAgent).toHaveBeenLastCalledWith({
      kind: 'action',
      actionId: action.id,
    })
    await user.click(screen.getByRole('button', { name: 'Send step to agent' }))
    expect(onSendToAgent).toHaveBeenLastCalledWith({
      kind: 'step',
      actionId: action.id,
      stepId: story.steps[0].step.id,
    })
    rerender(<StoryPane {...props} />)
    expect(screen.queryByText('Send to agent')).not.toBeInTheDocument()
  })
})
