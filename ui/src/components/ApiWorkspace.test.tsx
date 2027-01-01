import { act, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  approveApiPrepared,
  clearApiSecret,
  executeApiPrepared,
  getApiSpecView,
  getApiWorkspace,
  importOpenApi,
  prepareApiRequest,
  saveApiWorkspace,
  setApiSecret,
} from '../api'
import type {
  ApiCollection,
  ApiOpenApiImport,
  ApiSavedRequest,
  ApiSpecView,
  ApiWorkspace as ApiWorkspaceData,
  ApiWorkspaceView,
} from '../types'
import { ApiWorkspace } from './ApiWorkspace'

vi.mock('../api', () => ({
  approveApiPrepared: vi.fn(),
  clearApiHistory: vi.fn(),
  clearApiSecret: vi.fn(),
  executeApiPrepared: vi.fn(),
  getApiHistory: vi.fn(),
  getApiSpecView: vi.fn(),
  getApiTrustedOrigins: vi.fn(),
  getApiWorkspace: vi.fn(),
  importOpenApi: vi.fn(),
  openDocumentationUrl: vi.fn(),
  prepareApiRequest: vi.fn(),
  revokeApiOrigin: vi.fn(),
  saveApiWorkspace: vi.fn(),
  setApiSecret: vi.fn(),
}))

vi.mock('./OpenApiDocs', () => ({
  default: () => <div>OpenAPI renderer loaded</div>,
}))

const mockedGetWorkspace = vi.mocked(getApiWorkspace)
const mockedSaveWorkspace = vi.mocked(saveApiWorkspace)
const mockedPrepare = vi.mocked(prepareApiRequest)
const mockedApprove = vi.mocked(approveApiPrepared)
const mockedExecute = vi.mocked(executeApiPrepared)
const mockedGetSpec = vi.mocked(getApiSpecView)
const mockedImport = vi.mocked(importOpenApi)
const mockedSetSecret = vi.mocked(setApiSecret)
const mockedClearSecret = vi.mocked(clearApiSecret)

function emptyWorkspace(): ApiWorkspaceData {
  return { version: 1, collections: [], variables: [] }
}

function workspaceView(
  workspace: ApiWorkspaceData,
  options: { fileHash?: string | null; exists?: boolean } = {},
): ApiWorkspaceView {
  return {
    workspace,
    fileHash: options.fileHash ?? null,
    exists: options.exists ?? false,
    path: '.engine/api/workspace.json',
    secrets: workspace.variables
      .filter((variable) => variable.secret)
      .map((variable) => ({ name: variable.name, present: false, persisted: false })),
  }
}

function request(overrides: Partial<ApiSavedRequest> = {}): ApiSavedRequest {
  return {
    id: 'request-1',
    name: 'Ping',
    method: 'GET',
    url: 'http://127.0.0.1:8080/hello',
    headers: [],
    body: null,
    sourceSpec: null,
    ...overrides,
  }
}

function collection(requests: ApiSavedRequest[], name = 'Requests'): ApiCollection {
  return { id: 'collection-1', name, requests }
}

function renderWorkspace() {
  const onDirtyChange = vi.fn()
  const view = render(
    <ApiWorkspace active theme="dark" onDirtyChange={onDirtyChange} />,
  )
  return { ...view, onDirtyChange }
}

beforeEach(() => {
  vi.clearAllMocks()
  window.confirm = vi.fn(() => true)
  mockedGetWorkspace.mockResolvedValue(workspaceView(emptyWorkspace()))
})

