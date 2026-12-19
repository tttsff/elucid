import { invoke } from '@tauri-apps/api/core'
import type {
  Action,
  IndexReport,
  IndexStatus,
  LanguageServerStatus,
  LanguageServerUpdate,
  ManualStart,
  ProjectSummary,
  SearchRequest,
  SearchResponse,
  SearchStatus,
  SessionInfo,
  SourceContent,
  Story,
  StructureOverview,
  SymbolContext,
  UcmNode,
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

export function getIndexStatus(): Promise<IndexStatus> {
  return invoke<IndexStatus>('index_status')
}

export function getIndexReport(): Promise<IndexReport> {
  return invoke<IndexReport>('index_report')
}

export function rebuildIndex(): Promise<void> {
  return invoke<void>('rebuild_index')
}

export function cancelIndex(): Promise<void> {
  return invoke<void>('cancel_index')
}

export function deleteIndex(): Promise<void> {
  return invoke<void>('delete_index')
}

export function setIncludeExcluded(includeExcluded: boolean): Promise<void> {
  return invoke<void>('set_include_excluded', { includeExcluded })
}

export function getLanguageServers(): Promise<LanguageServerStatus[]> {
  return invoke<LanguageServerStatus[]>('language_servers')
}

export function setLanguageServer(
  update: LanguageServerUpdate,
): Promise<LanguageServerStatus[]> {
  return invoke<LanguageServerStatus[]>('set_language_server', { update })
}

export function getStructureOverview(): Promise<StructureOverview> {
  return invoke<StructureOverview>('structure_overview')
}

export function getFileOutline(path: string): Promise<UcmNode[]> {
  return invoke<UcmNode[]>('file_outline', { path })
}

export function getSymbolContext(nodeId: string): Promise<SymbolContext> {
  return invoke<SymbolContext>('symbol_context', { nodeId })
}

export function searchProject(request: SearchRequest): Promise<SearchResponse> {
  return invoke<SearchResponse>('search', { request })
}

export function getSearchStatus(): Promise<SearchStatus> {
  return invoke<SearchStatus>('search_status')
}

export function prepareSearchModel(): Promise<SearchStatus> {
  return invoke<SearchStatus>('prepare_search_model')
}

export function useSearchModelDirectory(path: string): Promise<SearchStatus> {
  return invoke<SearchStatus>('use_search_model_directory', { path })
}
