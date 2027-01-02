import { Channel, invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import type {
  FormExport,
  FormPreview,
  VoiceCodeFileContent,
  VoiceCodePreview,
  VoiceCodeSnapshot,
  SystemHardware,
  Action,
  AgentApprovalDecision,
  AgentAttachmentRequest,
  AgentChangeSetDecision,
  AgentChangeSetDecisionOutcome,
  AgentChangeSetResult,
  AgentChangeSetView,
  PatchFileRequest,
  AgentContextItem,
  AgentContextPreview,
  AgentDataUsage,
  AgentDeleteCounts,
  AgentFileChangeView,
  AgentMode,
  AgentPermissionMode,
  AgentProfileRecord,
  AgentSendRequest,
  AgentSessionDetail,
  AgentSandboxStatus,
  AgentSessionView,
  SessionCommandRule,
  AgentStreamEvent,
  AiAnswer,
  AiExplainRequest,
  AiKeyStatus,
  AiPreview,
  AiPreviewRequest,
  AiProvider,
  ApiHistoryEntry,
  ApiHttpResponse,
  ApiOpenApiImport,
  ApiOriginGrant,
  ApiPreparedView,
  ApiPrepareInput,
  ApiRequestImport,
  ApiRunInput,
  ApiRunResult,
  ApiSecretStatus,
  ApiSpecView,
  ApiWorkspaceSaveInput,
  ApiWorkspaceView,
  AiProviderInput,
  AiStreamEvent,
  Diagnostics,
  EditorLspCommand,
  EditorLspDiagnosticSnapshot,
  EditorLspEventEnvelope,
  EditorLspTrustDecision,
  WorkspaceDirtyProbe,
  WorkspaceDirtyProbeResponse,
  WorkspaceEventEnvelope,
  WorkspacePreferences,
  WorkspacePurgeReport,
  WorkspaceSnapshotSummary,
  WorkspaceSnapshotV1,
  EvidenceUsage,
  FileWriteRequest,
  GitCommandOutput,
  GitCommitResult,
  GitGutterView,
  GitTrustPreview,
  GitTrustRecord,
  GitWriteState,
  IndexReport,
  IndexStatus,
  LanguageServerStatus,
  LanguageServerUpdate,
  LocalDataStatus,
  ManualStart,
  MediaOpenResult,
  MemoryClear,
  MemoryClearReport,
  MemoryDeleteReport,
  MemoryEntryRecord,
  MemoryEntryView,
  MemoryExportResult,
  MemoryImportBatchView,
  MemoryImportOptions,
  MemoryImportPreview,
  MemoryImportResult,
  MemoryImportUndoOutcome,
  MemoryInput,
  MemoryOverview,
  MemoryPatch,
  MemoryProposalRecord,
  MemoryReviewDecision,
  MemoryReviewOutcome,
  MemoryScope,
  MemorySettings,
  MemorySettingsUpdate,
  ProjectSummary,
  PruneReport,
  RetentionPolicy,
  RepeatedQuery,
  ReplacePlan,
  ReplaceOutcome,
  ReplacePrepareRequest,
  ApplyCommitRequest,
  RunPlan,
  RunPlanView,
  SavedFile,
  SavedFolder,
  SessionRead,
  SessionReadRequest,
  SessionSearchRequest,
  SessionSearchResponse,
  StartupStatus,
  TerminalCommand,
  TerminalEvent,
  TerminalInfo,
  TerminalOpenRequest,
  TerminalResult,
  TestCancelResult,
  TestCatalogReport,
  TestRunInfo,
  TestRunRecord,
  TestRunRequest,
  TestServiceEvent,
  TestWatchInfo,
  TestWatchStopResult,
  SearchRequest,
  SearchResponse,
  SearchStatus,
  Capabilities,
  Payload,
  SessionInfo,
  PathSelectionToken,
  SkillCreateRequest,
  SkillDeleteRequest,
  SkillDetail,
  SkillExportRequest,
  SkillExportResult,
  SkillImportPreview,
  SkillImportPreviewRequest,
  SkillImportRequest,
  SkillPreview,
  SkillRootRecord,
  SkillRootScope,
  SkillRootsUpdateRequest,
  SkillSetEnabledRequest,
  SkillTrustCurrentEntry,
  SkillUpdateRequest,
  SkillsOverview,
  SourceContent,
  Story,
  StoryComparison,
  StructureOverview,
  SymbolContext,
  UcmNode,
  OmniModelStatus,
  OmniRuntimeSettings,
  OmniRuntimeStatus,
  ScreenCapture,
  VoiceAudio,
  VoiceCaptureInfo,
  BackgroundRead,
  CameraCapture,
  CameraDevice,
  CameraLiveEvent,
  ComputerCapabilities,
  VoiceRoutine,
  FastVoiceStatus,
  Schedule,
  ScheduleFired,
  VoiceIdEnrollment,
  VoiceIdStatus,
  VoiceInputDevice,
  VoiceLiveEvent,
  VoiceOutcome,
  VoicePhase,
  VoiceRecordingLevel,
  VoiceSettings,
  VoiceSpeakRequest,
  VoiceStatus,
  TinyAsrStatus,
  VoiceTranscript,
  McpServerInput,
  McpServerView,
  McpTestResult,
  WebSettings,
  WebStatus,
} from './types'

export function openProject(path: string): Promise<ProjectSummary> {
  return invoke<ProjectSummary>('open_project', { path })
}

export function startManual(request: ManualStart): Promise<SessionInfo> {
  return invoke<SessionInfo>('start_manual', { request })
}

export function getRunPlan(): Promise<RunPlanView> {
  return invoke<RunPlanView>('get_run_plan')
}

export function saveRunPlan(plan: RunPlan): Promise<RunPlanView> {
  return invoke<RunPlanView>('save_run_plan', { plan })
}

export function confirmRunPlan(): Promise<RunPlanView> {
  return invoke<RunPlanView>('confirm_run_plan')
}

export function startPlan(): Promise<SessionInfo> {
  return invoke<SessionInfo>('start_plan')
}

export function getSessionStatus(): Promise<SessionInfo | null> {
  return invoke<SessionInfo | null>('session_status')
}

export function getCapabilities(): Promise<Capabilities> {
  return invoke<Capabilities>('capabilities')
}

export function getSessionLogs(nodeId: string): Promise<string[]> {
  return invoke<string[]>('session_logs', { nodeId })
}

export function runTerminalCommand(
  request: TerminalCommand,
): Promise<TerminalResult> {
  return invoke<TerminalResult>('run_terminal_command', { request })
}

export function getStartupStatus(): Promise<StartupStatus> {
  return invoke<StartupStatus>('startup_status')
}

export function restartSessionNode(nodeId: string): Promise<void> {
  return invoke<void>('restart_node', { nodeId })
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

export function getRepeatedQueries(actionId: string): Promise<RepeatedQuery[]> {
  return invoke<RepeatedQuery[]>('repeated_queries', { actionId })
}

export function compareStories(
  beforeId: string,
  afterId: string,
): Promise<StoryComparison | null> {
  return invoke<StoryComparison | null>('compare_stories', { beforeId, afterId })
}

export function readSource(path: string): Promise<SourceContent> {
  return invoke<SourceContent>('read_source', { path })
}

export function readFile(path: string): Promise<SourceContent> {
  return invoke<SourceContent>('read_file', { path })
}

export function writeFile(request: FileWriteRequest): Promise<SavedFile> {
  return invoke<SavedFile>('write_file', { request })
}

export function deleteFile(path: string, expectedHash: string): Promise<void> {
  return invoke<void>('delete_file', { path, expectedHash })
}

export function renameFile(
  from: string,
  to: string,
  expectedHash: string,
): Promise<SavedFile> {
  return invoke<SavedFile>('rename_file', { from, to, expectedHash })
}

export function createFolder(path: string): Promise<SavedFolder> {
  return invoke<SavedFolder>('create_folder', { path })
}

export function renameFolder(from: string, to: string): Promise<SavedFolder> {
  return invoke<SavedFolder>('rename_folder', { from, to })
}

export function deleteFolder(path: string): Promise<void> {
  return invoke<void>('delete_folder', { path })
}

export function setValuesMode(enabled: boolean): Promise<SessionInfo> {
  return invoke<SessionInfo>('set_values_mode', { enabled })
}

export function getNodeTracing(): Promise<boolean> {
  return invoke<boolean>('node_tracing_enabled')
}

export function setNodeTracing(enabled: boolean): Promise<boolean> {
  return invoke<boolean>('set_node_tracing_enabled', { enabled })
}

export function getPythonTracing(): Promise<boolean> {
  return invoke<boolean>('python_tracing_enabled')
}

export function setPythonTracing(enabled: boolean): Promise<boolean> {
  return invoke<boolean>('set_python_tracing_enabled', { enabled })
}

export type StoryExportStatus = {
  enabled: boolean
  listening: boolean
  url: string | null
  key: string | null
  keyPersisted: boolean
  projectRoot: string | null
  dataDir: string
  config: string | null
}

export function getStoryExport(): Promise<StoryExportStatus> {
  return invoke<StoryExportStatus>('story_export_status')
}

export function setStoryExport(enabled: boolean): Promise<StoryExportStatus> {
  return invoke<StoryExportStatus>('set_story_export_enabled', { enabled })
}

export function rotateStoryExportKey(): Promise<StoryExportStatus> {
  return invoke<StoryExportStatus>('rotate_story_export_key')
}

export function readPayload(hash: string): Promise<Payload | null> {
  return invoke<Payload | null>('read_payload', { hash })
}

export function openValidatedLink(url: string): Promise<void> {
  return invoke<void>('open_validated_link', { url })
}

export function getLaunchProjectPath(): Promise<string | null> {
  return invoke<string | null>('launch_project_path')
}

/** Whether this start was `elucid --voice`. Answers yes once. */
export function takeLaunchVoice(): Promise<boolean> {
  return invoke<boolean>('take_launch_voice')
}

/** A later `elucid --voice`, for example from a desktop shortcut. */
export function onVoiceModeRequest(handler: () => void): Promise<() => void> {
  return listen('voice-mode-request', () => handler())
}

export function clearLaunchProjectPath(): Promise<void> {
  return invoke<void>('clear_launch_project_path')
}

/// macOS "Open with" / dropped folder: the backend emits this while running.
export function onProjectOpenRequest(handler: (path: string) => void): Promise<UnlistenFn> {
  return listen<string>('project-open-request', (event) => handler(event.payload))
}

export function openExternal(url: string): Promise<void> {
  return invoke<void>('open_external', { url })
}
export function openDocumentationUrl(url: string): Promise<void> {
  return invoke<void>('open_documentation_url', { url })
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

export function getEditorLspDiagnostics(
  serverId?: string,
): Promise<EditorLspDiagnosticSnapshot[]> {
  return invoke<EditorLspDiagnosticSnapshot[]>('editor_lsp_diagnostics', {
    serverId: serverId ?? null,
  })
}

export function startEditorLsp(serverId: string): Promise<void> {
  return invoke<void>('editor_lsp_start', { serverId })
}

export function setEditorLspTrust(
  serverId: string,
  decision: EditorLspTrustDecision,
): Promise<void> {
  return invoke<void>('editor_lsp_set_trust', { serverId, decision })
}

export function sendEditorLspCommand(
  serverId: string,
  command: EditorLspCommand,
): Promise<void> {
  return invoke<void>('editor_lsp_command', { serverId, command })
}

export function stopEditorLsp(serverId: string): Promise<void> {
  return invoke<void>('editor_lsp_stop', { serverId })
}

export async function subscribeEditorLsp(
  onEvent: (event: EditorLspEventEnvelope) => void,
): Promise<void> {
  const channel = new Channel<EditorLspEventEnvelope>()
  channel.onmessage = onEvent
  await invoke<void>('editor_lsp_subscribe', { channel })
}

export function localDataStatus(): Promise<LocalDataStatus> {
  return invoke('local_data_status')
}

export function purgeRawCheckpoints(): Promise<number> {
  return invoke('purge_raw_checkpoints')
}

export function replacePrepare(
  request: ReplacePrepareRequest,
): Promise<ReplacePlan> {
  return invoke('replace_prepare', { request })
}

export function replaceApply(planId: string): Promise<ApplyCommitRequest> {
  return invoke('replace_apply', { planId })
}

export function workspaceConfirmReplace(
  applyId: string,
  generation: number,
  dirtyPaths: string[],
): Promise<ReplaceOutcome> {
  return invoke('workspace_confirm_replace', { applyId, generation, dirtyPaths })
}

export function replaceCancel(applyId: string): Promise<void> {
  return invoke('replace_cancel', { applyId })
}

export function replaceUndo(planId: string): Promise<Record<string, string>> {
  return invoke('replace_undo', { planId })
}

export function gitTrustPreview(): Promise<GitTrustPreview> {
  return invoke('git_trust_preview')
}

export function gitTrustGrant(preview: GitTrustPreview): Promise<GitTrustRecord> {
  return invoke('git_trust_grant', { preview })
}

export function gitTrustRevoke(): Promise<boolean> {
  return invoke('git_trust_revoke')
}

export function gitStatus(): Promise<GitCommandOutput> {
  return invoke('git_status')
}

export function gitDiff(path: string, cached: boolean): Promise<GitCommandOutput> {
  return invoke('git_diff', { path, cached })
}

export function gitGutter(
  path: string,
  documentVersion: number,
  savedHash: string,
): Promise<GitGutterView> {
  return invoke('git_gutter', { path, documentVersion, savedHash })
}

export function gitWriteState(): Promise<GitWriteState> {
  return invoke('git_write_state')
}

export function gitWriteGrant(): Promise<void> {
  return invoke('git_write_grant')
}

export function gitStage(token: string, paths: string[]): Promise<void> {
  return invoke('git_stage', { token, paths })
}

export function gitUnstage(token: string, paths: string[]): Promise<void> {
  return invoke('git_unstage', { token, paths })
}

export function gitApplyHunk(
  token: string,
  path: string,
  hunk: string,
  staged: boolean,
): Promise<void> {
  return invoke('git_apply_hunk', { token, path, hunk, staged })
}

export function gitCommit(
  token: string,
  message: string,
  identity: { name: string | null; email: string | null },
): Promise<GitCommitResult> {
  return invoke('git_commit', { token, message, identity })
}

export function mediaOpen(path: string): Promise<MediaOpenResult> {
  return invoke('media_open', { path })
}

export function mediaRead(token: string): Promise<number[]> {
  return invoke('media_read', { token })
}

export function mediaRevoke(token: string): Promise<boolean> {
  return invoke('media_revoke', { token })
}

export function mediaRevokeProject(): Promise<number> {
  return invoke('media_revoke_project')
}

export function workspaceSnapshotList(): Promise<WorkspaceSnapshotSummary[]> {
  return invoke('workspace_snapshot_list')
}

export function workspaceSnapshotLoad(
  snapshotId: string,
  generation: number,
): Promise<WorkspaceSnapshotV1> {
  return invoke('workspace_snapshot_load', { snapshotId, generation })
}

export function workspaceSnapshotSave(
  generation: number,
  snapshot: WorkspaceSnapshotV1,
): Promise<string> {
  return invoke('workspace_snapshot_save', { generation, snapshot })
}

export function workspaceSnapshotForget(
  snapshotId: string,
  generation: number,
): Promise<boolean> {
  return invoke('workspace_snapshot_forget', { snapshotId, generation })
}

export function workspaceSnapshotForgetGlobal(snapshotId: string): Promise<boolean> {
  return invoke('workspace_snapshot_forget_global', { snapshotId })
}

export function workspaceSnapshotPurge(generation: number): Promise<number> {
  return invoke('workspace_snapshot_purge', { generation })
}

export function workspaceReportDirty(
  generation: number,
  dirtyPaths: string[],
): Promise<void> {
  return invoke('workspace_report_dirty', { generation, dirtyPaths })
}

export function workspaceBeginDirtyProbe(
  generation: number,
  paths: string[],
): Promise<WorkspaceDirtyProbe> {
  return invoke('workspace_begin_dirty_probe', { generation, paths })
}

export function workspaceDirtyProbeResponse(
  response: WorkspaceDirtyProbeResponse,
): Promise<void> {
  return invoke('workspace_dirty_probe_response', { response })
}

export function workspaceExpireDirtyProbe(requestId: string): Promise<void> {
  return invoke('workspace_expire_dirty_probe', { requestId })
}

export function workspacePreferences(): Promise<WorkspacePreferences> {
  return invoke('workspace_preferences')
}

export function workspaceSetPreferences(
  preferences: WorkspacePreferences,
): Promise<WorkspacePurgeReport> {
  return invoke('workspace_set_preferences', { preferences })
}

export async function subscribeWorkspace(
  onEvent: (event: WorkspaceEventEnvelope) => void,
): Promise<void> {
  const channel = new Channel<WorkspaceEventEnvelope>()
  channel.onmessage = onEvent
  await invoke<void>('workspace_subscribe', { channel })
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

export function getVoiceStatus(): Promise<VoiceStatus> {
  return invoke<VoiceStatus>('voice_status')
}

export function setVoiceSettings(settings: VoiceSettings): Promise<VoiceStatus> {
  return invoke<VoiceStatus>('voice_set_settings', { settings })
}

export function getVoiceDevices(
  backend?: string,
): Promise<VoiceInputDevice[]> {
  return backend
    ? invoke<VoiceInputDevice[]>('voice_devices', { backend })
    : invoke<VoiceInputDevice[]>('voice_devices')
}

export function startVoiceRecording(
  consentRemote: boolean,
): Promise<VoiceCaptureInfo> {
  return invoke<VoiceCaptureInfo>('voice_start_recording', { consentRemote })
}

export function stopVoiceRecording(): Promise<VoiceTranscript> {
  return invoke<VoiceTranscript>('voice_stop_recording')
}

export function getVoiceRecordingLevel(): Promise<VoiceRecordingLevel> {
  return invoke<VoiceRecordingLevel>('voice_recording_level')
}

export function cancelVoiceRecording(): Promise<void> {
  return invoke<void>('voice_cancel_recording')
}

export function speakText(request: VoiceSpeakRequest): Promise<VoiceAudio> {
  return invoke<VoiceAudio>('voice_speak', { request })
}

/** Start a hands-free conversation. Events come until it is stopped. */
export async function startVoiceLive(
  consentRemote: boolean,
  onEvent: (event: VoiceLiveEvent) => void,
): Promise<void> {
  const channel = new Channel<VoiceLiveEvent>()
  channel.onmessage = onEvent
  await invoke<void>('voice_live_start', { consentRemote, channel })
}

export function stopVoiceLive(): Promise<void> {
  return invoke<void>('voice_live_stop')
}

export function setVoicePhase(phase: VoicePhase): Promise<void> {
  return invoke<void>('voice_live_phase', { phase })
}

/** Turn the microphone off and on without ending the conversation. */
export function muteVoiceLive(muted: boolean): Promise<void> {
  return invoke<void>('voice_live_mute', { muted })
}

/** Read one more piece of a reply. `more`: the reply is not complete yet. */
export function sayVoiceLive(
  text: string,
  language: string | null,
  more: boolean,
): Promise<void> {
  return invoke<void>('voice_live_say', { text, language, more })
}

export function hushVoiceLive(): Promise<void> {
  return invoke<void>('voice_live_hush')
}

/** A typed command, with the same shortcuts as a spoken one. */
export function runTypedCommand(text: string): Promise<VoiceOutcome> {
  return invoke<VoiceOutcome>('voice_typed', { text })
}

export function getVoiceIdStatus(): Promise<VoiceIdStatus> {
  return invoke<VoiceIdStatus>('voice_id_status')
}

export function prepareVoiceIdModel(): Promise<VoiceIdStatus> {
  return invoke<VoiceIdStatus>('prepare_voice_id_model')
}

export function startVoiceIdEnrollment(): Promise<void> {
  return invoke<void>('voice_id_enroll_start')
}

export function finishVoiceIdEnrollment(): Promise<VoiceIdEnrollment> {
  return invoke<VoiceIdEnrollment>('voice_id_enroll_finish')
}

export function cancelVoiceIdEnrollment(): Promise<void> {
  return invoke<void>('voice_id_enroll_cancel')
}

export function resetVoiceId(): Promise<VoiceIdStatus> {
  return invoke<VoiceIdStatus>('voice_id_reset')
}

export function setVoiceIdEnabled(enabled: boolean): Promise<VoiceIdStatus> {
  return invoke<VoiceIdStatus>('voice_id_set_enabled', { enabled })
}

export function listSchedules(): Promise<Schedule[]> {
  return invoke<Schedule[]>('list_schedules')
}

export function removeSchedule(id: string): Promise<boolean> {
  return invoke<boolean>('remove_schedule', { id })
}

/** Read a page or search for something for a spoken question. */
export function backgroundRead(request: string): Promise<BackgroundRead> {
  return invoke<BackgroundRead>('voice_background_read', { request })
}

export function onScheduleFired(handler: (fired: ScheduleFired) => void): Promise<() => void> {
  return listen<ScheduleFired>('voice-schedule-fired', (event) => handler(event.payload))
}

export function getFastVoiceStatus(): Promise<FastVoiceStatus> {
  return invoke<FastVoiceStatus>('fast_voice_status')
}

export function prepareFastVoice(): Promise<FastVoiceStatus> {
  return invoke<FastVoiceStatus>('prepare_fast_voice')
}

export function applyFastVoice(on: boolean): Promise<VoiceStatus> {
  return invoke<VoiceStatus>('use_fast_voice', { on })
}

export function getOmniModelStatus(): Promise<OmniModelStatus> {
  return invoke<OmniModelStatus>('omni_model_status')
}

export function prepareOmniModel(): Promise<OmniModelStatus> {
  return invoke<OmniModelStatus>('prepare_omni_model')
}

export function applyOmniModelDirectory(path: string): Promise<OmniModelStatus> {
  return invoke<OmniModelStatus>('use_omni_model_directory', { path })
}

export function setOmniQuant(quant: string): Promise<OmniModelStatus> {
  return invoke<OmniModelStatus>('set_omni_quant', { quant })
}

export function getSystemHardware(): Promise<SystemHardware> {
  return invoke<SystemHardware>('system_hardware')
}

export function getOmniRuntimeSettings(): Promise<OmniRuntimeSettings> {
  return invoke<OmniRuntimeSettings>('omni_runtime_settings')
}

export function setOmniRuntimeSettings(
  settings: OmniRuntimeSettings,
): Promise<OmniRuntimeSettings> {
  return invoke<OmniRuntimeSettings>('set_omni_runtime_settings', { settings })
}

export function getOmniRuntimeStatus(): Promise<OmniRuntimeStatus> {
  return invoke<OmniRuntimeStatus>('omni_runtime_status')
}

export function startOmniRuntime(): Promise<OmniRuntimeStatus> {
  return invoke<OmniRuntimeStatus>('omni_runtime_start')
}

export function stopOmniRuntime(): Promise<OmniRuntimeStatus> {
  return invoke<OmniRuntimeStatus>('omni_runtime_stop')
}

export function applyOmniForVoice(): Promise<VoiceStatus> {
  return invoke<VoiceStatus>('omni_use_for_voice')
}

export function getTinyAsrStatus(): Promise<TinyAsrStatus> {
  return invoke<TinyAsrStatus>('tinyasr_status')
}

export function prepareTinyAsrModel(pack?: string | null): Promise<TinyAsrStatus> {
  return invoke<TinyAsrStatus>('prepare_tinyasr_model', { pack: pack ?? null })
}

export function applyTinyAsrForVoice(): Promise<VoiceStatus> {
  return invoke<VoiceStatus>('tinyasr_use_for_voice')
}

export function captureScreen(): Promise<ScreenCapture> {
  return invoke<ScreenCapture>('voice_capture_screen')
}

export function getApiWorkspace(): Promise<ApiWorkspaceView> {
  return invoke<ApiWorkspaceView>('api_workspace')
}

export function saveApiWorkspace(
  input: ApiWorkspaceSaveInput,
): Promise<ApiWorkspaceView> {
  return invoke<ApiWorkspaceView>('api_save_workspace', { input })
}

export function setApiSecret(
  name: string,
  value: string,
): Promise<ApiSecretStatus> {
  return invoke<ApiSecretStatus>('api_set_secret', { name, value })
}

export function clearApiSecret(name: string): Promise<ApiSecretStatus> {
  return invoke<ApiSecretStatus>('api_clear_secret', { name })
}

export function prepareApiRequest(
  input: ApiPrepareInput,
): Promise<ApiPreparedView> {
  return invoke<ApiPreparedView>('api_prepare_request', { input })
}

export function approveApiPrepared(
  preparedId: string,
): Promise<ApiPreparedView> {
  return invoke<ApiPreparedView>('api_approve_prepared', { preparedId })
}

export function executeApiPrepared(
  preparedId: string,
): Promise<ApiHttpResponse> {
  return invoke<ApiHttpResponse>('api_execute_prepared', { preparedId })
}

export function runApiPrepared(input: ApiRunInput): Promise<ApiRunResult> {
  return invoke<ApiRunResult>('api_run_prepared', { input })
}

export function importApiCurl(command: string): Promise<ApiRequestImport> {
  return invoke<ApiRequestImport>('api_import_curl', { command })
}

export function importApiPostman(path: string): Promise<ApiRequestImport> {
  return invoke<ApiRequestImport>('api_import_postman', { path })
}

export function getApiHistory(): Promise<ApiHistoryEntry[]> {
  return invoke<ApiHistoryEntry[]>('api_history')
}

export function clearApiHistory(): Promise<ApiHistoryEntry[]> {
  return invoke<ApiHistoryEntry[]>('api_clear_history')
}

export function getApiTrustedOrigins(): Promise<ApiOriginGrant[]> {
  return invoke<ApiOriginGrant[]>('api_trusted_origins')
}

export function revokeApiOrigin(origin: string): Promise<ApiOriginGrant[]> {
  return invoke<ApiOriginGrant[]>('api_revoke_origin', { origin })
}

export function getApiSpecView(path: string): Promise<ApiSpecView> {
  return invoke<ApiSpecView>('api_spec_view', { path })
}

export function importOpenApi(path: string): Promise<ApiOpenApiImport> {
  return invoke<ApiOpenApiImport>('api_import_openapi', { path })
}

export function getWebStatus(): Promise<WebStatus> {
  return invoke<WebStatus>('web_status')
}

export function setWebSettings(settings: WebSettings): Promise<WebStatus> {
  return invoke<WebStatus>('set_web_settings', { settings })
}

export function getMcpServers(): Promise<McpServerView[]> {
  return invoke<McpServerView[]>('mcp_servers')
}

export function saveMcpServer(input: McpServerInput): Promise<McpServerView> {
  return invoke<McpServerView>('mcp_save_server', { input })
}

export function removeMcpServer(id: string): Promise<McpServerView[]> {
  return invoke<McpServerView[]>('mcp_remove_server', { id })
}

export function setMcpServerEnabled(
  id: string,
  enabled: boolean,
): Promise<McpServerView> {
  return invoke<McpServerView>('mcp_set_enabled', { id, enabled })
}

export function testMcpServer(id: string): Promise<McpTestResult> {
  return invoke<McpTestResult>('mcp_test_server', { id })
}

export function approveMcpServer(id: string): Promise<McpServerView> {
  return invoke<McpServerView>('mcp_approve_server', { id })
}

export function getAiProviders(): Promise<AiProvider[]> {
  return invoke<AiProvider[]>('ai_providers')
}

export function saveAiProvider(input: AiProviderInput): Promise<AiProvider> {
  return invoke<AiProvider>('ai_save_provider', { input })
}

export function deleteAiProvider(id: string): Promise<boolean> {
  return invoke<boolean>('ai_delete_provider', { id })
}

export function setDefaultAiProvider(id: string): Promise<void> {
  return invoke<void>('ai_set_default_provider', { id })
}

export function setAiKey(id: string, key: string): Promise<AiKeyStatus> {
  return invoke<AiKeyStatus>('ai_set_key', { id, key })
}

export function clearAiKey(id: string): Promise<AiKeyStatus> {
  return invoke<AiKeyStatus>('ai_clear_key', { id })
}

export function testAiProvider(id: string): Promise<string> {
  return invoke<string>('ai_test_provider', { id })
}

export function listAiModels(id: string): Promise<string[]> {
  return invoke<string[]>('ai_list_models', { id })
}

export function aiPreview(
  request: AiPreviewRequest,
  profileId: string | null,
): Promise<AiPreview> {
  return invoke<AiPreview>('ai_preview', { request, profileId })
}

export function getAiHistory(): Promise<AiAnswer[]> {
  return invoke<AiAnswer[]>('ai_history')
}

export function deleteAiAnswer(id: string): Promise<boolean> {
  return invoke<boolean>('ai_delete_answer', { id })
}

export function clearAiHistory(): Promise<number> {
  return invoke<number>('ai_clear_history')
}

export function cancelAi(): Promise<void> {
  return invoke<void>('ai_cancel')
}

export async function explainWithAi(
  request: AiExplainRequest,
  onEvent: (event: AiStreamEvent) => void,
): Promise<void> {
  const channel = new Channel<AiStreamEvent>()
  channel.onmessage = onEvent
  await invoke<void>('ai_explain', { request, channel })
}

export type CodeCompletionStatus = {
  available: boolean
  providerId: string | null
  providerName: string | null
  model: string | null
  message: string | null
}

export type CodeCompletionRequest = {
  path: string
  prefix: string
  suffix: string
  language: string | null
}

export type CodeCompletionView = {
  requestId: number
  text: string
  model: string | null
  cancelled: boolean
  unavailable: string | null
}

export function getCodeCompletionStatus(): Promise<CodeCompletionStatus> {
  return invoke<CodeCompletionStatus>('code_completion_status')
}

export function codeComplete(
  requestId: number,
  request: CodeCompletionRequest,
): Promise<CodeCompletionView> {
  return invoke<CodeCompletionView>('code_complete', { requestId, request })
}

export function cancelCodeCompletion(): Promise<void> {
  return invoke<void>('code_completion_cancel')
}

export function getRetentionPolicy(): Promise<RetentionPolicy> {
  return invoke<RetentionPolicy>('retention_policy')
}

export function setRetentionPolicy(
  policy: RetentionPolicy,
): Promise<RetentionPolicy> {
  return invoke<RetentionPolicy>('set_retention_policy', { policy })
}

export function getEvidenceUsage(): Promise<EvidenceUsage> {
  return invoke<EvidenceUsage>('evidence_usage')
}

export function pruneEvidence(): Promise<PruneReport> {
  return invoke<PruneReport>('prune_evidence')
}

export function deleteAllEvidence(includePinned: boolean): Promise<void> {
  return invoke<void>('delete_all_evidence', { includePinned })
}

export function getDiagnostics(): Promise<Diagnostics> {
  return invoke<Diagnostics>('diagnostics')
}


export async function openTerminal(
  request: TerminalOpenRequest,
  onEvent: (event: TerminalEvent) => void,
): Promise<TerminalInfo> {
  const channel = new Channel<TerminalEvent>()
  channel.onmessage = onEvent
  return invoke<TerminalInfo>('open_terminal', { request, channel })
}

export function writeTerminal(terminalId: string, data: string): Promise<void> {
  return invoke<void>('write_terminal', { terminalId, data })
}

export function resizeTerminal(
  terminalId: string,
  cols: number,
  rows: number,
): Promise<void> {
  return invoke<void>('resize_terminal', { terminalId, cols, rows })
}

export function closeTerminal(terminalId: string): Promise<void> {
  return invoke<void>('close_terminal', { terminalId })
}


export function resolveAttachments(
  sessionId: string,
  requests: AgentAttachmentRequest[],
): Promise<AgentContextItem[]> {
  return invoke('resolve_attachments', { sessionId, requests })
}

/** Masked, bounded text for one Story or Story step. Sends nothing. */
export function agentStoryContext(
  actionId: string,
  stepId: string | null,
): Promise<AgentContextItem> {
  return invoke('agent_story_context', { actionId, stepId })
}

export function previewAttachments(
  sessionId: string,
  requests: AgentAttachmentRequest[],
): Promise<AgentContextPreview> {
  return invoke('preview_attachments', { sessionId, requests })
}

export function patchFile(request: PatchFileRequest): Promise<AgentChangeSetView> {
  return invoke('patch_file', { request })
}

export function agentDecideChangeSet(
  callId: string,
  decision: AgentChangeSetDecision,
): Promise<AgentChangeSetDecisionOutcome> {
  return invoke('agent_decide_change_set', { callId, decision })
}

export function workspaceConfirmApply(
  applyId: string,
  generation: number,
  dirtyPaths: string[],
): Promise<AgentChangeSetResult> {
  return invoke('workspace_confirm_apply', { applyId, generation, dirtyPaths })
}

export function workspaceCancelApply(applyId: string): Promise<AgentChangeSetResult> {
  return invoke('workspace_cancel_apply', { applyId })
}

export function getAgentSessions(): Promise<AgentSessionView[]> {
  return invoke<AgentSessionView[]>('agent_sessions')
}

export function getAgentSession(sessionId: string): Promise<AgentSessionDetail> {
  return invoke<AgentSessionDetail>('agent_session', { sessionId })
}

export function createAgentSession(mode: AgentMode): Promise<AgentSessionView> {
  return invoke<AgentSessionView>('agent_create_session', {
    request: { mode },
  })
}

export function setAgentMode(
  sessionId: string,
  mode: AgentMode,
): Promise<AgentSessionView> {
  return invoke<AgentSessionView>('agent_set_mode', { sessionId, mode })
}

export function setAgentPermissionMode(
  sessionId: string,
  permissionMode: AgentPermissionMode,
): Promise<AgentSessionView> {
  return invoke<AgentSessionView>('agent_set_permission_mode', {
    sessionId,
    permissionMode,
  })
}

export type ProjectActionView = {
  id: string
  name: string
  command: string
  icon: string
  previewUrl: string | null
}

export type ProjectConfigView = {
  path: string
  exists: boolean
  error: string | null
  actions: ProjectActionView[]
  defaultPermissionMode: AgentPermissionMode | null
}

export type ProjectActionRunView = {
  actionId: string
  name: string
  success: boolean
  exitCode: number | null
  timedOut: boolean
  stdout: string
  stderr: string
  stdoutTruncated: boolean
  stderrTruncated: boolean
  durationMs: number
  previewUrl: string | null
}

export function getProjectConfig(): Promise<ProjectConfigView> {
  return invoke<ProjectConfigView>('project_config')
}

export function runProjectAction(
  actionId: string,
): Promise<ProjectActionRunView> {
  return invoke<ProjectActionRunView>('run_project_action', { actionId })
}

export function deleteAgentSession(sessionId: string): Promise<boolean> {
  return invoke<boolean>('agent_delete_session', { sessionId })
}

export async function sendAgentMessage(
  request: AgentSendRequest,
  onEvent: (event: AgentStreamEvent) => void,
): Promise<void> {
  const channel = new Channel<AgentStreamEvent>()
  channel.onmessage = onEvent
  await invoke<void>('agent_send', { request, channel })
}

/** A session for voice mode. It needs no open project. */
export function createVoiceSession(): Promise<AgentSessionView> {
  return invoke<AgentSessionView>('agent_create_voice_session')
}

export async function sendVoiceMessage(
  request: AgentSendRequest,
  onEvent: (event: AgentStreamEvent) => void,
): Promise<void> {
  const channel = new Channel<AgentStreamEvent>()
  channel.onmessage = onEvent
  await invoke<void>('agent_send_voice', { request, channel })
}

export function approveAgentTool(
  callId: string,
  decision: AgentApprovalDecision,
): Promise<void> {
  return invoke<void>('agent_approve', { callId, decision })
}

/** Approves the pending command and allows the exact same call for this session. */
export function allowAgentCommandForSession(
  callId: string,
): Promise<SessionCommandRule> {
  return invoke<SessionCommandRule>('agent_allow_command_for_session', { callId })
}

export function getAgentSessionCommandRules(
  sessionId: string,
): Promise<SessionCommandRule[]> {
  return invoke<SessionCommandRule[]>('agent_session_command_rules', { sessionId })
}

export function revokeAgentSessionCommandRule(
  sessionId: string,
  ruleId: string,
): Promise<boolean> {
  return invoke<boolean>('agent_revoke_session_command_rule', { sessionId, ruleId })
}

export function getAgentSandboxStatus(): Promise<AgentSandboxStatus> {
  return invoke<AgentSandboxStatus>('agent_sandbox_status')
}

export function cancelAgent(sessionId?: string): Promise<void> {
  return invoke<void>('agent_cancel', sessionId ? { sessionId } : {})
}

export function applyAgentWorkspace(sessionId: string): Promise<string[]> {
  return invoke<string[]>('agent_apply_workspace', { sessionId })
}


export function restoreAgentFileChange(
  changeId: string,
): Promise<AgentFileChangeView> {
  return invoke<AgentFileChangeView>('agent_restore_file_change', {
    changeId,
  })
}

export function restoreAgentSessionChanges(
  sessionId: string,
): Promise<AgentFileChangeView[]> {
  return invoke<AgentFileChangeView[]>('agent_restore_session_changes', {
    sessionId,
  })
}

export function testDiscover(refresh: boolean): Promise<TestCatalogReport> {
  return invoke<TestCatalogReport>('test_discover', { refresh })
}

export function testStartRun(
  request: TestRunRequest,
  onEvent: (event: TestServiceEvent) => void,
): Promise<TestRunInfo> {
  const channel = new Channel<TestServiceEvent>()
  channel.onmessage = onEvent
  return invoke<TestRunInfo>('test_start_run', { request, channel })
}

export function testCancelRun(runId: string): Promise<TestCancelResult> {
  return invoke<TestCancelResult>('test_cancel_run', { runId })
}

export function testStartWatch(
  request: TestRunRequest,
  onEvent: (event: TestServiceEvent) => void,
): Promise<TestWatchInfo> {
  const channel = new Channel<TestServiceEvent>()
  channel.onmessage = onEvent
  return invoke<TestWatchInfo>('test_start_watch', { request, channel })
}

export function testStopWatch(watchId: string): Promise<TestWatchStopResult> {
  return invoke<TestWatchStopResult>('test_stop_watch', { watchId })
}

export function testRecentRuns(): Promise<TestRunInfo[]> {
  return invoke<TestRunInfo[]>('test_recent_runs')
}

export function testResults(
  runId?: string | null,
): Promise<TestRunRecord | null> {
  return invoke<TestRunRecord | null>('test_results', {
    runId: runId ?? null,
  })
}

// Phase 3 skills commands. Paths never cross the wire from the webview: picker
// commands return opaque, purpose-bound tokens and the data commands accept
// only those tokens. Digests, trust, validation and scan results are always
// engine results; the UI sends them back unchanged.
export function skillsOverview(): Promise<SkillsOverview> {
  return invoke<SkillsOverview>('skills_overview')
}

export function skillsSetMaster(enabled: boolean): Promise<SkillsOverview> {
  return invoke<SkillsOverview>('skills_set_master', { enabled })
}

export function skillDetail(key: string): Promise<SkillDetail> {
  return invoke<SkillDetail>('skill_detail', { key })
}

export function skillPreview(key: string): Promise<SkillPreview> {
  return invoke<SkillPreview>('skill_preview', { key })
}

export function skillSetEnabled(
  request: SkillSetEnabledRequest,
): Promise<SkillsOverview> {
  return invoke<SkillsOverview>('skill_set_enabled', {
    key: request.key,
    enabled: request.enabled,
    expectedManifestDigest: request.expectedManifestDigest,
  })
}

export function skillReload(): Promise<SkillsOverview> {
  return invoke<SkillsOverview>('skill_reload')
}

export function skillImportPreview(
  request: SkillImportPreviewRequest,
): Promise<SkillImportPreview> {
  return invoke<SkillImportPreview>('skill_import_preview', {
    sourceToken: request.sourceToken,
    destination: request.destination,
  })
}

export function skillImport(
  request: SkillImportRequest,
): Promise<SkillsOverview> {
  return invoke<SkillsOverview>('skill_import', {
    reviewToken: request.reviewToken,
    expectedDigest: request.expectedDigest,
    destination: request.destination,
  })
}

export function skillExport(
  request: SkillExportRequest,
): Promise<SkillExportResult> {
  if (request.acknowledge) {
    return invoke<SkillExportResult>('skill_export', {
      key: request.key,
      reviewToken: request.reviewToken,
      acknowledge: true,
    })
  }
  return invoke<SkillExportResult>('skill_export', {
    key: request.key,
    destinationToken: request.destinationToken,
    acknowledge: false,
  })
}

export function skillCreate(
  request: SkillCreateRequest,
): Promise<SkillsOverview> {
  return invoke<SkillsOverview>('skill_create', {
    scope: request.scope,
    content: request.content,
    enable: request.enable,
  })
}

export function skillUpdate(
  request: SkillUpdateRequest,
): Promise<SkillsOverview> {
  return invoke<SkillsOverview>('skill_update', {
    key: request.key,
    content: request.content,
    expectedManifestDigest: request.expectedManifestDigest,
    enable: request.enable,
  })
}

export function skillDelete(
  request: SkillDeleteRequest,
): Promise<SkillsOverview> {
  return invoke<SkillsOverview>('skill_delete', {
    key: request.key,
    expectedManifestDigest: request.expectedManifestDigest,
  })
}

export function skillRoots(): Promise<SkillRootRecord[]> {
  return invoke<SkillRootRecord[]>('skill_roots')
}

export function skillRootsUpdate(
  request: SkillRootsUpdateRequest,
): Promise<SkillsOverview> {
  return invoke<SkillsOverview>('skill_roots_update', { ...request })
}

export function skillTrustCurrent(
  entries: SkillTrustCurrentEntry[],
): Promise<SkillsOverview> {
  return invoke<SkillsOverview>('skill_trust_current', { entries })
}

export function skillReveal(key: string): Promise<void> {
  return invoke<void>('skill_reveal', { key })
}

export function pickSkillImportSource(): Promise<PathSelectionToken | null> {
  return invoke<PathSelectionToken | null>('pick_skill_import_source')
}

export function pickSkillExportDestination(): Promise<PathSelectionToken | null> {
  return invoke<PathSelectionToken | null>('pick_skill_export_destination')
}

export function pickSkillRoot(
  scope: SkillRootScope,
): Promise<PathSelectionToken | null> {
  return invoke<PathSelectionToken | null>('pick_skill_root', { scope })
}

// Phase 3 memory commands. The manager only ever sends native picker tokens
// (never a webview path); Task 5/6 DTOs are camelCase and returned unchanged.
export function agentProfile(): Promise<AgentProfileRecord | null> {
  return invoke<AgentProfileRecord | null>('agent_profile')
}

export function setAgentProfile(
  content: string,
): Promise<AgentProfileRecord | null> {
  return invoke<AgentProfileRecord | null>('set_agent_profile', { content })
}

export function memoryEntries(
  scope?: MemoryScope | null,
  limit?: number | null,
): Promise<MemoryEntryView[]> {
  return invoke<MemoryEntryView[]>('memory_entries', {
    scope: scope ?? null,
    limit: limit ?? null,
  })
}

export function memorySearch(
  query: string,
  scope?: MemoryScope | null,
  limit?: number | null,
): Promise<MemoryEntryView[]> {
  return invoke<MemoryEntryView[]>('memory_search', {
    query,
    scope: scope ?? null,
    limit: limit ?? null,
  })
}

export function memoryOverview(): Promise<MemoryOverview> {
  return invoke<MemoryOverview>('memory_overview')
}

export function memoryCreate(input: MemoryInput): Promise<MemoryEntryRecord> {
  return invoke<MemoryEntryRecord>('memory_create', { input })
}

export function memoryUpdate(patch: MemoryPatch): Promise<MemoryEntryRecord> {
  return invoke<MemoryEntryRecord>('memory_update', { patch })
}

export function memoryDelete(id: string): Promise<MemoryDeleteReport> {
  return invoke<MemoryDeleteReport>('memory_delete', { id })
}

export function memorySetPinned(
  id: string,
  pinned: boolean,
): Promise<MemoryEntryView> {
  return invoke<MemoryEntryView>('memory_set_pinned', { id, pinned })
}

export function memoryProposals(
  limit?: number | null,
): Promise<MemoryProposalRecord[]> {
  return invoke<MemoryProposalRecord[]>('memory_proposals', {
    limit: limit ?? null,
  })
}

export function memoryReview(
  decision: MemoryReviewDecision,
): Promise<MemoryReviewOutcome> {
  return invoke<MemoryReviewOutcome>('memory_review', { decision })
}

export function memoryClear(clear: MemoryClear): Promise<MemoryClearReport> {
  return invoke<MemoryClearReport>('memory_clear', { clear })
}

export function memoryExport(
  destinationToken: string,
): Promise<MemoryExportResult> {
  return invoke<MemoryExportResult>('memory_export', { destinationToken })
}

export function memoryImportPreview(
  sourceToken: string,
  options?: MemoryImportOptions | null,
): Promise<MemoryImportPreview> {
  return invoke<MemoryImportPreview>('memory_import_preview', {
    sourceToken,
    options: options ?? null,
  })
}

export function memoryImport(
  reviewToken: string,
  expectedDigest: string,
  options?: MemoryImportOptions | null,
): Promise<MemoryImportResult> {
  return invoke<MemoryImportResult>('memory_import', {
    reviewToken,
    expectedDigest,
    options: options ?? null,
  })
}

export function memoryImportBatches(): Promise<MemoryImportBatchView[]> {
  return invoke<MemoryImportBatchView[]>('memory_import_batches')
}

export function memoryImportUndo(
  batchId: string,
): Promise<MemoryImportUndoOutcome> {
  return invoke<MemoryImportUndoOutcome>('memory_import_undo', { batchId })
}

export function pickMemoryImportSource(): Promise<PathSelectionToken | null> {
  return invoke<PathSelectionToken | null>('pick_memory_import_source')
}

export function pickMemoryExportDestination(): Promise<PathSelectionToken | null> {
  return invoke<PathSelectionToken | null>('pick_memory_export_destination')
}

// Phase 3 Task 7 History and memory-settings commands. History searches all
// retained projects and is not gated by the agent cross-project recall
// setting; the setting is saved through the nested `settings` command shape.
export function sessionSearch(
  request: SessionSearchRequest,
): Promise<SessionSearchResponse> {
  return invoke<SessionSearchResponse>('session_search', {
    query: request.query,
    projectId: request.projectId ?? null,
    currentOnly: request.currentOnly ?? false,
    limit: request.limit ?? null,
  })
}

export function sessionRead(
  request: SessionReadRequest,
): Promise<SessionRead> {
  return invoke<SessionRead>('session_read', {
    sessionId: request.sessionId,
    offset: request.offset ?? null,
    limit: request.limit ?? null,
  })
}

export function memorySettings(): Promise<MemorySettings> {
  return invoke<MemorySettings>('memory_settings')
}

export function setMemorySettings(
  settings: MemorySettingsUpdate,
): Promise<MemorySettings> {
  return invoke<MemorySettings>('set_memory_settings', { settings })
}

export function agentDataUsage(): Promise<AgentDataUsage> {
  return invoke<AgentDataUsage>('agent_data_usage')
}

export function deleteAllAgentMemory(): Promise<AgentDeleteCounts> {
  return invoke<AgentDeleteCounts>('delete_all_agent_memory')
}

export function deleteAllAgentData(): Promise<AgentDeleteCounts> {
  return invoke<AgentDeleteCounts>('delete_all_agent_data')
}

export function getComputerCapabilities(): Promise<ComputerCapabilities> {
  return invoke<ComputerCapabilities>('computer_capabilities')
}

export function listRoutines(): Promise<VoiceRoutine[]> {
  return invoke<VoiceRoutine[]>('list_routines')
}

export function addRoutine(trigger: string, steps: string[]): Promise<VoiceRoutine> {
  return invoke<VoiceRoutine>('add_routine', { trigger, steps })
}

export function removeRoutine(id: string): Promise<boolean> {
  return invoke<boolean>('remove_routine', { id })
}

export function pinAction(actionId: string, pinned: boolean): Promise<boolean> {
  return invoke<boolean>('pin_action', { actionId, pinned })
}

export function agentPreviewContext(request: Record<string, unknown>): Promise<unknown> {
  return invoke<unknown>('agent_preview_context', { request })
}

export function listCameras(): Promise<CameraDevice[]> {
  return invoke<CameraDevice[]>('list_cameras')
}

export function captureCamera(device?: string): Promise<CameraCapture> {
  return invoke<CameraCapture>('capture_camera', { device: device ?? null })
}

export async function startCameraLive(
  onEvent: (event: CameraLiveEvent) => void,
  device?: string,
): Promise<void> {
  const channel = new Channel<CameraLiveEvent>()
  channel.onmessage = onEvent
  await invoke<void>('camera_live_start', { device: device ?? null, channel })
}

export function stopCameraLive(): Promise<void> {
  return invoke<void>('camera_live_stop')
}

export async function sendVoiceCodeMessage(
  request: AgentSendRequest,
  onEvent: (event: AgentStreamEvent) => void,
): Promise<void> {
  const channel = new Channel<AgentStreamEvent>()
  channel.onmessage = onEvent
  await invoke<void>('agent_send_voice_code', { request, channel })
}

export function voiceCodeNewProject(name: string): Promise<ProjectSummary> {
  return invoke<ProjectSummary>('voice_code_new_project', { name })
}

export function getVoiceCodePreview(): Promise<VoiceCodePreview> {
  return invoke<VoiceCodePreview>('voice_code_preview')
}

export function createVoiceCodeSnapshot(label: string): Promise<VoiceCodeSnapshot> {
  return invoke<VoiceCodeSnapshot>('voice_code_snapshot', { label })
}

export function listVoiceCodeSnapshots(): Promise<VoiceCodeSnapshot[]> {
  return invoke<VoiceCodeSnapshot[]>('voice_code_snapshots')
}

export function restoreVoiceCodeSnapshot(id: string): Promise<VoiceCodeSnapshot> {
  return invoke<VoiceCodeSnapshot>('voice_code_restore_snapshot', { id })
}

export function readVoiceCodeFile(path: string): Promise<VoiceCodeFileContent> {
  return invoke<VoiceCodeFileContent>('voice_code_file', { path })
}

export function writeVoiceCodeForm(script: string): Promise<VoiceCodePreview> {
  return invoke<VoiceCodePreview>('voice_code_write_form', { script })
}

export function evaluateForm(
  script: string,
  view?: string,
  size?: number,
  mode?: string,
): Promise<FormPreview> {
  return invoke<FormPreview>('form_preview', { script, view, size, mode })
}

export function exportForm(script: string, format: string, name?: string): Promise<FormExport> {
  return invoke<FormExport>('form_export', { script, format, name })
}

export function getFormSpec(): Promise<string> {
  return invoke<string>('form_spec')
}

export type LocalQuantView = {
  id: string
  label: string
  note: string
  totalBytes: number
  downloaded: boolean
  recommended: boolean
  fitMemory: boolean
  fitDisk: boolean
  state: 'missing' | 'downloading' | 'verifying' | 'ready' | 'failed'
  bytesDownloaded: number
  error: string | null
}

export type LocalModelView = {
  id: string
  name: string
  description: string
  source: string
  license: string
  params: string
  contextTokens: number
  vision: boolean
  visionBytes: number
  quants: LocalQuantView[]
}

export type LocalRecommendationView = {
  modelId: string
  modelName: string
  quantId: string
  quantLabel: string
  totalBytes: number
  reason: string
  downloaded: boolean
}

export type LocalServerView = {
  state: 'stopped' | 'starting' | 'ready' | 'failed'
  modelId: string | null
  modelName: string | null
  quantId: string | null
  port: number | null
  endpoint: string | null
  error: string | null
  binaryPath: string | null
  logPath: string
}

export type LocalModelsStatus = {
  hardware: SystemHardware
  recommendation: LocalRecommendationView
  models: LocalModelView[]
  server: LocalServerView
}

export function getLocalModelsStatus(): Promise<LocalModelsStatus> {
  return invoke<LocalModelsStatus>('local_models_status')
}

export function downloadLocalModel(
  modelId: string,
  quantId: string,
): Promise<LocalModelsStatus> {
  return invoke<LocalModelsStatus>('local_model_download', { modelId, quantId })
}

export function applyLocalModel(
  modelId: string,
  quantId: string,
): Promise<LocalModelsStatus> {
  return invoke<LocalModelsStatus>('local_model_use', { modelId, quantId })
}

export function stopLocalModel(): Promise<LocalModelsStatus> {
  return invoke<LocalModelsStatus>('local_model_stop')
}

export function setLocalModelBinaryPath(
  path: string,
): Promise<LocalModelsStatus> {
  return invoke<LocalModelsStatus>('local_model_set_binary_path', { path })
}

export type AgentTaskDelivery = {
  platform: string
  conversationId: string
}

export type AgentTask = {
  id: string
  title: string
  prompt: string
  projectRoot: string
  when: string
  repeat: 'once' | 'daily' | 'weekdays' | 'weekly'
  weekday: number | null
  hour: number | null
  minute: number | null
  delayMinutes: number | null
  nextAtMs: number
  createdAtMs: number
  lastRunAtMs: number | null
  lastStatus: string | null
  lastError: string | null
  lastSessionId: string | null
  deliverTo: AgentTaskDelivery | null
  profileId: string | null
  consentRemote: boolean
}

export type AgentTaskInput = {
  title: string
  prompt: string
  when: string
  profileId?: string | null
  consentRemote: boolean
  deliverTo?: AgentTaskDelivery | null
}

export type AgentTaskRun = {
  id: string
  taskId: string
  title: string
  prompt: string
  projectRoot: string
  atMs: number
  status: 'ok' | 'error' | 'cancelled'
  output: string
  error: string | null
  sessionId: string | null
  deliveryError: string | null
}

export function getAgentTasks(): Promise<AgentTask[]> {
  return invoke<AgentTask[]>('agent_tasks')
}

export function getAgentTaskRuns(): Promise<AgentTaskRun[]> {
  return invoke<AgentTaskRun[]>('agent_task_runs')
}

export function addAgentTask(input: AgentTaskInput): Promise<AgentTask> {
  return invoke<AgentTask>('agent_task_add', { input })
}

export function removeAgentTask(id: string): Promise<boolean> {
  return invoke<boolean>('agent_task_remove', { id })
}

export function runAgentTaskNow(id: string): Promise<AgentTaskRun> {
  return invoke<AgentTaskRun>('agent_task_run_now', { id })
}

export function onAgentTaskFired(
  handler: (run: AgentTaskRun) => void,
): Promise<UnlistenFn> {
  return listen<AgentTaskRun>('agent-task-fired', (event) =>
    handler(event.payload),
  )
}