describe('ApiWorkspace', () => {
  it('creates a request, edits it, adds a variable and saves the workspace', async () => {
    mockedSaveWorkspace.mockImplementation(async (input) =>
      workspaceView(input.workspace, { fileHash: 'hash-1', exists: true }),
    )
    const user = userEvent.setup()
    const { onDirtyChange } = renderWorkspace()

    await screen.findByText('No requests yet.')
    await user.click(screen.getAllByRole('button', { name: 'New request' })[0])

    const name = await screen.findByLabelText('Request name')
    await user.clear(name)
    await user.type(name, 'Hello')
    await user.type(screen.getByLabelText('Request URL'), 'http://127.0.0.1:8080/hello')

    await user.click(screen.getByRole('button', { name: 'Add variable' }))
    const variableName = screen.getByLabelText('Variable name 1')
    await user.clear(variableName)
    await user.type(variableName, 'greeting')
    await user.type(screen.getByLabelText('Value for greeting'), 'world')
    await user.click(screen.getByRole('button', { name: 'Add header' }))
    await user.type(screen.getByLabelText('Header name 1'), 'X-Trace')
    await user.type(screen.getByLabelText('Header value 1'), 'abc')

    expect(onDirtyChange).toHaveBeenLastCalledWith(true)
    await user.click(screen.getByRole('button', { name: 'Save workspace' }))
    await waitFor(() => expect(mockedSaveWorkspace).toHaveBeenCalledTimes(1))
    const input = mockedSaveWorkspace.mock.calls[0][0]
    expect(input.expectedHash).toBeNull()
    expect(input.workspace.collections).toHaveLength(1)
    expect(input.workspace.collections[0].requests[0]).toMatchObject({
      name: 'Hello',
      method: 'GET',
      url: 'http://127.0.0.1:8080/hello',
      headers: [{ name: 'X-Trace', value: 'abc' }],
    })
    expect(input.workspace.variables).toEqual([
      { name: 'greeting', value: 'world', secret: false },
    ])
    await screen.findByText('API workspace saved.')
    await waitFor(() => expect(onDirtyChange).toHaveBeenLastCalledWith(false))
  })

  it('asks for destination approval before executing a prepared request', async () => {
    const stored = workspaceView({
      version: 1,
      collections: [collection([request()])],
      variables: [],
    })
    mockedGetWorkspace.mockResolvedValue(stored)
    mockedPrepare.mockResolvedValue({
      preparedId: 'prepared-1',
      origin: 'http://127.0.0.1:8080',
      addressClasses: [{ class: 'loopback', label: 'loopback' }],
      requiresApproval: true,
      warnings: ['a warning from prepare'],
    })
    mockedApprove.mockResolvedValue({
      preparedId: 'prepared-1',
      origin: 'http://127.0.0.1:8080',
      addressClasses: [{ class: 'loopback', label: 'loopback' }],
      requiresApproval: false,
      warnings: [],
    })
    mockedExecute.mockResolvedValue({
      status: 200,
      statusText: 'OK',
      headers: [{ name: 'content-type', value: 'application/json' }],
      bodyText: '{"ok":true}',
      bodyBase64: null,
      bodyBytes: 11,
      durationMs: 12,
      finalUrl: 'http://127.0.0.1:8080/hello',
    })
    const user = userEvent.setup()
    renderWorkspace()

    const requestButton = await screen.findByRole('button', { name: /GET\s*Ping/ })
    await user.click(requestButton)
    await user.click(screen.getByRole('button', { name: 'Send' }))
    const approval = await screen.findByRole('group', { name: 'Destination approval' })
    expect(within(approval).getByText('a warning from prepare')).toBeInTheDocument()
    expect(mockedApprove).not.toHaveBeenCalled()
    expect(mockedExecute).not.toHaveBeenCalled()

    await user.click(within(approval).getByRole('button', { name: 'Trust and send' }))
    await waitFor(() => expect(mockedExecute).toHaveBeenCalledWith('prepared-1'))
    expect(mockedApprove).toHaveBeenCalledWith('prepared-1')
    expect(mockedPrepare).toHaveBeenCalledWith({
      request: {
        method: 'GET',
        url: 'http://127.0.0.1:8080/hello',
        headers: [],
        body: null,
      },
      variables: [],
      title: 'Ping',
    })
    expect(await screen.findByText('200 OK')).toBeInTheDocument()
    expect(await screen.findByText(/"ok": true/)).toBeInTheDocument()
    expect(screen.queryByRole('group', { name: 'Destination approval' })).not.toBeInTheDocument()
  })

  it('keeps edits made while the workspace is being saved', async () => {
    mockedGetWorkspace.mockResolvedValue(
      workspaceView({ ...emptyWorkspace(), collections: [collection([request()])] }),
    )
    let finish: (() => void) | undefined
    mockedSaveWorkspace.mockImplementationOnce(
      (input) =>
        new Promise((resolve) => {
          finish = () =>
            resolve(workspaceView(input.workspace, { fileHash: 'hash-1', exists: true }))
        }),
    )
    const user = userEvent.setup()
    const { onDirtyChange } = renderWorkspace()
    await user.click(await screen.findByRole('button', { name: /GET\s*Ping/ }))
    const name = screen.getByLabelText('Request name')
    await user.type(name, '1')
    await user.click(screen.getByRole('button', { name: 'Save workspace' }))
    await user.type(name, '2')
    await act(async () => finish?.())
    expect(name).toHaveValue('Ping12')
    expect(onDirtyChange).toHaveBeenLastCalledWith(true)
  })

  it('does not show a late response under another request', async () => {
    mockedGetWorkspace.mockResolvedValue(
      workspaceView({
        ...emptyWorkspace(),
        collections: [
          collection([request(), request({ id: 'request-2', name: 'Other' })]),
        ],
      }),
    )
    let fail: ((reason: Error) => void) | undefined
    mockedPrepare.mockImplementationOnce(
      () => new Promise((_resolve, reject) => {
        fail = reject
      }),
    )
    const user = userEvent.setup()
    renderWorkspace()
    await user.click(await screen.findByRole('button', { name: /GET\s*Ping/ }))
    await user.click(screen.getByRole('button', { name: 'Send' }))
    await user.click(screen.getByRole('button', { name: /GET\s*Other/ }))
    await act(async () => fail?.(new Error('connection refused for Ping')))
    expect(screen.queryByText(/connection refused for Ping/)).not.toBeInTheDocument()
  })

  it('keeps a specification path edited while another one loads', async () => {
    let finish: ((spec: ApiSpecView) => void) | undefined
    mockedGetSpec.mockImplementationOnce(
      () => new Promise((resolve) => {
        finish = resolve
      }),
    )
    const user = userEvent.setup()
    renderWorkspace()
    await screen.findByText('No requests yet.')
    await user.click(screen.getByRole('button', { name: 'OpenAPI docs' }))
    const path = screen.getByLabelText('Specification path')
    await user.type(path, 'a.yaml')
    await user.click(screen.getByRole('button', { name: 'Load docs' }))
    await user.clear(path)
    await user.type(path, 'b.yaml')
    await act(async () =>
      finish?.({
        path: 'a.yaml',
        title: 'A',
        specVersion: '3.1.0',
        kind: 'openapi',
        operationCount: 0,
        spec: { openapi: '3.1.0' },
      }),
    )
    expect(path).toHaveValue('b.yaml')
  })

  it('loads OpenAPI docs and merges imported operations and variables', async () => {
    const spec: ApiSpecView = {
      path: 'openapi.yaml',
      title: 'Pet API',
      specVersion: '3.1.0',
      kind: 'openapi',
      operationCount: 2,
      spec: { openapi: '3.1.0' },
    }
    const imported: ApiOpenApiImport = {
      collectionName: 'Pet API',
      requests: [request({ id: 'imported-1', name: 'listPets', url: '{{baseUrl}}/pets' })],
      suggestedVariables: [
        { name: 'baseUrl', value: null, secret: false },
        { name: 'bearerAuth', value: null, secret: true },
      ],
      report: {
        title: 'Pet API',
        operationCount: 2,
        requestCount: 1,
        skipped: [],
        warnings: ['OAuth2 flow is not executed'],
        missingVariables: ['baseUrl', 'bearerAuth'],
      },
    }
    mockedGetSpec.mockResolvedValue(spec)
    mockedImport.mockResolvedValue(imported)
    const user = userEvent.setup()
    renderWorkspace()

    await screen.findByText('No requests yet.')
    await user.click(screen.getByRole('button', { name: 'OpenAPI docs' }))
    await user.type(screen.getByLabelText('Specification path'), 'openapi.yaml')
    await user.click(screen.getByRole('button', { name: 'Load docs' }))
    await screen.findByText('Pet API')
    expect(await screen.findByText('OpenAPI renderer loaded')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Import operations' }))

    await waitFor(() => expect(mockedImport).toHaveBeenCalledWith('openapi.yaml'))
    await screen.findByRole('heading', { name: 'Pet API', level: 4 })
    expect(screen.getByText(/Imported 1 request from 2 operations/)).toBeInTheDocument()
    const sidebar = screen.getByRole('complementary', { name: 'Requests and variables' })
    expect(within(sidebar).getByText('bearerAuth')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: /GET\s*listPets/ })).toBeInTheDocument()
    expect(mockedGetSpec).toHaveBeenCalledWith('openapi.yaml')
  })

  it('stores and clears a secret variable without putting its value in the workspace', async () => {
    mockedGetWorkspace.mockResolvedValue({
      ...workspaceView({
        version: 1,
        collections: [],
        variables: [{ name: 'token', value: null, secret: true }],
      }),
    })
    mockedSetSecret.mockResolvedValue({ name: 'token', present: true, persisted: true })
    mockedClearSecret.mockResolvedValue({ name: 'token', present: false, persisted: false })
    const user = userEvent.setup()
    renderWorkspace()

    const input = await screen.findByLabelText('Secret value for token')
    await user.type(input, 's3cret')
    await user.click(screen.getByRole('button', { name: 'Set' }))
    await waitFor(() => expect(mockedSetSecret).toHaveBeenCalledWith('token', 's3cret'))
    expect(await screen.findByText('Stored')).toBeInTheDocument()
    expect(input).toHaveValue('')

    await user.click(screen.getByRole('button', { name: 'Clear' }))
    await waitFor(() => expect(mockedClearSecret).toHaveBeenCalledWith('token'))
    expect(await screen.findByText('Not set')).toBeInTheDocument()
  })

  it('warns instead of letting a literal sensitive header be saved', async () => {
    mockedGetWorkspace.mockResolvedValue(
      workspaceView({
        version: 1,
        collections: [
          collection([
            request({
              headers: [{ name: 'Authorization', value: 'Bearer literal-token' }],
            }),
          ]),
        ],
        variables: [],
      }),
    )
    const user = userEvent.setup()
    renderWorkspace()

    await user.click(await screen.findByRole('button', { name: /GET\s*Ping/ }))
    expect(
      screen.getByText(
        /Sensitive header values are never written to the workspace file/,
      ),
    ).toBeInTheDocument()
  })
})
