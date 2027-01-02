import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  addAgentTask,
  getAgentTaskRuns,
  getAgentTasks,
  getAiProviders,
  onAgentTaskFired,
  runAgentTaskNow,
  type AgentTask,
  type AgentTaskRun,
} from '../api'
import { ScheduledTasksDialog } from './ScheduledTasksDialog'

vi.mock('../api', () => ({
  addAgentTask: vi.fn(),
  getAgentTaskRuns: vi.fn(),
  getAgentTasks: vi.fn(),
  getAiProviders: vi.fn(),
  onAgentTaskFired: vi.fn(),
  removeAgentTask: vi.fn().mockResolvedValue(true),
  runAgentTaskNow: vi.fn(),
}))

const mockTasks = vi.mocked(getAgentTasks)
const mockRuns = vi.mocked(getAgentTaskRuns)
const mockProviders = vi.mocked(getAiProviders)
const mockFired = vi.mocked(onAgentTaskFired)
const mockAdd = vi.mocked(addAgentTask)
const mockRun = vi.mocked(runAgentTaskNow)

const task: AgentTask = {
  id: 'task-12345678',
  title: 'Morning digest',
  prompt: 'Review open TODOs and summarize them',
  projectRoot: '/repo',
  when: 'every weekday at 9',
  repeat: 'weekdays',
  weekday: null,
  hour: 9,
  minute: 0,
  delayMinutes: null,
  nextAtMs: Date.now() + 3_600_000,
  createdAtMs: Date.now(),
  lastRunAtMs: null,
  lastStatus: null,
  lastError: null,
  lastSessionId: null,
  deliverTo: null,
  profileId: null,
  consentRemote: true,
}

const run: AgentTaskRun = {
  id: 'run-1',
  taskId: task.id,
  title: task.title,
  prompt: task.prompt,
  projectRoot: '/repo',
  atMs: Date.now(),
  status: 'ok',
  output: 'Scheduled phone digest: all clear.',
  error: null,
  sessionId: 'session-12345678',
  deliveryError: null,
}

beforeEach(() => {
  vi.clearAllMocks()
  mockTasks.mockResolvedValue([])
  mockRuns.mockResolvedValue([])
  mockProviders.mockResolvedValue([
    {
      id: 'local',
      name: 'Local model',
      kind: 'open_ai_compatible',
      baseUrl: 'http://127.0.0.1:19096/v1',
      model: 'local',
      timeoutMs: 600000,
      contextTokens: 32768,
      isDefault: true,
      local: true,
      hasKey: false,
      keyPersisted: false,
    },
  ])
  mockFired.mockResolvedValue(() => undefined)
})

describe('ScheduledTasksDialog', () => {
  it('lists tasks and recent runs and runs a task now', async () => {
    const user = userEvent.setup()
    mockTasks.mockResolvedValue([task])
    mockRuns.mockResolvedValue([run])
    mockRun.mockResolvedValue(run)
    render(
      <ScheduledTasksDialog
        open
        onOpenChange={() => undefined}
        projectRoot="/repo"
      />,
    )
    const dialog = await screen.findByRole('dialog', {
      name: 'Scheduled agent tasks',
    })
    expect((await within(dialog).findAllByText('Morning digest')).length).toBeGreaterThan(0)
    expect(within(dialog).getAllByText(/every weekday at 9/).length).toBeGreaterThan(0)
    expect(
      within(dialog).getByText('Scheduled phone digest: all clear.'),
    ).toBeInTheDocument()

    await user.click(within(dialog).getByRole('button', { name: /Run now/ }))
    await waitFor(() => expect(mockRun).toHaveBeenCalledWith(task.id))
    expect(
      await within(dialog).findByText(/Task finished: Scheduled phone digest/),
    ).toBeInTheDocument()
  })

  it('creates a task and asks for remote consent when the default provider is remote', async () => {
    const user = userEvent.setup()
    mockProviders.mockResolvedValue([
      {
        id: 'remote',
        name: 'Remote API',
        kind: 'open_ai_compatible',
        baseUrl: 'https://api.example.com/v1',
        model: 'remote-model',
        timeoutMs: 60000,
        contextTokens: 32000,
        isDefault: true,
        local: false,
        hasKey: true,
        keyPersisted: true,
      },
    ])
    mockAdd.mockResolvedValue(task)
    render(
      <ScheduledTasksDialog
        open
        onOpenChange={() => undefined}
        projectRoot="/repo"
      />,
    )
    const dialog = await screen.findByRole('dialog', {
      name: 'Scheduled agent tasks',
    })
    await user.type(within(dialog).getByLabelText('Title (optional)'), 'Morning digest')
    await user.clear(within(dialog).getByLabelText('Schedule'))
    await user.type(within(dialog).getByLabelText('Schedule'), 'every weekday at 9')
    await user.type(
      within(dialog).getByLabelText(/Prompt/),
      'Review open TODOs and summarize them',
    )
    const scheduleButton = within(dialog).getByRole('button', {
      name: /Schedule task/,
    })
    expect(scheduleButton).toBeDisabled()
    await user.click(
      within(dialog).getByRole('checkbox', { name: /Allow sending/ }),
    )
    expect(scheduleButton).toBeEnabled()
    await user.click(scheduleButton)
    await waitFor(() =>
      expect(mockAdd).toHaveBeenCalledWith({
        title: 'Morning digest',
        when: 'every weekday at 9',
        prompt: 'Review open TODOs and summarize them',
        consentRemote: true,
      }),
    )
    expect(
      await within(dialog).findByText(/Scheduled “Morning digest”/),
    ).toBeInTheDocument()
  })
})
