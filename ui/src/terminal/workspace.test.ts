import { act, renderHook } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import type {
  TerminalEvent,
  TerminalInfo,
  TerminalOpenRequest,
} from '../types'
import {
  useTerminalWorkspace,
  type TerminalWorkspaceController,
} from './workspace'
import type { TerminalClient } from './terminalClient'

type PendingOpen = {
  request: TerminalOpenRequest
  onEvent: (event: TerminalEvent) => void
  resolve: (info: TerminalInfo) => void
  reject: (error: unknown) => void
}

type FakeClient = {
  client: TerminalClient
  opens: PendingOpen[]
  closed: string[]
  written: { terminalId: string; data: string }[]
  resized: { terminalId: string; cols: number; rows: number }[]
}

function createFakeClient(): FakeClient {
  const opens: PendingOpen[] = []
  const closed: string[] = []
  const written: { terminalId: string; data: string }[] = []
  const resized: { terminalId: string; cols: number; rows: number }[] = []
  return {
    client: {
      open(request, onEvent) {
        let resolve: (info: TerminalInfo) => void = () => {}
        let reject: (error: unknown) => void = () => {}
        const promise = new Promise<TerminalInfo>((res, rej) => {
          resolve = res
          reject = rej
        })
        opens.push({ request, onEvent, resolve, reject })
        return promise
      },
      async write(terminalId, data) {
        written.push({ terminalId, data })
      },
      async resize(terminalId, cols, rows) {
        resized.push({ terminalId, cols, rows })
      },
      async close(terminalId) {
        closed.push(terminalId)
      },
    },
    opens,
    closed,
    written,
    resized,
  }
}

function createIdSeq(prefix: string): () => string {
  let next = 0
  return () => `${prefix}-${++next}`
}

function renderWorkspace(
  fake: FakeClient,
  options: { shellIntegration?: boolean; createId?: () => string } = {},
) {
  const createId = options.createId ?? createIdSeq('tab')
  return renderHook(() =>
    useTerminalWorkspace({
      client: fake.client,
      projectRoot: '/project',
      shellIntegration: options.shellIntegration ?? true,
      createId,
    }),
  )
}

async function addRunningTab(
  result: { current: TerminalWorkspaceController },
  fake: FakeClient,
  ptyId: string,
  infoCwd = '/home/project',
): Promise<string> {
  let promise: Promise<void> | undefined
  act(() => {
    promise = result.current.addTab()
  })
  await act(async () => {
    fake.opens[fake.opens.length - 1].resolve({
      id: ptyId,
      shell: '/bin/bash',
      cwd: infoCwd,
      shellIntegration: true,
    })
    await promise
  })
  return result.current.tabs[result.current.tabs.length - 1].id
}

