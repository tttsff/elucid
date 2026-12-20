import { fireEvent, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { PreviewPane } from './PreviewPane'
import type { Capabilities, SessionInfo } from '../types'

function capabilitiesFixture(): Capabilities {
  return {
    reading: { state: 'ready', reason: null, files: 1, ucmNodes: 1, ucmEdges: 0 },
    search: { state: 'lexical_only', reason: 'model missing', chunks: 1, embeddedChunks: 0, modelState: 'missing', modelLoaded: false },
    languageServers: { state: 'syntax_only', reason: 'none enabled', enabled: 0, ready: 0, total: 5 },
    launch: { state: 'detected', reason: 'confirmed plan' },
    preview: { state: 'available', reason: 'loopback preview proxy' },
    recorder: { state: 'available', reason: 'recorder injected' },
    externalFallback: true,
    otlp: { state: 'available', reason: 'loopback OTLP JSON/protobuf and gRPC endpoints' },
    runtimeAdapters: [{ adapterId: 'none', version: null, state: 'unavailable', reason: 'no runtime adapter is registered' }],
  browserAdapters: [],
    agents: [],
  correlation: { state: 'available', reason: 'otlp and browser evidence' },
    ai: { state: 'not_configured', reason: 'not configured in M2' },
  }
}

function session(overrides: Partial<SessionInfo> = {}): SessionInfo {
  return {
    sessionId: 'session-preview',
    previewUrl: 'http://127.0.0.1:43123/',
    previewPath: '/',
    ingestUrl: 'http://127.0.0.1:43124',
    state: 'running',
    planFingerprint: 'fingerprint',
    nodes: [],
    prepLogs: [],
    capabilities: capabilitiesFixture(),
    recorderInjection: 'injected',
    valuesMode: false,
    ...overrides,
  }
}

function renderPane(overrides: Partial<SessionInfo> = {}, onOpen = vi.fn()) {
  render(
    <PreviewPane
      session={session(overrides)}
      opening={false}
      disabled={false}
      error={null}
      onOpen={onOpen}
    />,
  )
  return onOpen
}

describe('PreviewPane', () => {
  it('renders the embedded loopback iframe, toolbar, url and recorder status', () => {
    renderPane()

    const frame = screen.getByTitle('Application preview')
    expect(frame.tagName).toBe('IFRAME')
    expect(frame).toHaveAttribute('src', 'http://127.0.0.1:43123/')
    expect(frame.getAttribute('sandbox')).toContain('allow-scripts')
    expect(frame.getAttribute('sandbox')).not.toContain('allow-top-navigation')
    expect(screen.getByRole('button', { name: 'Reload' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Open externally' })).toBeInTheDocument()
    expect(screen.getByText('http://127.0.0.1:43123/')).toBeInTheDocument()
    expect(screen.getByText('Recorder injected')).toBeInTheDocument()
  })

  it('remounts the frame when Reload is pressed', async () => {
    const user = userEvent.setup()
    renderPane()
    const first = screen.getByTitle('Application preview')
    await user.click(screen.getByRole('button', { name: 'Reload' }))
    const second = screen.getByTitle('Application preview')
    expect(second).not.toBe(first)
  })

  it('opens the session loopback url externally', async () => {
    const user = userEvent.setup()
    const onOpen = renderPane()
    await user.click(screen.getByRole('button', { name: 'Open externally' }))
    expect(onOpen).toHaveBeenCalledWith('http://127.0.0.1:43123/')
  })

  it('loads the plan preview path in the iframe but only opens the loopback origin externally', async () => {
    const user = userEvent.setup()
    const onOpen = renderPane({ previewPath: '/orders' })
    expect(screen.getByTitle('Application preview')).toHaveAttribute(
      'src',
      'http://127.0.0.1:43123/orders',
    )
    expect(screen.getByText('http://127.0.0.1:43123/orders')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Open externally' }))
    expect(onOpen).toHaveBeenCalledWith('http://127.0.0.1:43123/')
  })

  it('falls back to the external browser when the session has no embeddable preview', () => {
    const onOpen = vi.fn()
    renderPane(
      {
        capabilities: {
          ...session().capabilities,
          preview: { state: 'unavailable', reason: 'no preview target' },
        },
      },
      onOpen,
    )
    expect(screen.queryByTitle('Application preview')).not.toBeInTheDocument()
    expect(screen.getByText('No embeddable web preview')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Open externally' }))
    expect(onOpen).toHaveBeenCalledWith('http://127.0.0.1:43123/')
  })

  it('offers the in-app expand action only when the preview is available', async () => {
    const user = userEvent.setup()
    const onToggleExpanded = vi.fn()
    const { rerender } = render(
      <PreviewPane
        session={session()}
        opening={false}
        disabled={false}
        error={null}
        onOpen={vi.fn()}
        onToggleExpanded={onToggleExpanded}
      />,
    )
    await user.click(screen.getByRole('button', { name: 'Expand preview' }))
    expect(onToggleExpanded).toHaveBeenCalledTimes(1)

    rerender(
      <PreviewPane
        session={session({
          capabilities: {
            ...session().capabilities,
            preview: { state: 'unavailable', reason: 'no preview target' },
          },
        })}
        opening={false}
        disabled={false}
        error={null}
        onOpen={vi.fn()}
        onToggleExpanded={onToggleExpanded}
      />,
    )
    expect(
      screen.queryByRole('button', { name: 'Expand preview' }),
    ).not.toBeInTheDocument()
  })

  it('shows the empty state without a session', () => {
    render(
      <PreviewPane
        session={null}
        opening={false}
        disabled={false}
        error={null}
        onOpen={vi.fn()}
      />,
    )
    expect(screen.getByText('No session running')).toBeInTheDocument()
  })
})
