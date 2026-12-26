import { createContext, useContext, type ReactNode } from 'react'
import { EditorWorkspaceService } from './editorWorkspace'

const WorkspaceContext = createContext<EditorWorkspaceService | null>(null)

export function WorkspaceProvider({
  service,
  children,
}: {
  service: EditorWorkspaceService
  children: ReactNode
}) {
  return <WorkspaceContext.Provider value={service}>{children}</WorkspaceContext.Provider>
}

export function useWorkspaceService(): EditorWorkspaceService {
  const service = useContext(WorkspaceContext)
  if (!service) throw new Error('WorkspaceProvider is missing')
  return service
}