describe('useTerminalWorkspace', () => {
  it('sends input in order and joins what arrives while a write is pending', async () => {
    const fake = createFakeClient()
    const finish: (() => void)[] = []
    const sent: string[] = []
    fake.client.write = (_id, data) => {
      sent.push(data)
      return new Promise((resolve) => finish.push(resolve))
    }
    const { result } = renderWorkspace(fake)
    const id = await addRunningTab(result, fake, 'pty-1')
    result.current.write(id, 'a')
    result.current.write(id, 'b')
    result.current.write(id, 'c')
    expect(sent).toEqual(['a'])
    await act(async () => finish[0]())
    expect(sent).toEqual(['a', 'bc'])
    await act(async () => finish[1]())
    result.current.write(id, 'd')
    expect(sent).toEqual(['a', 'bc', 'd'])
  })

  it('addTab opens an 80x24 PTY with shell integration and marks the tab running and active', async () => {
    const fake = createFakeClient()
    const { result } = renderWorkspace(fake)

    let promise: Promise<void> | undefined
    act(() => {
      promise = result.current.addTab()
    })
    expect(fake.opens).toHaveLength(1)
    expect(fake.opens[0].request).toEqual({
      cols: 80,
      rows: 24,
      cwd: '/project',
      shellIntegration: true,
    })
    expect(result.current.tabs).toHaveLength(1)
    expect(result.current.tabs[0]).toMatchObject({
      id: 'tab-1',
      ptyId: null,
      generation: 0,
      status: 'starting',
      cwd: '/project',
      shell: '',
      shellIntegration: true,
      title: 'Terminal 1',
      customTitle: null,
      exit: null,
      error: null,
      promptState: 'unknown',
    })

    await act(async () => {
      fake.opens[0].resolve({
        id: 'pty-1',
        shell: '/bin/bash',
        cwd: '/home/project',
        shellIntegration: true,
      })
      await promise
    })
    expect(result.current.tabs[0]).toMatchObject({
      id: 'tab-1',
      ptyId: 'pty-1',
      shell: '/bin/bash',
      cwd: '/home/project',
      shellIntegration: true,
      status: 'running',
      generation: 0,
    })
    expect(result.current.activeId).toBe('tab-1')
    expect(result.current.activeTab?.id).toBe('tab-1')
    expect(result.current.liveCount).toBe(1)

    act(() => {
      result.current.write('tab-1', 'ls\n')
      result.current.resize('tab-1', 100, 30)
    })
    expect(fake.written).toEqual([{ terminalId: 'pty-1', data: 'ls\n' }])
    expect(fake.resized).toEqual([{ terminalId: 'pty-1', cols: 100, rows: 30 }])
  })

  it('gives multiple tabs distinct ids and sequential default titles', async () => {
    const fake = createFakeClient()
    const { result } = renderWorkspace(fake)
    const first = await addRunningTab(result, fake, 'pty-1')
    const second = await addRunningTab(result, fake, 'pty-2')
    expect(first).toBe('tab-1')
    expect(second).toBe('tab-2')
    expect(result.current.tabs.map((tab) => tab.title)).toEqual([
      'Terminal 1',
      'Terminal 2',
    ])
    expect(result.current.activeId).toBe('tab-2')
  })

  it('sends shellIntegration:false when the setting is disabled', async () => {
    const fake = createFakeClient()
    const { result } = renderWorkspace(fake, { shellIntegration: false })
    act(() => {
      void result.current.addTab()
    })
    expect(fake.opens[0].request).toEqual({
      cols: 80,
      rows: 24,
      cwd: '/project',
      shellIntegration: false,
    })
    expect(result.current.tabs[0].shellIntegration).toBe(false)
  })

  it('buffers output before attach and flushes it in order without cross-tab leaks', async () => {
    const fake = createFakeClient()
    const { result } = renderWorkspace(fake)
    const first = await addRunningTab(result, fake, 'pty-1')
    const second = await addRunningTab(result, fake, 'pty-2')

    fake.opens[0].onEvent({ type: 'output', data: 'a' })
    fake.opens[0].onEvent({ type: 'output', data: 'b' })
    fake.opens[1].onEvent({ type: 'output', data: 'x' })

    const seenFirst: TerminalEvent[] = []
    const seenSecond: TerminalEvent[] = []
    let detachFirst: () => void = () => {}
    let detachSecond: () => void = () => {}
    act(() => {
      detachFirst = result.current.attach(first, (event) =>
        seenFirst.push(event),
      )
      detachSecond = result.current.attach(second, (event) =>
        seenSecond.push(event),
      )
    })
    expect(seenFirst).toEqual([
      { type: 'output', data: 'a' },
      { type: 'output', data: 'b' },
    ])
    expect(seenSecond).toEqual([{ type: 'output', data: 'x' }])

    act(() => {
      fake.opens[0].onEvent({ type: 'output', data: 'c' })
    })
    expect(seenFirst).toHaveLength(3)
    expect(seenSecond).toHaveLength(1)

    act(() => {
      detachFirst()
      detachSecond()
    })
  })

  it('discards the oldest output chunks when the early buffer passes 1 MiB', async () => {
    const fake = createFakeClient()
    const { result } = renderWorkspace(fake)
    const id = await addRunningTab(result, fake, 'pty-1')
    const chunk = 'x'.repeat(350_000)
    fake.opens[0].onEvent({ type: 'output', data: `${chunk}-1` })
    fake.opens[0].onEvent({ type: 'output', data: `${chunk}-2` })
    fake.opens[0].onEvent({ type: 'output', data: `${chunk}-3` })
    const seen: TerminalEvent[] = []
    act(() => {
      result.current.attach(id, (event) => seen.push(event))
    })
    expect(seen).toEqual([
      { type: 'output', data: `${chunk}-2` },
      { type: 'output', data: `${chunk}-3` },
    ])
  })

  it('applies exit events to the tab status and its attached listener', async () => {
    const fake = createFakeClient()
    const { result } = renderWorkspace(fake)
    const id = await addRunningTab(result, fake, 'pty-1')
    const seen: TerminalEvent[] = []
    act(() => {
      result.current.attach(id, (event) => seen.push(event))
    })
    act(() => {
      fake.opens[0].onEvent({ type: 'exit', code: 0, signal: null })
    })
    expect(result.current.tabs[0]).toMatchObject({
      status: 'exited',
      exit: { code: 0, signal: null },
    })
    expect(result.current.liveCount).toBe(0)
    expect(seen).toEqual([{ type: 'exit', code: 0, signal: null }])
  })

  it('restartTab closes the old PTY, increments generation and keeps id and title', async () => {
    const fake = createFakeClient()
    const { result } = renderWorkspace(fake)
    const id = await addRunningTab(result, fake, 'pty-1')
    act(() => {
      result.current.renameTab(id, 'build')
      result.current.setCwd(id, '/outside/repo')
    })

    let promise: Promise<void> | undefined
    act(() => {
      promise = result.current.restartTab(id)
    })
    expect(fake.closed).toEqual(['pty-1'])
    expect(fake.opens).toHaveLength(2)
    expect(fake.opens[1].request).toEqual({
      cols: 80,
      rows: 24,
      cwd: '/outside/repo',
      shellIntegration: true,
    })
    expect(result.current.tabs[0]).toMatchObject({
      id: 'tab-1',
      generation: 1,
      ptyId: null,
      status: 'starting',
      exit: null,
      error: null,
      title: 'build',
    })

    await act(async () => {
      fake.opens[1].resolve({
        id: 'pty-2',
        shell: '/bin/bash',
        cwd: '/home/project',
        shellIntegration: true,
      })
      await promise
    })
    expect(result.current.tabs[0]).toMatchObject({
      id: 'tab-1',
      generation: 1,
      ptyId: 'pty-2',
      status: 'running',
      title: 'build',
      // TerminalInfo.cwd stays authoritative after open even though the
      // restart request asked for the tab's last known cwd.
      cwd: '/home/project',
    })
  })

  it('closeTab closes only that PTY, removes only that tab and activates a neighbor', async () => {
    const fake = createFakeClient()
    const { result } = renderWorkspace(fake)
    await addRunningTab(result, fake, 'pty-1')
    await addRunningTab(result, fake, 'pty-2')

    await act(async () => {
      await result.current.closeTab('tab-1')
    })
    expect(fake.closed).toEqual(['pty-1'])
    expect(result.current.tabs.map((tab) => tab.id)).toEqual(['tab-2'])
    expect(result.current.activeId).toBe('tab-2')

    await act(async () => {
      await result.current.closeTab('tab-2')
    })
    expect(fake.closed).toEqual(['pty-1', 'pty-2'])
    expect(result.current.tabs).toEqual([])
    expect(result.current.activeId).toBeNull()
    expect(result.current.activeTab).toBeNull()
    expect(result.current.liveCount).toBe(0)
  })

  it('closeAll closes every live PTY and clears the workspace', async () => {
    const fake = createFakeClient()
    const { result } = renderWorkspace(fake)
    await addRunningTab(result, fake, 'pty-1')
    await addRunningTab(result, fake, 'pty-2')

    await act(async () => {
      await result.current.closeAll()
    })
    expect(fake.closed).toEqual(['pty-1', 'pty-2'])
    expect(result.current.tabs).toEqual([])
    expect(result.current.activeId).toBeNull()
  })

  it('renameTab blocks later OSC titles and null restores automatic titles', async () => {
    const fake = createFakeClient()
    const { result } = renderWorkspace(fake)
    const id = await addRunningTab(result, fake, 'pty-1')

    act(() => {
      result.current.renameTab(id, 'build')
      result.current.setTitle(id, 'OSC title')
    })
    expect(result.current.tabs[0]).toMatchObject({
      title: 'build',
      customTitle: 'build',
    })

    // Removing the custom name resumes the automatic title using the last
    // OSC title the shell reported, not the stale default.
    act(() => {
      result.current.renameTab(id, null)
    })
    expect(result.current.tabs[0]).toMatchObject({
      title: 'OSC title',
      customTitle: null,
    })

    act(() => {
      result.current.setTitle(id, 'OSC again')
    })
    expect(result.current.tabs[0]).toMatchObject({ title: 'OSC again' })
  })

  it('new tabs inherit the active tab cwd even when it is outside projectRoot', async () => {
    const fake = createFakeClient()
    const { result } = renderWorkspace(fake)
    const id = await addRunningTab(result, fake, 'pty-1', '/home/project')
    act(() => {
      result.current.setCwd(id, '/outside/repo')
      result.current.setPromptState(id, 'idle')
    })
    expect(result.current.tabs[0]).toMatchObject({
      cwd: '/outside/repo',
      promptState: 'idle',
    })

    act(() => {
      void result.current.addTab()
    })
    expect(fake.opens[1].request).toEqual({
      cols: 80,
      rows: 24,
      cwd: '/outside/repo',
      shellIntegration: true,
    })
    expect(result.current.tabs[1]).toMatchObject({
      id: 'tab-2',
      status: 'starting',
      cwd: '/outside/repo',
    })
  })

  it('closes open PTYs when the hook unmounts', async () => {
    const fake = createFakeClient()
    const { result, unmount } = renderWorkspace(fake)
    await addRunningTab(result, fake, 'pty-1')
    await addRunningTab(result, fake, 'pty-2')
    unmount()
    expect(fake.closed).toEqual(['pty-1', 'pty-2'])
  })

  it('closes a PTY whose open resolves after the tab was closed', async () => {
    const fake = createFakeClient()
    const { result } = renderWorkspace(fake)
    let add: Promise<void> | undefined
    act(() => {
      add = result.current.addTab()
    })
    await act(async () => {
      await result.current.closeTab('tab-1')
      fake.opens[0].resolve({
        id: 'pty-late',
        shell: '/bin/bash',
        cwd: '/home/project',
        shellIntegration: true,
      })
      await add
    })
    expect(fake.closed).toEqual(['pty-late'])
    expect(result.current.tabs).toEqual([])
    expect(result.current.activeId).toBeNull()
  })

  it('closes a PTY whose open resolves after the tab was restarted', async () => {
    const fake = createFakeClient()
    const { result } = renderWorkspace(fake)
    let add: Promise<void> | undefined
    act(() => {
      add = result.current.addTab()
    })
    let restart: Promise<void> | undefined
    act(() => {
      restart = result.current.restartTab('tab-1')
    })
    expect(result.current.tabs[0]).toMatchObject({
      id: 'tab-1',
      generation: 1,
      status: 'starting',
    })
    await act(async () => {
      fake.opens[0].resolve({
        id: 'pty-stale',
        shell: '/bin/bash',
        cwd: '/home/project',
        shellIntegration: true,
      })
      await add
      fake.opens[1].resolve({
        id: 'pty-new',
        shell: '/bin/bash',
        cwd: '/home/project',
        shellIntegration: true,
      })
      await restart
    })
    expect(fake.closed).toEqual(['pty-stale'])
    expect(result.current.tabs[0]).toMatchObject({
      id: 'tab-1',
      generation: 1,
      ptyId: 'pty-new',
      status: 'running',
    })
  })

  it('ignores late output and exit events for a stale generation', async () => {
    const fake = createFakeClient()
    const { result } = renderWorkspace(fake)
    const id = await addRunningTab(result, fake, 'pty-1')
    const seen: TerminalEvent[] = []
    act(() => {
      result.current.attach(id, (event) => seen.push(event))
    })
    await addRestartedTab(result, fake, 'pty-2')
    const staleEvents = fake.opens[0].onEvent
    act(() => {
      staleEvents({ type: 'output', data: 'late' })
      staleEvents({ type: 'exit', code: 1, signal: 'SIGTERM' })
    })
    expect(seen).toEqual([])
    expect(result.current.tabs[0]).toMatchObject({
      id: 'tab-1',
      generation: 1,
      ptyId: 'pty-2',
      status: 'running',
      exit: null,
    })
  })

  it('marks the tab failed when open rejects', async () => {
    const fake = createFakeClient()
    const { result } = renderWorkspace(fake)
    let promise: Promise<void> | undefined
    act(() => {
      promise = result.current.addTab()
    })
    await act(async () => {
      fake.opens[0].reject(new Error('pty unavailable'))
      await promise
    })
    expect(result.current.tabs[0]).toMatchObject({
      status: 'failed',
      error: 'pty unavailable',
      ptyId: null,
    })
    expect(result.current.liveCount).toBe(0)
  })
})

async function addRestartedTab(
  result: { current: TerminalWorkspaceController },
  fake: FakeClient,
  ptyId: string,
): Promise<void> {
  let promise: Promise<void> | undefined
  act(() => {
    promise = result.current.restartTab('tab-1')
  })
  await act(async () => {
    fake.opens[fake.opens.length - 1].resolve({
      id: ptyId,
      shell: '/bin/bash',
      cwd: '/home/project',
      shellIntegration: true,
    })
    await promise
  })
}
