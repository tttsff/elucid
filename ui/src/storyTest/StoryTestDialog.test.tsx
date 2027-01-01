import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { StoryTestDialog } from './StoryTestDialog'
import { previewStoryTest, saveStoryTest } from './api'

vi.mock('./api', () => ({
  previewStoryTest: vi.fn(),
  saveStoryTest: vi.fn(),
}))

const preview = {
  path: 'tests/click-save.spec.js',
  suggestedPath: 'tests/click-save.spec.js',
  content: 'test("story", async () => {})\n',
  diff: '--- /dev/null\n+++ b/tests/click-save.spec.js\n@@ -0,0 +1,1 @@\n+test("story", async () => {})\n',
  language: 'javascript',
  notes: ['Add an assertion for the visible result.'],
  placeholders: [
    {
      id: 'customer-name-1',
      label: 'Customer name',
      confidential: false,
      envVar: null,
    },
    {
      id: 'password-2',
      label: 'Password',
      confidential: true,
      envVar: 'STORY_TEST_PASSWORD',
    },
  ],
  runners: [],
  requests: [],
  earlierCount: 1,
  kind: 'browser' as const,
  runner: 'playwright' as const,
  pathTaken: false,
}

describe('StoryTestDialog', () => {
  beforeEach(() => {
    vi.mocked(previewStoryTest).mockResolvedValue(preview)
    vi.mocked(saveStoryTest).mockResolvedValue({
      path: 'tests/click-save.spec.js',
      fileHash: 'abc',
    })
  })

  it('shows the draft diff and saves only after confirmation', async () => {
    const user = userEvent.setup()
    const onOpenFile = vi.fn()
    const onOpenChange = vi.fn()
    render(
      <StoryTestDialog
        open
        actionId="action-1"
        actionLabel='Click "Save"'
        onOpenChange={onOpenChange}
        onOpenFile={onOpenFile}
      />,
    )
    expect(await screen.findByLabelText('Test draft diff')).toHaveTextContent(
      'tests/click-save.spec.js',
    )
    expect(screen.getByText(/STORY_TEST_PASSWORD/)).toBeInTheDocument()
    expect(screen.queryByDisplayValue('hunter2')).not.toBeInTheDocument()
    expect(saveStoryTest).not.toHaveBeenCalled()
    await user.click(screen.getByRole('button', { name: 'Save test' }))
    await waitFor(() => {
      expect(saveStoryTest).toHaveBeenCalledWith(
        'tests/click-save.spec.js',
        preview.content,
      )
    })
    expect(onOpenFile).toHaveBeenCalledWith('tests/click-save.spec.js', 'javascript')
  })

  it('returns focus handling to the dialog close control', async () => {
    render(
      <StoryTestDialog
        open
        actionId="action-1"
        actionLabel='Click "Save"'
        onOpenChange={() => undefined}
        onOpenFile={() => undefined}
      />,
    )
    expect(await screen.findByRole('button', { name: 'Close create test' })).toBeInTheDocument()
    expect(screen.getByRole('dialog', { name: 'Create test from Story' })).toBeInTheDocument()
  })
})
