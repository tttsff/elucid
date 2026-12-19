import { invoke } from '@tauri-apps/api/core'
import type {
  Action,
  ManualStart,
  ProjectSummary,
  SessionInfo,
  SourceContent,
  Story,
} from './types'

export function openProject(path: string): Promise<ProjectSummary> {
  return invoke<ProjectSummary>('open_project', { path })
}

export function startManual(request: ManualStart): Promise<SessionInfo> {
  return invoke<SessionInfo>('start_manual', { request })
}

export function stopSession(): Promise<void> {
  return invoke<void>('stop_session')
}

export function listActions(): Promise<Action[]> {
  return invoke<Action[]>('list_actions')
}

export function getStory(actionId: string): Promise<Story | null> {
  return invoke<Story | null>('get_story', { actionId })
}

export function readSource(path: string): Promise<SourceContent> {
  return invoke<SourceContent>('read_source', { path })
}

export function openExternal(url: string): Promise<void> {
  return invoke<void>('open_external', { url })
}
