import { fireEvent, render, screen } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { RecentProjectsCard } from './RecentProjectsCard'
import { readRecentProjects, rememberRecentProject } from './recentProjectsStore'

beforeEach(() => {
  window.localStorage.clear()
})

describe('RecentProjectsCard', () => {
  it('remembers projects, opens them and removes entries', () => {
    rememberRecentProject('/one/project-a')
    rememberRecentProject('/two/project-b')
    rememberRecentProject('/one/project-a')
    const stored = readRecentProjects()
    expect(stored.map((item) => item.path)).toEqual(['/one/project-a', '/two/project-b'])
    expect(stored[0].name).toBe('project-a')

    const onOpen = vi.fn()
    render(<RecentProjectsCard onOpen={onOpen} />)
    fireEvent.click(screen.getByRole('button', { name: /\/one\/project-a/ }))
    expect(onOpen).toHaveBeenCalledWith('/one/project-a')

    fireEvent.click(screen.getByRole('button', { name: 'Remove project-b from recent projects' }))
    expect(readRecentProjects().map((item) => item.path)).toEqual(['/one/project-a'])
    expect(screen.queryByText('/two/project-b')).toBeNull()
  })

  it('renders nothing without recent projects', () => {
    const { container } = render(<RecentProjectsCard onOpen={() => undefined} />)
    expect(container).toBeEmptyDOMElement()
  })
})
