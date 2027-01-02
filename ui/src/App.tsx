import {
  Suspense,
  lazy,
  useCallback,
  useEffect,
  useRef,
  useState,
  useMemo,
  useSyncExternalStore,
  type CSSProperties,
  type ReactNode,
} from 'react'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { open as openFolderDialog } from '@tauri-apps/plugin-dialog'
import {
  Boxes,
  Braces,
  Brain,
  Code2,
  Command as CommandIcon,
  Contrast,
  Database,
  FolderClosed,
  Keyboard,
  Maximize2,
  Mic,
  Moon,
  Palette,
  PanelLeftOpen,
  Plug,
  PanelRightOpen,
  Search as SearchIcon,
  Settings,
  Smartphone,
  Sparkles,
  Sun,
  Waypoints,
} from 'lucide-react'
import { CommandPalette, type AppCommand } from './components/CommandPalette'
import { CapabilityBadge } from './components/CapabilityBadge'
import { parseArgs } from './args'
import { collectScreenControls } from './screenControls'
import { CodePane, type CodeTab } from './components/CodePane'
import {
  EditorPane,
  type EditorOpenRequest,
  type EditorTerminalSummary,
  type EditorTestSummary,
  type TestCommandRequest,
} from './components/EditorPane'
import { WorkspaceProvider } from './workspace/WorkspaceProvider'
import { EditorWorkspaceService } from './workspace/editorWorkspace'
import { WorkspaceUiStateService } from './workspace/uiState'
import { IndexDialog } from './components/IndexDialog'
import { KeymapDialog } from './components/KeymapDialog'
import { RecentProjectsCard } from './components/RecentProjectsCard'
import { rememberRecentProject } from './components/recentProjectsStore'
import { PreviewPane } from './components/PreviewPane'
import { QuickOpen } from './components/QuickOpen'
import { PreviewFocusDialog } from './components/PreviewFocusDialog'
import { LaunchSettingsDialog } from './components/LaunchSettingsDialog'
import { selectLaunch, type LaunchMode } from './launch'
import { SessionPanel } from './components/SessionPanel'
import { TopbarMenu } from './components/TopbarMenu'
import { tauriPluginApi } from './plugins/api'
import { PluginRuntime } from './plugins/runtime'
import type { SkillsMemoryTab } from './components/SkillsMemoryDialog'
import { TerminalPane } from './components/TerminalPane'
import type { TerminalCommandRequest } from './components/TerminalWorkspace'
import { SearchOverlay } from './components/SearchOverlay'
import { StartForm } from './components/StartForm'
import { CollapsedPaneStrip } from './components/PaneChrome'
import { StoryPane } from './components/StoryPane'
import { StoryTestDialog } from './storyTest/StoryTestDialog'
import { WorkspaceOnboarding } from './components/WorkspaceOnboarding'
import { VoiceModeCard } from './components/VoiceModeCard'
import { enterVoiceWindowMode, exitVoiceWindowMode } from './voice/voiceWindow'
import { ResumeCard } from './components/ResumeCard'
import { WorkspaceSession } from './workspace/session'
import { StructurePane } from './components/StructurePane'
import {
  confirmRunPlan,
  getAiProviders,
  getCapabilities,
  getLaunchProjectPath,
  clearLaunchProjectPath,
  getIndexStatus,
  getRunPlan,
  getSessionLogs,
  getSessionStatus,
  getStartupStatus,
  getStory,
  listActions,
  onProjectOpenRequest,
  onVoiceModeRequest,
  takeLaunchVoice,
  openExternal,
  setValuesMode,
  openProject,
  pinAction,
  workspaceSnapshotLoad,
  readSource,
  restartSessionNode,
  runTerminalCommand,
  saveRunPlan,
  startManual,
  startPlan,
  stopSession,
} from './api'
import {
  assignBinding,
  bindingUsesLeader,
  findCommandForKey,
  isEditableTarget,
  isMacPlatform,
  loadKeymap,
  normalizeKeyEvent,
  resetKeymap,
  type Keymap,
} from './keymap'
import { applyTheme, cycleTheme, loadTheme, saveTheme, themeLabel, type Theme } from './theme'
import {
  loadWorkspaceLayout,
  saveWorkspaceLayout,
  setWorkspacePaneCollapsed,
  workspaceColumns,
  type WorkspaceLayout,
  type WorkspacePane,
} from './workspaceLayout'

const VoiceMode = lazy(() =>
  import('./voice/VoiceMode').then((module) => ({
    default: module.VoiceMode,
  })),
)

const VoiceCodeMode = lazy(() =>
  import('./voiceCode/VoiceCodeMode').then((module) => ({
    default: module.VoiceCodeMode,
  })),
)

const AiSheet = lazy(() =>
  import('./components/AiSheet').then((module) => ({
    default: module.AiSheet,
  })),
)

const ModelsDialog = lazy(() =>
  import('./components/ModelsDialog').then((module) => ({
    default: module.ModelsDialog,
  })),
)

const PluginsRemoteDialog = lazy(() =>
  import('./components/PluginsRemoteDialog').then((module) => ({
    default: module.PluginsRemoteDialog,
  })),
)

const MessagingDialog = lazy(() =>
  import('./components/MessagingDialog').then((module) => ({
    default: module.MessagingDialog,
  })),
)

/** Loads a dialog the first time it opens and keeps it from then on, so that it
 *  can also close the way it should. */
function OnceOpened({ open, children }: { open: boolean; children: ReactNode }) {
  const [opened, setOpened] = useState(open)
  if (open && !opened) setOpened(true)
  return opened ? <Suspense fallback={null}>{children}</Suspense> : null
}

const DataDialog = lazy(() =>
  import('./components/DataDialog').then((module) => ({
    default: module.DataDialog,
  })),
)

const DesignDialog = lazy(() =>
  import('./components/DesignDialog').then((module) => ({
    default: module.DesignDialog,
  })),
)

const SkillsMemoryDialog = lazy(() =>
  import('./components/SkillsMemoryDialog').then((module) => ({
    default: module.SkillsMemoryDialog,
  })),
)

const AgentPanel = lazy(() =>
  import('./components/AgentPanel').then((module) => ({
    default: module.AgentPanel,
  })),
)

const ApiWorkspace = lazy(() =>
  import('./components/ApiWorkspace').then((module) => ({
    default: module.ApiWorkspace,
  })),
)
import type {
  Action,
  AiTarget,
  Capabilities,
  IndexStatus,
  ProjectSummary,
  WorkspaceSnapshotSummary,
  RunPlan,
  RunPlanView,
  SessionInfo,
  SourceContent,
  SourceRef,
  Story,
  TerminalCommand,
  TerminalResult,
  StoryTarget,
} from './types'
import { confirmAction } from './confirm'
import { pollDelay, unlessSame } from './polling'

type BusyAction =
  | 'open'
  | 'start'
  | 'stop'
  | 'preview'
  | 'plan'
  | 'terminal'
  | 'restart'
  | 'values'
  | null

function errorMessage(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return 'The engine reported an unexpected error.'
}

function projectPathParts(root: string | null | undefined): {
  name: string
  parent: string | null
} | null {
  if (!root) return null
  const trimmed = root.length > 1 ? root.replace(/[\\/]+$/, '') : root
  if (!trimmed) return { name: root, parent: null }
  const separator = trimmed.includes('\\') && !trimmed.includes('/') ? '\\' : '/'
  const parts = trimmed.split(/[\\/]/)
  const name = parts.pop() || trimmed
  return { name, parent: parts.join(separator) || null }
}

function sortActions(actions: Action[]): Action[] {
  return [...actions].sort(
    (left, right) =>
      right.startedAtMs - left.startedAtMs || right.id.localeCompare(left.id),
  )
}

function unsavedPromptParts(editorDirtyTabs: number, apiDirty: boolean): string[] {
  const parts: string[] = []
  if (editorDirtyTabs > 0) {
    parts.push(
      editorDirtyTabs === 1
        ? '1 open editor tab has unsaved changes'
        : `${editorDirtyTabs} open editor tabs have unsaved changes`,
    )
  }
  if (apiDirty) parts.push('The API workspace has unsaved changes')
  return parts
}

const EMPTY_TEST_ACTIVITY: EditorTestSummary = {
  activeRuns: 0,
  activeWatches: 0,
  activeFilePath: null,
  catalogLoaded: false,
  activeFileTestCount: 0,
  activeFileFallbackLabel: null,
  cursorTestCount: 0,
  canRerunFailed: false,
  rerunFailedCount: 0,
}

export default function App() {
  const workspaceService = useMemo(() => new EditorWorkspaceService(), [])
  const [projectPath, setProjectPath] = useState('')
  const [program, setProgram] = useState('')
  const [args, setArgs] = useState('')
  const [port, setPort] = useState('')
  const [launchMode, setLaunchMode] = useState<LaunchMode>('plan')
  const [preferDetectedLaunch, setPreferDetectedLaunch] = useState(false)
  const [launchSettingsOpen, setLaunchSettingsOpen] = useState(false)
  const [storyTestActionId, setStoryTestActionId] = useState<string | null>(null)
  const [summary, setSummary] = useState<ProjectSummary | null>(null)
  const [workspaceSession, setWorkspaceSession] = useState<WorkspaceSession | null>(null)
  const [session, setSession] = useState<SessionInfo | null>(null)
  const [searchOpen, setSearchOpen] = useState(false)
  const [voiceMode, setVoiceMode] = useState(false)
  const voiceModeRef = useRef(voiceMode)
  voiceModeRef.current = voiceMode
  const [voiceSetup, setVoiceSetup] = useState(false)
  const [voiceCodeOpen, setVoiceCodeOpen] = useState(false)
  const [modelsOpen, setModelsOpen] = useState(false)
  const [pluginsOpen, setPluginsOpen] = useState(false)
  const [messagingOpen, setMessagingOpen] = useState(false)
  const [pluginCommands, setPluginCommands] = useState<AppCommand[]>([])
  const pluginRuntimeRef = useRef<PluginRuntime | null>(null)
  const [searchMode, setSearchMode] = useState<'hybrid' | 'literal' | 'regex'>('hybrid')
  const [aiOpen, setAiOpen] = useState(false)
  const [agentProviderRevision, setAgentProviderRevision] = useState(0)
  const [workspaceFileRevision, setWorkspaceFileRevision] = useState(0)
  const [editorDirtyPaths, setEditorDirtyPaths] = useState<string[]>([])
  const [editorLocation, setEditorLocation] = useState<{
    path: string
    line: number
  } | null>(null)
  const [quickOpenOpen, setQuickOpenOpen] = useState(false)
  const [editorOpenRequest, setEditorOpenRequest] = useState<EditorOpenRequest | null>(null)
  const editorOpenTokenRef = useRef(0)
  const editorDirtyRef = useRef(0)
  const handleEditorDirtyChange = useCallback((dirtyTabs: number) => {
    editorDirtyRef.current = dirtyTabs
  }, [])
  const [terminalCommand, setTerminalCommand] = useState<TerminalCommandRequest | null>(null)
  const terminalCommandTokenRef = useRef(0)
  const terminalSessionsRef = useRef<EditorTerminalSummary>({ open: 0, live: 0 })
  const handleTerminalSessionsChange = useCallback((summary: EditorTerminalSummary) => {
    terminalSessionsRef.current = summary
  }, [])
  const [testCommand, setTestCommand] = useState<TestCommandRequest | null>(null)
  const testCommandTokenRef = useRef(0)
  const [testActivity, setTestActivity] = useState<EditorTestSummary>(
    EMPTY_TEST_ACTIVITY,
  )
  const testActivityRef = useRef<EditorTestSummary>(EMPTY_TEST_ACTIVITY)
  const handleTestActivityChange = useCallback(
    (summary: EditorTestSummary) => {
      testActivityRef.current = summary
      setTestActivity(summary)
    },
    [],
  )
  const apiDirtyRef = useRef(false)
  const handleApiDirtyChange = useCallback((dirtyFlag: boolean) => {
    apiDirtyRef.current = dirtyFlag
  }, [])
  const handleWorkspaceFilesChanged = useCallback(() => {
    setWorkspaceFileRevision((current) => current + 1)
  }, [])
  const [aiTarget, setAiTarget] = useState<AiTarget | null>(null)
  const [paletteOpen, setPaletteOpen] = useState(false)
  const [screenCommands, setScreenCommands] = useState<AppCommand[]>([])
  const [dataOpen, setDataOpen] = useState(false)
  const [skillsMemoryOpen, setSkillsMemoryOpen] = useState(false)
  const [skillsMemoryTab, setSkillsMemoryTab] =
    useState<SkillsMemoryTab>('skills')
  const skillsMemoryDirtyRef = useRef(false)
  const [skillsRevision, setSkillsRevision] = useState(0)
  const [pendingOpenSession, setPendingOpenSession] = useState<{
    sessionId: string
    projectRoot: string | null
  } | null>(null)
  const [agentStoryTarget, setAgentStoryTarget] = useState<StoryTarget | null>(null)
  const [designOpen, setDesignOpen] = useState(false)
  const [keymapOpen, setKeymapOpen] = useState(false)
  const [keymap, setKeymap] = useState<Keymap>(() => loadKeymap())
  const [capturingCommand, setCapturingCommand] = useState<string | null>(null)
  const [theme, setTheme] = useState<Theme>(() => loadTheme())
  const [insertMode, setInsertMode] = useState(() =>
    typeof document === 'undefined' ? false : isEditableTarget(document.activeElement),
  )
  const leader = useRef({ pending: false, timer: undefined as number | undefined })
  const captureLeader = useRef(false)
  const commandsRef = useRef<AppCommand[]>([])
  const [startupError, setStartupError] = useState<string | null>(null)
  const [capabilities, setCapabilities] = useState<Capabilities | null>(null)
  const [capabilitiesError, setCapabilitiesError] = useState<string | null>(null)
  const [runPlanView, setRunPlanView] = useState<RunPlanView | null>(null)
  const [runPlanError, setRunPlanError] = useState<string | null>(null)
  const [selectedNodeId, setSelectedNodeId] = useState<string | null>(null)
  const [nodeLogs, setNodeLogs] = useState<string[]>([])
  const [nodeLogsError, setNodeLogsError] = useState<string | null>(null)
  const [terminalResult, setTerminalResult] = useState<TerminalResult | null>(null)
  const [terminalError, setTerminalError] = useState<string | null>(null)
  const [paneTab, setPaneTab] = useState<'preview' | 'terminal'>('preview')
  const [workspaceLayout, setWorkspaceLayout] = useState<WorkspaceLayout>(() =>
    loadWorkspaceLayout(),
  )
  const [zenMode, setZenMode] = useState(false)
  const [previewExpanded, setPreviewExpanded] = useState(false)

  const [actions, setActions] = useState<Action[]>([])
  const [selectedActionId, setSelectedActionId] = useState<string | null>(null)
  const [pinnedActionIds, setPinnedActionIds] = useState<Set<string>>(() => new Set())
  const [story, setStory] = useState<Story | null>(null)
  const [selectedStepId, setSelectedStepId] = useState<string | null>(null)
  const [indexStatus, setIndexStatus] = useState<IndexStatus | null>(null)
  const [indexPollError, setIndexPollError] = useState<string | null>(null)

  const [source, setSource] = useState<SourceContent | null>(null)
  const [sourceError, setSourceError] = useState<{
    path: string
    message: string
  } | null>(null)
  const workspaceUiState = useMemo(() => new WorkspaceUiStateService(), [])
  const codeTab = useSyncExternalStore(
    workspaceUiState.subscribe,
    workspaceUiState.getActiveCodePaneTab,
  ) as CodeTab
  const setCodeTab = useCallback(
    (tab: CodeTab) => workspaceUiState.setActiveCodePaneTab(tab),
    [workspaceUiState],
  )
  const [structureLocation, setStructureLocation] = useState<SourceRef | null>(null)

  const [busy, setBusy] = useState<BusyAction>(null)
  const [commandError, setCommandError] = useState<string | null>(null)
  const [previewError, setPreviewError] = useState<string | null>(null)
  const [actionPollError, setActionPollError] = useState<string | null>(null)
  const [storyPollError, setStoryPollError] = useState<string | null>(null)

  const selectedActionRef = useRef<string | null>(null)
  const selectedStepRef = useRef<string | null>(null)
  const operationRef = useRef(false)
  const stoppingRef = useRef(false)
  const terminalRunRef = useRef(0)

  // First run: show the models & AI setup so a new user has the download links
  // and provider presets ready immediately.
  useEffect(() => {
    const introKey = 'elucid.models.intro.v1'
    if (typeof localStorage !== 'undefined' && localStorage.getItem(introKey)) return
    let cancelled = false
    void Promise.resolve()
      .then(() => getAiProviders())
      .then((providers) => {
        if (!cancelled && Array.isArray(providers) && providers.length === 0) {
          setModelsOpen(true)
        }
      })
      .catch(() => undefined)
    return () => {
      cancelled = true
    }
  }, [])

  const openProjectAtRef = useRef(openProjectAt)
  openProjectAtRef.current = openProjectAt

  // `elucid /path/to/project` (or macOS "Open with") opens that folder on
  // launch; while running, the backend emits project-open-request.
  useEffect(() => {
    let cancelled = false
    let unlisten: (() => void) | null = null
    const openRequested = (path: string) => {
      const trimmed = path.trim()
      if (!cancelled && trimmed) void openProjectAtRef.current(trimmed)
    }
    void Promise.resolve()
      .then(() => getLaunchProjectPath())
      .then((path) => {
        if (path) {
          openRequested(path)
          void Promise.resolve().then(() => clearLaunchProjectPath()).catch(() => undefined)
        }
      })
      .catch(() => undefined)
    // `elucid --voice` starts in voice mode; from a desktop shortcut it turns
    // voice mode of the running window on and off.
    const offs: Array<() => void> = []
    const keep = (off: () => void) => {
      if (cancelled) off()
      else offs.push(off)
    }
    void Promise.resolve()
      .then(() => takeLaunchVoice())
      .then((wanted) => {
        if (!wanted || cancelled) return
        setVoiceSetup(false)
        setVoiceMode(true)
      })
      .catch(() => undefined)
    void Promise.resolve()
      .then(() =>
        onVoiceModeRequest(() => {
          setVoiceSetup(false)
          setVoiceMode((current) => !current)
        }),
      )
      .then(keep)
      .catch(() => undefined)
    void Promise.resolve()
      .then(() => onProjectOpenRequest(openRequested))
      .then((off) => {
        if (cancelled) off()
        else unlisten = off
      })
      .catch(() => undefined)
    return () => {
      cancelled = true
      for (const off of offs) off()
      unlisten?.()
    }
  }, [])

  useEffect(() => {
    let mounted = true
    void getStartupStatus()
      .then((status) => {
        if (mounted) setStartupError(status.error)
      })
      .catch((error) => {
        if (mounted) setStartupError(errorMessage(error))
      })
    return () => {
      mounted = false
    }
  }, [])

  useEffect(() => {
    if (!voiceMode) return
    void enterVoiceWindowMode()
    return () => {
      void exitVoiceWindowMode()
    }
  }, [voiceMode])

  useEffect(() => {
    let disposed = false
    let unlisten: (() => void) | null = null
    void getCurrentWindow()
      .onCloseRequested((event) => {
        const parts = unsavedPromptParts(editorDirtyRef.current, apiDirtyRef.current)
        if (skillsMemoryDirtyRef.current) {
          parts.push('The Skills & memory dialog has unsaved changes')
        }
        if (parts.length === 0) return
        event.preventDefault()
        void (async () => {
          const confirmed = await confirmAction(
            `${parts.join('. ')}. Closing Elucid will discard them. Save them first if you want to keep the changes. Close anyway?`,
          )
          if (confirmed) {
            await getCurrentWindow().destroy()
          }
        })()
      })
      .then((stop) => {
        if (disposed) stop()
        else unlisten = stop
      })
      .catch(() => {
        // A browser-only preview or a failed close-listener registration falls
        // back to the normal window close path; backend shutdown still runs.
      })
    return () => {
      disposed = true
      unlisten?.()
    }
  }, [])

  useEffect(() => {
    saveWorkspaceLayout(workspaceLayout)
  }, [workspaceLayout])

  useEffect(() => {
    if (!zenMode) return
    function onKeyDown(event: KeyboardEvent) {
      if (event.key !== 'Escape') return
      if (
        aiOpen ||
        searchOpen ||
        dataOpen ||
        designOpen ||
        paletteOpen ||
        keymapOpen ||
        previewExpanded
      ) {
        return
      }
      if (document.querySelector('[role="dialog"]:not([hidden])') !== null) return
      if (isEditableTarget(document.activeElement)) return
      event.preventDefault()
      setZenMode(false)
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [
    aiOpen,
    dataOpen,
    designOpen,
    keymapOpen,
    paletteOpen,
    previewExpanded,
    searchOpen,
    zenMode,
  ])

  useEffect(() => {
    let mounted = true
    let timer: number | undefined

    async function poll() {
      try {
        const next = sortActions(await listActions())
        if (!mounted) return
        setActions(unlessSame(next))
        setActionPollError(null)

        const current = selectedActionRef.current
        const stillExists =
          current !== null && next.some((action) => action.id === current)
        const nextSelected = stillExists ? current : (next[0]?.id ?? null)
        if (nextSelected !== current) {
          selectedActionRef.current = nextSelected
          selectedStepRef.current = null
          setSelectedActionId(nextSelected)
          setSelectedStepId(null)
          setStory(null)
          setStoryPollError(null)
        }
      } catch (error) {
        if (mounted) setActionPollError(errorMessage(error))
      }

      if (mounted) {
        timer = window.setTimeout(poll, pollDelay(voiceModeRef.current))
      }
    }

    void poll()
    return () => {
      mounted = false
      if (timer !== undefined) window.clearTimeout(timer)
    }
  }, [summary?.root])

  useEffect(() => {
    if (!selectedActionId) return

    const actionId = selectedActionId
    let mounted = true
    let timer: number | undefined

    async function poll() {
      try {
        const next = await getStory(actionId)
        if (!mounted) return
        setStory(unlessSame(next))
        setStoryPollError(null)
        let selectedStep = selectedStepRef.current
        if (
          selectedStep !== null &&
          (!next || !next.steps.some((item) => item.step.id === selectedStep))
        ) {
          selectedStep = null
          selectedStepRef.current = null
          setSelectedStepId(null)
        }
        if (next && selectedStep === null) {
          const firstLocated = next.steps.find(
            (item) => item.step.source !== null || item.step.callSite !== null,
          )
          if (firstLocated) {
            selectedStepRef.current = firstLocated.step.id
            setSelectedStepId(firstLocated.step.id)
          }
        }
      } catch (error) {
        if (!mounted) return
        setStoryPollError(errorMessage(error))
      }

      if (mounted) {
        timer = window.setTimeout(poll, pollDelay(voiceModeRef.current))
      }
    }

    void poll()
    return () => {
      mounted = false
      if (timer !== undefined) window.clearTimeout(timer)
    }
  }, [selectedActionId])

  const projectRoot = summary?.root ?? null
  const collapsedPanes = workspaceLayout.collapsed
  const openPaneCount =
    Number(!collapsedPanes.control) +
    Number(!collapsedPanes.story) +
    Number(!collapsedPanes.code)
  const previewAvailable =
    session?.capabilities.preview.state === 'available' &&
    Boolean(session.previewUrl)
  const zen = zenMode && projectRoot !== null

  useEffect(() => {
    if (!projectRoot) return

    let mounted = true
    let timer: number | undefined

    async function poll() {
      try {
        const next = await getIndexStatus()
        if (!mounted) return
        if (next.root === projectRoot) {
          setIndexStatus(unlessSame<IndexStatus | null>(next))
          setIndexPollError(null)
          setSummary((current) => {
            if (!current || current.root !== projectRoot) return current
            if (
              current.files === next.files &&
              current.ucmNodes === next.ucmNodes &&
              current.ucmEdges === next.ucmEdges
            ) {
              return current
            }
            return {
              ...current,
              files: next.files,
              ucmNodes: next.ucmNodes,
              ucmEdges: next.ucmEdges,
            }
          })
        }
      } catch (error) {
        if (mounted) setIndexPollError(errorMessage(error))
      }

      if (mounted) {
        timer = window.setTimeout(poll, pollDelay(voiceModeRef.current))
      }
    }

    void poll()
    return () => {
      mounted = false
      if (timer !== undefined) window.clearTimeout(timer)
    }
  }, [projectRoot])

  const cycleThemeNow = () => {
    const next = cycleTheme(theme)
    setTheme(next)
    saveTheme(next)
  }

  const activeSessionId = session?.sessionId ?? null
  useEffect(() => {
    if (!activeSessionId) return

    let mounted = true
    let timer: number | undefined

    async function poll() {
      try {
        const next = await getSessionStatus()
        if (!mounted) return
        if (next && next.sessionId === activeSessionId) {
          setSession(unlessSame<SessionInfo | null>(next))
        } else if (next === null) {
          // The backend reports no active session: clear the stale preview/status.
          setSession(null)
          setPreviewExpanded(false)
        }
      } catch {
        // A transient status failure must not tear down the active preview.
      }
      if (mounted) timer = window.setTimeout(poll, pollDelay(voiceModeRef.current))
    }

    void poll()
    return () => {
      mounted = false
      if (timer !== undefined) window.clearTimeout(timer)
    }
  }, [activeSessionId])

  const refreshCapabilities = async () => {
    try {
      const next = await getCapabilities()
      setCapabilities(next)
      setCapabilitiesError(null)
    } catch (error) {
      setCapabilitiesError(errorMessage(error))
    }
  }

  const recorderInjection = session?.recorderInjection ?? null
  useEffect(() => {
    let mounted = true
    void getCapabilities()
      .then((next) => {
        if (mounted) {
          setCapabilities(next)
          setCapabilitiesError(null)
        }
      })
      .catch((error) => {
        if (mounted) setCapabilitiesError(errorMessage(error))
      })
    return () => {
      mounted = false
    }
  }, [
    projectRoot,
    activeSessionId,
    recorderInjection,
    indexStatus?.state,
    indexStatus?.indexedAtMs,
  ])

  const refreshRunPlan = async () => {
    try {
      const next = await getRunPlan()
      setRunPlanView(next)
      setRunPlanError(null)
    } catch (error) {
      setRunPlanError(errorMessage(error))
    }
  }

  useEffect(() => {
    if (!projectRoot) return
    let mounted = true
    void getRunPlan()
      .then((next) => {
        if (mounted) {
          setRunPlanView(next)
          setRunPlanError(null)
        }
      })
      .catch((error) => {
        if (mounted) setRunPlanError(errorMessage(error))
      })
    return () => {
      mounted = false
    }
  }, [projectRoot, indexStatus?.state, indexStatus?.indexedAtMs])

  const activeNodeId = selectedNodeId ?? session?.nodes[0]?.id ?? null
  useEffect(() => {
    const nodeId = activeNodeId
    if (!nodeId) return
    let mounted = true
    let timer: number | undefined
    async function poll() {
      if (!nodeId) return
      try {
        const next = await getSessionLogs(nodeId)
        if (mounted) {
          setNodeLogs(unlessSame(next))
          setNodeLogsError(null)
        }
      } catch (error) {
        if (mounted) setNodeLogsError(errorMessage(error))
      }
      if (mounted) timer = window.setTimeout(poll, pollDelay(voiceModeRef.current))
    }
    void poll()
    return () => {
      mounted = false
      if (timer !== undefined) window.clearTimeout(timer)
    }
  }, [session?.sessionId, activeNodeId])


  useEffect(() => {
    applyTheme(theme)
  }, [theme])

  useEffect(() => {
    function update() {
      setInsertMode(isEditableTarget(document.activeElement))
    }
    document.addEventListener('focusin', update)
    document.addEventListener('focusout', update)
    return () => {
      document.removeEventListener('focusin', update)
      document.removeEventListener('focusout', update)
    }
  }, [])

  const selectedAction =
    selectedActionId !== null
      ? (actions.find((action) => action.id === selectedActionId) ?? null)
      : null
  const currentStory =
    selectedActionId !== null && story?.action.id === selectedActionId
      ? story
      : null
  const selectedStep =
    selectedStepId && currentStory
      ? (currentStory.steps.find((item) => item.step.id === selectedStepId)
          ?.step ?? null)
      : null
  const selectedStepLocation =
    selectedStep?.source ?? selectedStep?.callSite ?? null
  const actionLocation =
    currentStory?.action.sourceRefs[0] ??
    selectedAction?.sourceRefs[0] ??
    currentStory?.steps
      .map((item) => item.step.source ?? item.step.callSite)
      .find((candidate): candidate is SourceRef => candidate !== null) ??
    null
  const unresolvedStep =
    selectedStep !== null &&
    selectedStepLocation === null &&
    actionLocation === null &&
    structureLocation === null
  const location = structureLocation ?? selectedStepLocation ?? actionLocation
  const locationPath = location?.path ?? null
  const sourceForLocation =
    location !== null && source?.path === location.path ? source : null
  const sourceDrift =
    location !== null &&
    location.fileHash !== null &&
    sourceForLocation !== null &&
    sourceForLocation.fileHash !== location.fileHash
  const selectedStepUcm =
    selectedStep?.source?.ucmNodeId != null
      ? { nodeId: selectedStep.source.ucmNodeId, file: selectedStep.source.path }
      : selectedStep?.callSite?.ucmNodeId != null
        ? {
            nodeId: selectedStep.callSite.ucmNodeId,
            file: selectedStep.callSite.path,
          }
        : null
  const sourceErrorForLocation =
    location !== null && sourceError?.path === location.path
      ? sourceError.message
      : null
  const codeLoading =
    location !== null &&
    sourceForLocation === null &&
    sourceErrorForLocation === null

  useEffect(() => {
    if (!locationPath) return

    const path = locationPath
    let mounted = true
    void readSource(path)
      .then((next) => {
        if (!mounted) return
        setSource(next)
        setSourceError(null)
      })
      .catch((error) => {
        if (!mounted) return
        setSourceError({ path, message: errorMessage(error) })
      })

    return () => {
      mounted = false
    }
  }, [locationPath, selectedStepId, structureLocation])

  async function discardSkillsMemoryIfNeeded(): Promise<boolean> {
    if (!skillsMemoryDirtyRef.current) return true
    if (
      !(await confirmAction(
        'The Skills & memory dialog has unsaved changes. Discard them and continue?',
      ))
    ) {
      return false
    }
    skillsMemoryDirtyRef.current = false
    setSkillsMemoryOpen(false)
    setSkillsRevision((current) => current + 1)
    return true
  }

  async function openSkillsMemory(tab: SkillsMemoryTab) {
    if (
      skillsMemoryOpen &&
      skillsMemoryDirtyRef.current &&
      tab !== skillsMemoryTab
    ) {
      if (
        !(await confirmAction(
          'The Skills & memory dialog has unsaved changes. Discard them and switch tabs?',
        ))
      ) {
        return
      }
      skillsMemoryDirtyRef.current = false
      setSkillsRevision((current) => current + 1)
    }
    setSkillsMemoryTab(tab)
    setSkillsMemoryOpen(true)
    setPaletteOpen(false)
  }

  async function handleSkillsMemoryOpenChange(open: boolean) {
    if (!open && !(await discardSkillsMemoryIfNeeded())) return
    setSkillsMemoryOpen(open)
    if (!open) {
      skillsMemoryDirtyRef.current = false
      setSkillsRevision((current) => current + 1)
    }
  }

  async function requestOpenSession(
    sessionId: string,
    root: string | null,
  ) {
    if (!(await discardSkillsMemoryIfNeeded())) return
    setSkillsMemoryOpen(false)
    setPendingOpenSession({ sessionId, projectRoot: root })
    if (root && root !== projectRoot) {
      await openProjectAt(root)
    }
    setCodeTab('agent')
    if (collapsedPanes.code) expandPane('code')
  }

  function sendStoryToAgent(target: StoryTarget) {
    setAgentStoryTarget(target)
    setCodeTab('agent')
    if (collapsedPanes.code) expandPane('code')
  }

  async function handleChooseProjectFolder() {
    if (operationRef.current || session) return
    setCommandError(null)
    try {
      const selection = await openFolderDialog({
        directory: true,
        multiple: false,
        title: 'Choose project folder',
        ...(projectPath.trim() ? { defaultPath: projectPath.trim() } : {}),
      })
      if (typeof selection !== 'string' || selection.length === 0) return
      setProjectPath(selection)
      await openProjectAt(selection)
    } catch (error) {
      setCommandError(errorMessage(error))
    }
  }

  function openFileInEditor(path: string, language: string | null) {
    editorOpenTokenRef.current += 1
    setEditorOpenRequest({
      path,
      language,
      token: editorOpenTokenRef.current,
    })
    if (collapsedPanes.code) expandPane('code')
    setCodeTab('editor')
  }

  function requestTerminalCommand(id: TerminalCommandRequest['id']) {
    if (summary === null) return
    terminalCommandTokenRef.current += 1
    setTerminalCommand({ id, token: terminalCommandTokenRef.current })
    if (collapsedPanes.code) expandPane('code')
    setCodeTab('editor')
  }

  function requestTestCommand(id: TestCommandRequest['id']) {
    if (summary === null) return
    testCommandTokenRef.current += 1
    setTestCommand({ id, token: testCommandTokenRef.current })
    if (collapsedPanes.code) expandPane('code')
    setCodeTab('editor')
  }

  async function openProjectAt(path: string) {
    if (operationRef.current || session) return
    if (!(await discardSkillsMemoryIfNeeded())) return
    const unsaved = unsavedPromptParts(editorDirtyRef.current, apiDirtyRef.current)
    if (unsaved.length > 0) {
      if (
        !(await confirmAction(
          `${unsaved.join('. ')}. Opening another project will discard them. Save them first if you want to keep the changes. Open anyway?`,
        ))
      ) {
        return
      }
    }
    if (
      terminalSessionsRef.current.open > 0 ||
      terminalSessionsRef.current.live > 0
    ) {
      if (
        !(await confirmAction(
          'Open terminal sessions will end when you open another project. Their shells and running processes will be terminated. Open anyway?',
        ))
      ) {
        return
      }
    }
    const activeTestState = testActivityRef.current
    if (activeTestState.activeRuns + activeTestState.activeWatches > 0) {
      const runs = activeTestState.activeRuns
      const watches = activeTestState.activeWatches
      if (
        !(await confirmAction(
          `Active test runs and watches will be stopped when you open another project (${runs} run${
            runs === 1 ? '' : 's'
          }, ${watches} watch${
            watches === 1 ? '' : 'es'
          }). Their processes will be terminated. Open anyway?`,
        ))
      ) {
        return
      }
    }

    operationRef.current = true
    setBusy('open')
    setCommandError(null)
    try {
      const next = await openProject(path)
      setIndexStatus(null)
      setIndexPollError(null)
      setStructureLocation(null)
      setCodeTab('code')
      setQuickOpenOpen(false)
      setEditorOpenRequest(null)
      setTerminalCommand(null)
      setTestCommand(null)
      setTestActivity(EMPTY_TEST_ACTIVITY)
      testActivityRef.current = EMPTY_TEST_ACTIVITY
      setRunPlanView(null)
      setRunPlanError(null)
      setCapabilities(null)
      setCapabilitiesError(null)
      selectedActionRef.current = null
      selectedStepRef.current = null
      setActions([])
      setSelectedActionId(null)
      setSelectedStepId(null)
      setStory(null)
      setActionPollError(null)
      setStoryPollError(null)
      setLaunchMode('plan')
      setPreferDetectedLaunch(false)
      setLaunchSettingsOpen(false)
      setWorkspaceSession(null)
      setSummary(next)
      setProjectPath(next.root)
      rememberRecentProject(next.root)
      return next
    } catch (error) {
      setCommandError(errorMessage(error))
    } finally {
      operationRef.current = false
      setBusy(null)
    }
  }

  const openVoiceCode = () => {
    setVoiceMode(false)
    setVoiceSetup(false)
    setVoiceCodeOpen(true)
  }

  const handleVoiceCodeProject = (opened: ProjectSummary) => {
    setSummary(opened)
    setProjectPath(opened.root)
    rememberRecentProject(opened.root)
    setWorkspaceSession(null)
    setActions([])
    setSelectedActionId(null)
    setSelectedStepId(null)
    setStory(null)
    setRunPlanView(null)
    setIndexStatus(null)
    setStructureLocation(null)
    setWorkspaceFileRevision((current) => current + 1)
  }

  async function handleResumeWorkspace(candidate: WorkspaceSnapshotSummary) {
    const opened = await openProjectAt(candidate.projectRoot)
    if (!opened) return
    try {
      const snapshot = await workspaceSnapshotLoad(
        candidate.id,
        opened.workspaceGeneration!,
      )
      const restored = new WorkspaceSession({
        workspace: workspaceService,
        uiState: workspaceUiState,
        projectRoot: opened.root,
        generation: opened.workspaceGeneration!,
      })
      restored.restore(snapshot)
      setWorkspaceSession(restored)
    } catch (error) {
      setCommandError(errorMessage(error))
    }
  }

  async function handleOpenProject() {
    const path = projectPath.trim()
    if (!path) {
      setCommandError('Enter a project path first.')
      return
    }
    await openProjectAt(path)
  }

  function openLaunchSettings(mode?: LaunchMode) {
    if (operationRef.current || session || summary === null) return
    if (mode) setLaunchMode(mode)
    setLaunchSettingsOpen(true)
  }

  async function handleStart() {
    if (operationRef.current || session) return
    if (!summary) {
      setCommandError('Enter a project path first.')
      return
    }
    const programValue = program.trim()
    if (!programValue) {
      setCommandError('Enter a program to run.')
      return
    }
    const portValue = Number(port.trim())
    if (
      port.trim().length === 0 ||
      !Number.isInteger(portValue) ||
      portValue < 1 ||
      portValue > 65535
    ) {
      setCommandError('Port must be a whole number between 1 and 65535.')
      return
    }

    operationRef.current = true
    setBusy('start')
    setCommandError(null)
    setPreviewError(null)
    try {
      const next = await startManual({
        program: programValue,
        args: parseArgs(args),
        port: portValue,
      })
      setSession(next)
      setPaneTab(next.capabilities.preview.state === 'available' ? 'preview' : 'terminal')
      setTerminalResult(null)
      setLaunchSettingsOpen(false)
      void refreshRunPlan()
      void refreshCapabilities()
    } catch (error) {
      setCommandError(errorMessage(error))
    } finally {
      operationRef.current = false
      setBusy(null)
    }
  }

  async function handleLaunchProject() {
    if (operationRef.current || session) return
    if (!summary) {
      setCommandError('Enter a project path first.')
      return
    }
    if (launchMode === 'manual') {
      await handleStart()
      return
    }
    const choice = selectLaunch({
      view: runPlanView,
      mode: 'plan',
      preferDetected: preferDetectedLaunch,
      program,
      args,
      port,
    })
    if (choice.plan === null) {
      setCommandError('No runnable commands detected.')
      return
    }

    operationRef.current = true
    setBusy('start')
    setCommandError(null)
    setPreviewError(null)
    try {
      if (choice.source === 'detected') {
        setRunPlanView(await saveRunPlan(choice.plan))
      }
      setRunPlanView(await confirmRunPlan())
      const next = await startPlan()
      setSession(next)
      setPaneTab(next.capabilities.preview.state === 'available' ? 'preview' : 'terminal')
      setTerminalResult(null)
      setPreferDetectedLaunch(false)
      setLaunchSettingsOpen(false)
      void refreshRunPlan()
      void refreshCapabilities()
    } catch (error) {
      setCommandError(errorMessage(error))
      void refreshRunPlan()
    } finally {
      operationRef.current = false
      setBusy(null)
    }
  }

  async function handleStop() {
    if (!session) return
    // Stop stays available while a terminal command is in flight; it kills the
    // command through the Engine's session cleanup. Other operations still
    // serialize normally.
    if (operationRef.current && busy !== 'terminal') return
    if (stoppingRef.current) return
    stoppingRef.current = true
    operationRef.current = true
    terminalRunRef.current += 1
    setBusy('stop')
    setCommandError(null)
    try {
      await stopSession()
      setSession(null)
      setPreviewExpanded(false)
      setSelectedNodeId(null)
      setNodeLogs([])
      setTerminalResult(null)
      setPreviewError(null)
      void refreshRunPlan()
      void refreshCapabilities()
    } catch (error) {
      setCommandError(errorMessage(error))
    } finally {
      stoppingRef.current = false
      operationRef.current = false
      setBusy(null)
    }
  }

  async function handleToggleValues(enabled: boolean) {
    if (!session || busy !== null || operationRef.current) return
    operationRef.current = true
    setBusy('values')
    setCommandError(null)
    try {
      const next = await setValuesMode(enabled)
      setSession(next)
    } catch (error) {
      setCommandError(errorMessage(error))
    } finally {
      operationRef.current = false
      setBusy(null)
    }
  }

  async function handleOpenPreview() {
    if (operationRef.current || !session) return
    operationRef.current = true
    setBusy('preview')
    setPreviewError(null)
    try {
      await openExternal(session.previewUrl)
    } catch (error) {
      setPreviewError(errorMessage(error))
    } finally {
      operationRef.current = false
      setBusy(null)
    }
  }

  async function handleSavePlan(plan: RunPlan): Promise<RunPlanView> {
    if (operationRef.current) throw new Error('Another operation is running.')
    operationRef.current = true
    setBusy('plan')
    setRunPlanError(null)
    try {
      const next = await saveRunPlan(plan)
      setRunPlanView(next)
      void refreshCapabilities()
      return next
    } catch (error) {
      setRunPlanError(errorMessage(error))
      throw error
    } finally {
      operationRef.current = false
      setBusy(null)
    }
  }

  async function handleRestartNode(nodeId: string) {
    if (operationRef.current) return
    operationRef.current = true
    setBusy('restart')
    try {
      await restartSessionNode(nodeId)
      const next = await getSessionStatus()
      if (next) setSession(next)
      void refreshCapabilities()
    } catch (error) {
      setRunPlanError(errorMessage(error))
    } finally {
      operationRef.current = false
      setBusy(null)
    }
  }

  async function handleRunTerminal(request: TerminalCommand) {
    if (operationRef.current || !session) return
    const run = terminalRunRef.current + 1
    terminalRunRef.current = run
    operationRef.current = true
    setBusy('terminal')
    setTerminalError(null)
    try {
      const result = await runTerminalCommand(request)
      if (run === terminalRunRef.current) setTerminalResult(result)
    } catch (error) {
      if (run === terminalRunRef.current) setTerminalError(errorMessage(error))
    } finally {
      if (run === terminalRunRef.current) {
        operationRef.current = false
        setBusy(null)
      }
    }
  }

  function handleSelectAction(actionId: string) {
    setStructureLocation(null)
    setCodeTab('code')
    if (selectedActionRef.current === actionId) return
    selectedActionRef.current = actionId
    selectedStepRef.current = null
    setSelectedActionId(actionId)
    setSelectedStepId(null)
    setStory(null)
    setStoryPollError(null)
  }

  function handleSelectStep(stepId: string) {
    selectedStepRef.current = stepId
    setSelectedStepId(stepId)
    setStructureLocation(null)
    setCodeTab('code')
  }

  function collapsePane(pane: WorkspacePane) {
    if (projectRoot === null && pane !== 'control') return
    if (pane === 'code' && codeTab === 'api') return
    if (openPaneCount <= 1 && !collapsedPanes[pane]) return
    setWorkspaceLayout((current) =>
      setWorkspacePaneCollapsed(current, pane, true),
    )
  }

  function openApiWorkspace() {
    if (summary === null) return
    if (collapsedPanes.code) expandPane('code')
    setCodeTab('api')
  }

  function expandPane(pane: WorkspacePane) {
    setWorkspaceLayout((current) =>
      setWorkspacePaneCollapsed(current, pane, false),
    )
  }

  function togglePane(pane: WorkspacePane) {
    if (collapsedPanes[pane]) {
      expandPane(pane)
    } else {
      collapsePane(pane)
    }
  }

  function toggleZenMode() {
    if (projectRoot === null) return
    if (!zen && collapsedPanes.code) {
      setWorkspaceLayout((current) =>
        setWorkspacePaneCollapsed(current, 'code', false),
      )
    }
    setZenMode((current) => !current)
  }

  function expandPreview() {
    if (!previewAvailable) return
    setPreviewExpanded(true)
  }

  function handleOpenStructureSource(
    path: string,
    line: number | null,
    fileHash: string | null = null,
  ) {
    if (sourceError?.path === path) setSourceError(null)
    setStructureLocation({
      path,
      startLine: line ?? 0,
      startColumn: 1,
      endLine: null,
      endColumn: null,
      symbol: null,
      language: null,
      resolution: 'direct',
      resolvedBy: null,
      fileHash,
      ucmNodeId: null,
    })
    setCodeTab('code')
  }

  const openPalette = useCallback(() => {
    setScreenCommands(collectScreenControls())
    setPaletteOpen(true)
  }, [])

  const launch = selectLaunch({
    view: runPlanView,
    mode: launchMode,
    preferDetected: preferDetectedLaunch,
    program,
    args,
    port,
  })
  const launchLoading =
    summary !== null && runPlanView === null && runPlanError === null
  const launchError =
    commandError ?? (runPlanView === null ? runPlanError : null)

  const refreshPluginCommands = useCallback(async () => {
    const runtime = pluginRuntimeRef.current ?? new PluginRuntime(tauriPluginApi)
    pluginRuntimeRef.current = runtime
    try {
      await runtime.load()
      setPluginCommands(
        runtime.availableCommands().map((command) => ({
          id: `plugin.${command.id}`,
          label: command.label,
          detail: 'Plugin command',
          shortcut: '',
          run: () => {
            void runtime
              .executeRegisteredCommand(command.id, {})
              .catch(() => undefined)
          },
        })),
      )
    } catch {
      setPluginCommands([])
    }
  }, [])

  useEffect(() => {
    void refreshPluginCommands()
  }, [refreshPluginCommands])

  const commands: AppCommand[] = [
    {
      id: 'palette.open',
      label: 'Open command palette',
      shortcut: keymap['palette.open'] ?? 'Mod+Shift+P',
      run: openPalette,
    },
    {
      id: 'search.open',
      label: 'Search the project',
      shortcut: keymap['search.open'] ?? 'Mod+K',
      run: () => setSearchOpen(true),
    },
    {
      id: 'quickopen.open',
      label: 'Quick Open files',
      shortcut: keymap['quickopen.open'] ?? 'Mod+P',
      run: () => setQuickOpenOpen(true),
      disabled: summary === null,
    },
    {
      id: 'search.mode.hybrid',
      label: 'Search with hybrid ranking',
      shortcut: keymap['search.mode.hybrid'] ?? '',
      run: () => {
        setSearchMode('hybrid')
        setSearchOpen(true)
      },
    },
    {
      id: 'search.mode.literal',
      label: 'Search literally',
      shortcut: keymap['search.mode.literal'] ?? '',
      run: () => {
        setSearchMode('literal')
        setSearchOpen(true)
      },
    },
    {
      id: 'search.mode.regex',
      label: 'Search with a regular expression',
      shortcut: keymap['search.mode.regex'] ?? '',
      run: () => {
        setSearchMode('regex')
        setSearchOpen(true)
      },
    },
    {
      id: 'models.open',
      label: 'Open Models & AI (download local models, add providers)',
      shortcut: '',
      run: () => setModelsOpen(true),
    },
    {
      id: 'voice.open',
      label: 'Open voice mode',
      shortcut: '',
      run: () => {
        setVoiceSetup(false)
        setVoiceMode(true)
      },
    },
    {
      id: 'voice.setup',
      label: 'Open voice setup',
      shortcut: '',
      run: () => {
        setVoiceMode(false)
        setVoiceSetup(true)
      },
    },
    {
      id: 'voice.code',
      label: 'Open Voice Code (build apps and 3D models by voice)',
      shortcut: '',
      run: () => openVoiceCode(),
    },
    {
      id: 'ai.open',
      label: 'Open AI explanation',
      shortcut: keymap['ai.open'] ?? '',
      run: () => {
        setAiTarget(null)
        setAiOpen(true)
      },
    },
    {
      id: 'ai.explain.action',
      label: 'Explain the selected action',
      shortcut: keymap['ai.explain.action'] ?? '',
      run: () => {
        if (selectedActionId) {
          setAiTarget({ kind: 'action', actionId: selectedActionId })
          setAiOpen(true)
        }
      },
      disabled: selectedActionId === null,
    },
    {
      id: 'ai.explain.step',
      label: 'Explain the selected step',
      shortcut: keymap['ai.explain.step'] ?? '',
      run: () => {
        if (selectedActionId && selectedStepId) {
          setAiTarget({
            kind: 'step',
            actionId: selectedActionId,
            stepId: selectedStepId,
          })
          setAiOpen(true)
        }
      },
      disabled: selectedActionId === null || selectedStepId === null,
    },
    {
      id: 'agent.send.story',
      label: 'Send the selected Story to the agent',
      shortcut: keymap['agent.send.story'] ?? '',
      run: () => {
        if (selectedActionId) {
          sendStoryToAgent({ kind: 'action', actionId: selectedActionId })
        }
      },
      disabled: selectedActionId === null,
    },
    {
      id: 'help.open',
      label: 'Keyboard shortcuts',
      shortcut: keymap['help.open'] ?? '?',
      run: () => setKeymapOpen(true),
    },
    {
      id: 'theme.cycle',
      label: 'Cycle theme',
      detail: `Current: ${themeLabel(theme)}`,
      shortcut: keymap['theme.cycle'] ?? '',
      run: () => cycleThemeNow(),
    },
    {
      id: 'project.focus',
      label: 'Focus the project path',
      shortcut: keymap['project.focus'] ?? '',
      run: () => document.getElementById('project-path')?.focus(),
    },
    {
      id: 'project.choose',
      label: 'Choose a project folder',
      shortcut: '',
      run: () => void handleChooseProjectFolder(),
      disabled: busy !== null || session !== null,
    },
    {
      id: 'project.open',
      label: 'Open the typed project path',
      shortcut: keymap['project.open'] ?? '',
      run: () => void handleOpenProject(),
      disabled: !projectPath.trim() || busy !== null || session !== null,
    },
    {
      id: 'session.start',
      label: 'Start the project',
      shortcut: keymap['session.start'] ?? '',
      run: () => void handleLaunchProject(),
      disabled:
        busy !== null ||
        session !== null ||
        summary === null ||
        !launch.startEnabled,
    },
    {
      id: 'launch.customize',
      label: 'Customize launch',
      shortcut: '',
      run: () => openLaunchSettings(),
      disabled: busy !== null || session !== null || summary === null,
    },
    {
      id: 'session.stop',
      label: 'Stop the current session',
      shortcut: keymap['session.stop'] ?? '',
      run: () => void handleStop(),
      disabled: session === null,
    },
    ...(session?.nodes ?? [])
      .filter((node) => node.state === 'crashed' && node.restartable)
      .map((node) => ({
        id: `session.restart.${node.id}`,
        label: `Restart crashed node: ${node.label}`,
        shortcut: '',
        run: () => {
          void handleRestartNode(node.id)
        },
        disabled: busy !== null,
      })),
    {
      id: 'preview.open',
      label: 'Open the preview in a browser',
      shortcut: keymap['preview.open'] ?? '',
      run: () => void handleOpenPreview(),
      disabled: session === null,
    },
    {
      id: 'values.toggle',
      label: session?.valuesMode ? 'Turn captured values off' : 'Turn captured values on',
      shortcut: keymap['values.toggle'] ?? '',
      run: () => void handleToggleValues(!(session?.valuesMode ?? false)),
      disabled: session === null || busy !== null,
    },
    {
      id: 'index.open',
      label: 'Open the index report',
      shortcut: keymap['index.open'] ?? '',
      run: () => document.getElementById('index-trigger')?.click(),
      disabled: summary === null,
    },
    {
      id: 'skills.memory.open',
      label: 'Open skills & memory',
      shortcut: '',
      run: () => openSkillsMemory('skills'),
    },
    {
      id: 'data.open',
      label: 'Open data and diagnostics',
      shortcut: keymap['data.open'] ?? '',
      run: () => setDataOpen(true),
    },
    {
      id: 'design.open',
      label: 'Open design and components',
      shortcut: keymap['design.open'] ?? '',
      run: () => setDesignOpen(true),
    },
    {
      id: 'plugins.open',
      label: 'Open plugins and remote hosts',
      shortcut: '',
      run: () => setPluginsOpen(true),
    },
    {
      id: 'messaging.open',
      label: 'Open phone and messaging',
      shortcut: '',
      run: () => setMessagingOpen(true),
    },
    ...pluginCommands,
    {
      id: 'view.code',
      label: 'Show the Code tab',
      shortcut: keymap['view.code'] ?? '',
      run: () => setCodeTab('code'),
    },
    {
      id: 'view.structure',
      label: 'Show the Structure tab',
      shortcut: keymap['view.structure'] ?? '',
      run: () => setCodeTab('structure'),
    },
    {
      id: 'view.editor',
      label: 'Show the Editor tab',
      shortcut: keymap['view.editor'] ?? '',
      run: () => setCodeTab('editor'),
      disabled: summary === null,
    },
    {
      id: 'view.agent',
      label: 'Show the Agent tab',
      shortcut: keymap['view.agent'] ?? '',
      run: () => setCodeTab('agent'),
      disabled: summary === null,
    },
    {
      id: 'view.api',
      label: 'Show the API tab',
      shortcut: keymap['view.api'] ?? '',
      run: openApiWorkspace,
      disabled: summary === null,
    },
    {
      id: 'view.preview',
      label: 'Show the Preview tab',
      shortcut: keymap['view.preview'] ?? '',
      run: () => setPaneTab('preview'),
      disabled: session === null,
    },
    {
      id: 'view.terminal',
      label: 'Show the Commands tab',
      shortcut: keymap['view.terminal'] ?? '',
      run: () => setPaneTab('terminal'),
      disabled: session === null,
    },
    {
      id: 'terminal.toggle',
      label: 'Toggle terminal panel',
      shortcut: keymap['terminal.toggle'] ?? '',
      run: () => requestTerminalCommand('toggle'),
      disabled: summary === null,
    },
    {
      id: 'terminal.new',
      label: 'New terminal',
      shortcut: keymap['terminal.new'] ?? '',
      run: () => requestTerminalCommand('new'),
      disabled: summary === null,
    },
    {
      id: 'terminal.search',
      label: 'Search terminal',
      shortcut: keymap['terminal.search'] ?? '',
      run: () => requestTerminalCommand('search'),
      disabled: summary === null,
    },
    {
      id: 'test.show',
      label: 'Show Tests',
      shortcut: keymap['test.show'] ?? '',
      run: () => requestTestCommand('show'),
      disabled: summary === null,
    },
    {
      id: 'test.runAll',
      label: 'Run all tests',
      shortcut: keymap['test.runAll'] ?? '',
      run: () => requestTestCommand('runAll'),
      disabled: summary === null,
    },
    {
      id: 'test.runFile',
      label:
        testActivity.activeFileTestCount === 0 &&
        testActivity.activeFileFallbackLabel
          ? `Run tests in the active file (${testActivity.activeFileFallbackLabel})`
          : 'Run tests in the active file',
      detail:
        testActivity.activeFilePath === null
          ? 'No active file'
          : !testActivity.catalogLoaded
            ? 'Tests have not been discovered yet'
            : testActivity.activeFileTestCount === 0
              ? testActivity.activeFileFallbackLabel
                ? `${testActivity.activeFileFallbackLabel} for this file`
                : 'No runnable test in this file'
              : `${testActivity.activeFileTestCount} runnable test${
                  testActivity.activeFileTestCount === 1 ? '' : 's'
                } in the active file`,
      shortcut: keymap['test.runFile'] ?? '',
      run: () => requestTestCommand('runFile'),
      disabled: summary === null || testActivity.activeFilePath === null,
    },
    {
      id: 'test.rerunFailed',
      label: 'Rerun failed tests',
      detail:
        testActivity.rerunFailedCount > 0
          ? `${testActivity.rerunFailedCount} failed test result${
              testActivity.rerunFailedCount === 1 ? '' : 's'
            }`
          : undefined,
      shortcut: keymap['test.rerunFailed'] ?? '',
      run: () => requestTestCommand('rerunFailed'),
      disabled: summary === null || !testActivity.canRerunFailed,
    },
    {
      id: 'test.stop',
      label: 'Stop test runs and watches',
      detail:
        testActivity.activeRuns + testActivity.activeWatches > 0
          ? `${testActivity.activeRuns} run${
              testActivity.activeRuns === 1 ? '' : 's'
            }, ${testActivity.activeWatches} watch${
              testActivity.activeWatches === 1 ? '' : 'es'
            }`
          : undefined,
      shortcut: keymap['test.stop'] ?? '',
      run: () => requestTestCommand('stop'),
      disabled:
        summary === null ||
        testActivity.activeRuns + testActivity.activeWatches === 0,
    },
    {
      id: 'test.runAtCursor',
      label: 'Run test at cursor',
      detail:
        testActivity.activeFilePath === null
          ? 'No active file'
          : !testActivity.catalogLoaded
            ? 'Tests have not been discovered yet'
            : testActivity.cursorTestCount === 0
              ? 'No test at the cursor'
              : `${testActivity.cursorTestCount} runnable test${
                  testActivity.cursorTestCount === 1 ? '' : 's'
                } at the cursor`,
      shortcut: keymap['test.runAtCursor'] ?? '',
      run: () => requestTestCommand('runAtCursor'),
      disabled: summary === null || testActivity.activeFilePath === null,
    },
    {
      id: 'view.zen',
      label: zen ? 'Exit zen mode' : 'Enter zen mode',
      shortcut: keymap['view.zen'] ?? '',
      run: () => toggleZenMode(),
      disabled: projectRoot === null,
    },
    {
      id: 'view.preview.expand',
      label: 'Expand the preview',
      shortcut: keymap['view.preview.expand'] ?? '',
      run: () => expandPreview(),
      disabled: !previewAvailable || previewExpanded,
    },
    {
      id: 'view.collapse.control',
      label: collapsedPanes.control ? 'Show Local Control' : 'Hide Local Control',
      shortcut: keymap['view.collapse.control'] ?? '',
      run: () => togglePane('control'),
      disabled: zen || (!collapsedPanes.control && openPaneCount <= 1),
    },
    {
      id: 'view.collapse.story',
      label: collapsedPanes.story ? 'Show Observed Story' : 'Hide Observed Story',
      shortcut: keymap['view.collapse.story'] ?? '',
      run: () => togglePane('story'),
      disabled:
        projectRoot === null ||
        zen ||
        (!collapsedPanes.story && openPaneCount <= 1),
    },
    {
      id: 'view.collapse.code',
      label: collapsedPanes.code ? 'Show Source & Editing' : 'Hide Source & Editing',
      shortcut: keymap['view.collapse.code'] ?? '',
      run: () => togglePane('code'),
      disabled:
        projectRoot === null ||
        zen ||
        codeTab === 'api' ||
        (!collapsedPanes.code && openPaneCount <= 1),
    },
    ...screenCommands,
  ]

  useEffect(() => {
    const mac = isMacPlatform()
    function clearLeader() {
      leader.current.pending = false
      if (leader.current.timer !== undefined) {
        window.clearTimeout(leader.current.timer)
        leader.current.timer = undefined
      }
    }
    function onKeyDown(event: KeyboardEvent) {
      if (capturingCommand) {
        if (event.key === 'Escape') {
          captureLeader.current = false
          setCapturingCommand(null)
          event.preventDefault()
          return
        }
        if (event.key === 'Meta' || event.key === 'Control' || event.key === 'Alt' || event.key === 'Shift') {
          return
        }
        if (captureLeader.current) {
          const pressed = normalizeKeyEvent(event, mac)
          captureLeader.current = false
          setKeymap((current) => assignBinding(current, capturingCommand, `Space ${pressed}`))
          setCapturingCommand(null)
          event.preventDefault()
          return
        }
        if (event.key === ' ' && !event.metaKey && !event.ctrlKey && !event.altKey) {
          captureLeader.current = true
          event.preventDefault()
          return
        }
        const pressed = normalizeKeyEvent(event, mac)
        setKeymap((current) => assignBinding(current, capturingCommand, pressed))
        setCapturingCommand(null)
        event.preventDefault()
        return
      }
      const modified = event.metaKey || event.ctrlKey || event.altKey
      if (isEditableTarget(event.target) && !modified) return
      if (paletteOpen) return
      const dialogOpen =
        keymapOpen ||
        aiOpen ||
        searchOpen ||
        dataOpen ||
        designOpen ||
        document.querySelector(
          '[role="dialog"]:not([hidden]), [role="alertdialog"]:not([hidden])',
        ) !== null
      if (dialogOpen) {
        if (leader.current.pending) {
          const pressed = normalizeKeyEvent(event, mac)
          clearLeader()
          if (pressed === 'Escape') {
            event.preventDefault()
            return
          }
          if (findCommandForKey(keymap, `Space ${pressed}`) === 'palette.open') {
            event.preventDefault()
            openPalette()
          }
          return
        }
        const pressed = normalizeKeyEvent(event, mac)
        if (findCommandForKey(keymap, pressed) === 'palette.open') {
          event.preventDefault()
          openPalette()
          return
        }
        if (
          event.key === ' ' &&
          !event.metaKey &&
          !event.ctrlKey &&
          !event.altKey &&
          bindingUsesLeader(keymap['palette.open'] ?? '')
        ) {
          leader.current.pending = true
          leader.current.timer = window.setTimeout(() => {
            leader.current.pending = false
          }, 1600)
          event.preventDefault()
        }
        return
      }
      if (leader.current.pending) {
        const pressed = normalizeKeyEvent(event, mac)
        clearLeader()
        if (pressed === 'Escape') {
          event.preventDefault()
          return
        }
        const id = findCommandForKey(keymap, `Space ${pressed}`)
        const command = commandsRef.current.find(
          (item) => item.id === id && !item.disabled,
        )
        if (command) {
          event.preventDefault()
          command.run()
        }
        return
      }
      if (event.key === ' ' && !event.metaKey && !event.ctrlKey && !event.altKey) {
        leader.current.pending = true
        leader.current.timer = window.setTimeout(() => {
          leader.current.pending = false
        }, 1600)
        event.preventDefault()
        return
      }
      const pressed = normalizeKeyEvent(event, mac)
      const id = findCommandForKey(keymap, pressed)
      const command = commandsRef.current.find(
        (item) => item.id === id && !item.disabled,
      )
      if (command) {
        event.preventDefault()
        command.run()
      }
    }
    window.addEventListener('keydown', onKeyDown)
    return () => {
      // Keep a pending Space leader across listener re-registration; its own timer
      // (and modal checks) manage the pending state.
      window.removeEventListener('keydown', onKeyDown)
    }
  }, [
    aiOpen,
    capturingCommand,
    dataOpen,
    designOpen,
    keymap,
    keymapOpen,
    openPalette,
    paletteOpen,
    searchOpen,
  ])

  useEffect(() => {
    commandsRef.current = commands
  })

  const formBusyAction =
    busy === 'open' || busy === 'start' || busy === 'stop' ? busy : null
  const stopDisabled = busy !== null && busy !== 'terminal'
  const pollError =
    [actionPollError, storyPollError].filter(Boolean).join(' ') || null
  const apiExpanded = summary !== null && codeTab === 'api'
  const columns = workspaceColumns({
    projectOpen: summary !== null,
    zen,
    collapsed: collapsedPanes,
    apiExpanded,
  })
  const workspaceClassName = [
    'workspace',
    summary === null ? 'is-onboarding' : '',
    zen ? 'is-zen' : '',
    apiExpanded ? 'is-api' : '',
  ]
    .filter(Boolean)
    .join(' ')

  const project = projectPathParts(summary?.root)

  useEffect(() => {
    const openSearch = () => setSearchOpen(true)
    window.addEventListener('elucid:project-search', openSearch)
    return () => window.removeEventListener('elucid:project-search', openSearch)
  }, [])

  if (startupError) {
    return (
      <main className="startup-error" role="alert">
        <span className="brand-mark" aria-hidden="true">
          <Waypoints size={17} />
        </span>
        <h1>Elucid could not start</h1>
        <p>{startupError}</p>
        <p>
          Close any other Elucid instance using the same data directory, or fix the data
          directory, then reopen the app.
        </p>
      </main>
    )
  }

  return (
    <div className={`app-shell${zen ? ' is-zen' : ''}${voiceMode ? ' is-voice-mode' : ''}${voiceCodeOpen ? ' is-voice-code' : ''}`}>
      {!voiceMode && !voiceCodeOpen ? <header
        className="topbar"
        aria-label="Elucid workspace"
        hidden={zen}
      >
        <div className="topbar-identity">
          <div className="brand">
            <span className="brand-mark" aria-hidden="true">
              <Waypoints size={15} />
            </span>
            <span className="brand-name">Elucid</span>
            <span className="brand-badge">0.4</span>
          </div>
          <span className="topbar-divider" aria-hidden="true" />
          <div className="topbar-context">
            <span className="topbar-project" title={summary?.root ?? undefined}>
              <FolderClosed
                size={14}
                className="topbar-project-icon"
                aria-hidden="true"
              />
              {project ? (
                <>
                  <span className="topbar-project-name">{project.name}</span>
                  {project.parent ? (
                    <span className="topbar-project-parent">{project.parent}</span>
                  ) : null}
                </>
              ) : (
                <span className="topbar-project-name is-empty">
                  No project
                </span>
              )}
            </span>
            <span
              className={`session-state${session ? ' is-live' : ''}`}
              aria-live="polite"
            >
              <span className="session-dot" aria-hidden="true" />
              {session ? 'Session live' : 'No session'}
            </span>
          </div>
        </div>

        <button
          type="button"
          className="command-bar"
          onClick={() => setSearchOpen(true)}
          aria-label="Search project"
          aria-keyshortcuts="Control+K Meta+K"
          title="Search project"
        >
          <SearchIcon size={15} aria-hidden="true" />
          <span className="command-bar-label">Search project</span>
          <kbd aria-hidden="true">
            {/Mac|iPhone|iPad|iPod/.test(navigator.platform) ? '⌘K' : 'Ctrl K'}
          </kbd>
        </button>

        <div className="topbar-actions">
          <div className="topbar-actions-group">
            <button
              type="button"
              className="topbar-action"
              onClick={openVoiceCode}
              aria-label="Voice Code"
              title="Voice Code — build apps and 3D models by voice"
            >
              <Code2 size={16} aria-hidden="true" />
            </button>
            <button
              type="button"
              className="topbar-action"
              onClick={() => {
                setVoiceCodeOpen(false)
                setVoiceSetup(false)
                setVoiceMode(true)
              }}
              aria-label={voiceMode ? 'Project mode' : 'Voice mode'}
              title={voiceMode ? 'Project mode' : 'Voice mode'}
            >
              <Mic size={16} aria-hidden="true" />
            </button>
            <button
              type="button"
              className="topbar-action"
              onClick={() => {
                setAiTarget(null)
                setAiOpen(true)
              }}
              aria-label="AI explanations and settings"
              title="AI explanations and settings"
            >
              <Sparkles size={16} aria-hidden="true" />
            </button>
            {summary !== null ? (
              <button
                type="button"
                className="topbar-action"
                onClick={openApiWorkspace}
                aria-label="Open the API workspace"
                title="API workspace"
              >
                <Braces size={16} aria-hidden="true" />
              </button>
            ) : null}
            <button
              type="button"
              className="topbar-action"
              onClick={() => cycleThemeNow()}
              aria-label={`Cycle theme (current: ${themeLabel(theme)})`}
              title={`Theme: ${themeLabel(theme)} · click to cycle`}
            >
              {theme === 'dark' ? (
                <Moon size={16} aria-hidden="true" />
              ) : theme === 'light' ? (
                <Sun size={16} aria-hidden="true" />
              ) : (
                <Contrast size={16} aria-hidden="true" />
              )}
            </button>
            <TopbarMenu
              label="Tools and settings"
              icon={<Settings size={16} aria-hidden="true" />}
              items={[
                {
                  id: 'models',
                  label: 'Models & AI',
                  icon: <Boxes size={15} aria-hidden="true" />,
                  onSelect: () => setModelsOpen(true),
                },
                {
                  id: 'skills',
                  label: 'Skills & memory',
                  icon: <Brain size={15} aria-hidden="true" />,
                  onSelect: () => openSkillsMemory('skills'),
                },
                {
                  id: 'data',
                  label: 'Data & diagnostics',
                  icon: <Database size={15} aria-hidden="true" />,
                  onSelect: () => setDataOpen(true),
                },
                {
                  id: 'design',
                  label: 'Design & components',
                  icon: <Palette size={15} aria-hidden="true" />,
                  onSelect: () => setDesignOpen(true),
                },
                {
                  id: 'plugins',
                  label: 'Plugins & remote hosts',
                  icon: <Plug size={15} aria-hidden="true" />,
                  onSelect: () => setPluginsOpen(true),
                },
                {
                  id: 'messaging',
                  label: 'Phone & messaging',
                  icon: <Smartphone size={15} aria-hidden="true" />,
                  onSelect: () => setMessagingOpen(true),
                },
                {
                  id: 'shortcuts',
                  label: 'Keyboard shortcuts',
                  icon: <Keyboard size={15} aria-hidden="true" />,
                  hint: keymap['help.open'] ?? '?',
                  onSelect: () => setKeymapOpen(true),
                },
              ]}
            />
            <button
              type="button"
              className="topbar-action"
              onClick={openPalette}
              aria-label="Open command palette"
              title="Command palette"
              aria-keyshortcuts="Control+Shift+P Meta+Shift+P"
            >
              <CommandIcon size={16} aria-hidden="true" />
            </button>
          </div>
          <span className="topbar-divider" aria-hidden="true" />
          <div className="topbar-status">
            <CapabilityBadge capabilities={capabilities} error={capabilitiesError} />
            <IndexDialog
              key={summary?.root ?? 'no-project'}
              status={indexStatus}
              queryError={indexPollError}
              projectOpen={summary !== null}
            />
          </div>
        </div>
      </header> : null}

      {voiceMode ? (
        <VoiceMode
          compact
          onExit={() => setVoiceMode(false)}
          onSetup={() => {
            setVoiceMode(false)
            setVoiceSetup(true)
          }}
          onOpenModels={() => setModelsOpen(true)}
        />
      ) : null}
      {voiceSetup ? (
        <VoiceMode
          onExit={() => setVoiceSetup(false)}
          onOpenModels={() => setModelsOpen(true)}
          onStart={() => {
            setVoiceSetup(false)
            setVoiceMode(true)
          }}
        />
      ) : null}
      {voiceCodeOpen ? (
        <Suspense fallback={null}>
          <VoiceCodeMode
            onExit={() => setVoiceCodeOpen(false)}
            project={summary}
            onProjectChange={handleVoiceCodeProject}
            onOpenModels={() => setModelsOpen(true)}
            onOpenVoiceSetup={() => {
              setVoiceCodeOpen(false)
              setVoiceSetup(true)
            }}
          />
        </Suspense>
      ) : null}
      {!voiceMode && !voiceSetup && !voiceCodeOpen ? <main
        className={workspaceClassName}
        style={{ '--workspace-columns': columns } as CSSProperties}
      >
        <div
          className={`workspace-region rail-region${collapsedPanes.control ? ' is-collapsed' : ''}`}
          hidden={zen}
        >
          <aside
            className="rail"
            aria-label="Control and preview"
            hidden={collapsedPanes.control}
          >
            <StartForm
              projectPath={projectPath}
              summary={summary}
              launch={launch}
              launchLoading={launchLoading}
              sessionActive={session !== null}
              busy={busy !== null}
              busyAction={formBusyAction}
              stopDisabled={stopDisabled}
              error={launchError}
              onProjectPathChange={setProjectPath}
              onChooseProjectFolder={() => void handleChooseProjectFolder()}
              onOpenProject={() => void handleOpenProject()}
              onStart={() => void handleLaunchProject()}
              onStop={handleStop}
              onCustomize={() => openLaunchSettings()}
              onSetUpLaunch={() => openLaunchSettings('manual')}
              onUseDetected={() => setPreferDetectedLaunch(true)}
              onUseSaved={() => setPreferDetectedLaunch(false)}
              onCollapse={() => collapsePane('control')}
              collapseDisabled={openPaneCount <= 1}
            />
            {session !== null ? (
              <>
                <SessionPanel
                  session={session}
                  logs={nodeLogs}
                  logsError={nodeLogsError}
                  selectedNodeId={activeNodeId}
                  busy={busy !== null}
                  stopDisabled={stopDisabled}
                  error={null}
                  onSelectNode={setSelectedNodeId}
                  onRestart={handleRestartNode}
                  onStop={handleStop}
                  onToggleValues={handleToggleValues}
                />
                <div className="app-pane">
                  <div className="app-pane-tabs" role="tablist" aria-label="App pane">
                    <button
                      type="button"
                      role="tab"
                      aria-selected={paneTab === 'preview'}
                      onClick={() => setPaneTab('preview')}
                    >
                      Preview
                    </button>
                    <button
                      type="button"
                      role="tab"
                      aria-selected={paneTab === 'terminal'}
                      onClick={() => setPaneTab('terminal')}
                    >
                      Commands
                    </button>
                  </div>
                  {paneTab === 'preview' ? (
                    previewExpanded ? (
                      <div className="preview-expanded-placeholder" role="status">
                        Preview is open in focus mode.
                      </div>
                    ) : (
                      <PreviewPane
                        session={session}
                        opening={busy === 'preview'}
                        disabled={busy !== null}
                        error={previewError}
                        onOpen={handleOpenPreview}
                        onToggleExpanded={expandPreview}
                      />
                    )
                  ) : (
                    <TerminalPane
                      session={session}
                      busy={busy === 'terminal'}
                      error={terminalError}
                      result={terminalResult}
                      onRun={handleRunTerminal}
                      onStop={handleStop}
                      stopDisabled={stopDisabled}
                    />
                  )}
                </div>
              </>
            ) : null}
          </aside>
          {collapsedPanes.control ? (
            <CollapsedPaneStrip
              label="Local Control"
              icon={<PanelLeftOpen size={14} aria-hidden="true" />}
              side="left"
              onExpand={() => expandPane('control')}
            />
          ) : null}
        </div>

        {summary === null ? (
          <>
            <div className="start-mode-grid">
              <WorkspaceOnboarding
                projectPath={projectPath}
                busy={busy !== null}
                onChooseProject={() => void handleChooseProjectFolder()}
                onFocusProject={() =>
                  document.getElementById('project-path')?.focus()
                }
              />
              <VoiceModeCard
                onOpen={() => {
                  setVoiceCodeOpen(false)
                  setVoiceSetup(false)
                  setVoiceMode(true)
                }}
                onConfigure={() => setVoiceSetup(true)}
              />
              <section className="models-launch-card" aria-label="Models and AI setup">
                <div>
                  <p className="pane-kicker">Models &amp; AI</p>
                  <p className="models-launch-copy">
                    Download the on-device models (code search, local voice, speech-to-text) or
                    connect your own AI model — a paid API or a local server.
                  </p>
                </div>
                <button
                  type="button"
                  className="models-launch-button"
                  onClick={() => setModelsOpen(true)}
                >
                  Open Models &amp; AI
                </button>
              </section>
              <RecentProjectsCard
                onOpen={(path) => void openProjectAt(path)}
                disabled={busy !== null || session !== null}
              />
              <ResumeCard onResume={handleResumeWorkspace} />
            </div>
          </>
        ) : (
          <>
            <div
              className={`workspace-region story-region${collapsedPanes.story ? ' is-collapsed' : ''}`}
              hidden={zen || codeTab === 'api'}
            >
              <StoryPane
                actions={actions}
                selectedActionId={selectedActionId}
                story={currentStory}
                selectedStepId={selectedStepId}
                error={pollError}
                onSelectAction={handleSelectAction}
                onSelectStep={handleSelectStep}
                pinnedActionIds={pinnedActionIds}
                onTogglePin={(actionId, pinned) => {
                  void pinAction(actionId, pinned)
                    .then(() => {
                      setPinnedActionIds((current) => {
                        const next = new Set(current)
                        if (pinned) next.add(actionId)
                        else next.delete(actionId)
                        return next
                      })
                    })
                    .catch(() => undefined)
                }}
                onExplain={(target) => {
                  setAiTarget(target)
                  setAiOpen(true)
                }}
                onCreateTest={(actionId) => setStoryTestActionId(actionId)}
                onSendToAgent={sendStoryToAgent}
                onCollapse={() => collapsePane('story')}
                collapseDisabled={openPaneCount <= 1}
                hidden={collapsedPanes.story}
                projectOpen={summary !== null}
                projectRoot={projectRoot}
              />
              {collapsedPanes.story ? (
                <CollapsedPaneStrip
                  label="Observed Story"
                  icon={<Maximize2 size={14} aria-hidden="true" />}
                  side="center"
                  onExpand={() => expandPane('story')}
                />
              ) : null}
            </div>

            <div
              className={`workspace-region code-region${collapsedPanes.code ? ' is-collapsed' : ''}`}
            >
              <CodePane
                source={sourceForLocation}
                location={location}
                loading={codeLoading}
                error={sourceErrorForLocation}
                drift={sourceDrift}
                emptyReason={unresolvedStep ? 'unresolved-step' : 'none'}
                activeTab={codeTab}
                onTabChange={(tab) => setCodeTab(tab)}
                theme={theme}
                zen={zen}
                onToggleZen={toggleZenMode}
                onCollapse={() => collapsePane('code')}
                collapseDisabled={openPaneCount <= 1}
                hidden={collapsedPanes.code}
                structure={
                  <StructurePane
                    key={`${summary?.root ?? 'no-project'}:${selectedStepUcm?.nodeId ?? 'none'}`}
                    projectRoot={summary?.root ?? null}
                    indexRevision={indexStatus?.indexedAtMs ?? null}
                    onOpenCode={handleOpenStructureSource}
                    focusNode={selectedStepUcm}
                  />
                }
                editor={
                  <WorkspaceProvider service={workspaceService}>
                    <EditorPane
                    key={summary?.root ?? 'no-project'}
                    workspaceService={workspaceService}
                    uiState={workspaceUiState}
                    session={workspaceSession ?? undefined}
                    projectRoot={summary?.root ?? null}
                    indexRevision={indexStatus?.indexedAtMs ?? null}
                    fileRevision={workspaceFileRevision}
                    theme={theme}
                    active={codeTab === 'editor'}
                    openRequest={editorOpenRequest}
                    onDirtyChange={handleEditorDirtyChange}
                    onDirtyPathsChange={setEditorDirtyPaths}
                    onActiveLocationChange={setEditorLocation}
                    zen={zen}
                    terminalCommand={terminalCommand}
                    onTerminalSessionsChange={handleTerminalSessionsChange}
                    testCommand={testCommand}
                    onTestActivityChange={handleTestActivityChange}
                    onQuickOpen={() => setQuickOpenOpen(true)}
                    quickOpenShortcut={keymap['quickopen.open'] ?? 'Mod+P'}
                    />
                  </WorkspaceProvider>
                }
                agent={
                  <Suspense
                    fallback={
                      <div className="agent-loading" role="status">
                        Loading agent…
                      </div>
                    }
                  >
                    <AgentPanel
                      key={summary?.root ?? 'no-project'}
                      projectRoot={summary?.root ?? null}
                      active={codeTab === 'agent' && !collapsedPanes.code}
                      providerRevision={agentProviderRevision}
                      onWorkspaceFilesChanged={handleWorkspaceFilesChanged}
                      onOpenMemory={() => openSkillsMemory('memory')}
                      skillsRevision={skillsRevision}
                      initialSessionId={
                        pendingOpenSession?.projectRoot === projectRoot
                          ? pendingOpenSession.sessionId
                          : undefined
                      }
                      onInitialSessionHandled={() => setPendingOpenSession(null)}
                      storyTarget={agentStoryTarget}
                      onStoryTargetHandled={() => setAgentStoryTarget(null)}
                      onOpenAiSettings={() => {
                        setAiTarget(null)
                        setAiOpen(true)
                      }}
                    />
                  </Suspense>
                }
                api={
                  <Suspense
                    fallback={
                      <div className="api-loading" role="status">
                        Loading API workspace…
                      </div>
                    }
                  >
                    <ApiWorkspace
                      key={summary?.root ?? 'no-project'}
                      active={codeTab === 'api' && !collapsedPanes.code}
                      theme={theme}
                      onDirtyChange={handleApiDirtyChange}
                    />
                  </Suspense>
                }
              />
              {collapsedPanes.code ? (
                <CollapsedPaneStrip
                  label="Source & Editing"
                  icon={<PanelRightOpen size={14} aria-hidden="true" />}
                  side="right"
                  onExpand={() => expandPane('code')}
                />
              ) : null}
            </div>
          </>
        )}
      </main> : null}
      <StoryTestDialog
        open={storyTestActionId !== null}
        actionId={storyTestActionId}
        actionLabel={
          actions.find((action) => action.id === storyTestActionId)?.label ?? null
        }
        onOpenChange={(open) => {
          if (!open) setStoryTestActionId(null)
        }}
        onOpenFile={openFileInEditor}
      />
      <LaunchSettingsDialog
        open={launchSettingsOpen}
        onOpenChange={setLaunchSettingsOpen}
        mode={launchMode}
        onModeChange={setLaunchMode}
        view={runPlanView}
        busy={busy !== null}
        error={runPlanError}
        onSave={handleSavePlan}
        program={program}
        args={args}
        port={port}
        onProgramChange={setProgram}
        onArgsChange={setArgs}
        onPortChange={setPort}
        tracingProjectOpen={summary !== null}
      />
      {previewExpanded ? (
        <PreviewFocusDialog
          open
          onOpenChange={setPreviewExpanded}
          session={session}
          opening={busy === 'preview'}
          disabled={busy !== null}
          error={previewError}
          onOpen={handleOpenPreview}
        />
      ) : null}
      <SearchOverlay
        key={summary?.root ?? 'no-project'}
        open={searchOpen}
        onOpenChange={setSearchOpen}
        projectOpen={summary !== null}
        indexRevision={indexStatus?.indexedAtMs ?? null}
        mode={searchMode}
        onModeChange={setSearchMode}
        dirtyPaths={editorDirtyPaths}
        onFilesChanged={() => setWorkspaceFileRevision((current) => current + 1)}
        onOpenSource={handleOpenStructureSource}
        onExplainSearch={(query) => {
          setAiTarget({ kind: 'search', query })
          setAiOpen(true)
        }}
      />
      {quickOpenOpen ? (
        <QuickOpen
          projectOpen={summary !== null}
          indexRevision={indexStatus?.indexedAtMs ?? null}
          onClose={() => setQuickOpenOpen(false)}
          onOpenFile={openFileInEditor}
        />
      ) : null}
      <OnceOpened open={aiOpen}>
        <AiSheet
          key={aiTarget ? JSON.stringify(aiTarget) : 'no-ai-target'}
          open={aiOpen}
          onOpenChange={setAiOpen}
          target={aiTarget}
          valuesMode={session?.valuesMode ?? false}
          side={aiTarget?.kind === 'search'}
          onOpenSource={handleOpenStructureSource}
          onProvidersChanged={() => {
            setAgentProviderRevision((current) => current + 1)
            void getCapabilities()
              .then((next) => {
                setCapabilities(next)
                setCapabilitiesError(null)
              })
              .catch((error) => setCapabilitiesError(errorMessage(error)))
          }}
        />
      </OnceOpened>
      <footer className="statusbar" aria-label="Status bar" hidden={zen || voiceMode || voiceSetup || voiceCodeOpen}>
        <span className={`status-mode${insertMode ? ' is-insert' : ''}`}>
          {insertMode ? 'INSERT' : 'NAVIGATE'}
        </span>
        <span className="statusbar-project">
          {project?.name ?? 'No project open'}
        </span>
        {editorLocation ? (
          <span className="statusbar-editor" title={editorLocation.path}>
            {editorLocation.path.split('/').pop()}:{editorLocation.line}
            {editorDirtyPaths.length > 0
              ? ` · ${editorDirtyPaths.length} unsaved`
              : ''}
          </span>
        ) : null}
        <span className="statusbar-spacer" />
        <span className="statusbar-hint">
          <kbd>{keymap['help.open'] ?? '?'}</kbd> Help
        </span>
        <span className="statusbar-hint">
          <kbd>{keymap['search.open'] ?? 'Mod+K'}</kbd> Search
        </span>
        <span className="statusbar-hint statusbar-hint-quick-open">
          <kbd>{keymap['quickopen.open'] ?? 'Mod+P'}</kbd> Quick open
        </span>
        <span className="statusbar-hint statusbar-hint-ai">
          <kbd>{keymap['ai.open'] ?? ''}</kbd> AI
        </span>
      </footer>
      {paletteOpen ? (
        <CommandPalette
          open
          onOpenChange={setPaletteOpen}
          commands={commands}
          keymap={keymap}
        />
      ) : null}
      {dataOpen ? (
        <Suspense fallback={null}>
          <DataDialog open onOpenChange={setDataOpen} />
        </Suspense>
      ) : null}
      {skillsMemoryOpen ? (
        <Suspense fallback={null}>
          <SkillsMemoryDialog
            key={`${projectRoot ?? 'no-project'}:${skillsRevision}`}
            open
            onOpenChange={handleSkillsMemoryOpenChange}
            projectRoot={projectRoot}
            initialTab={skillsMemoryTab}
            onDirtyChange={(dirty) => {
              skillsMemoryDirtyRef.current = dirty
            }}
            onOpenSourceSession={(sessionId) =>
              void requestOpenSession(sessionId, projectRoot)
            }
            onOpenSession={(sessionId, root) =>
              void requestOpenSession(sessionId, root)
            }
          />
        </Suspense>
      ) : null}
      {designOpen ? (
        <Suspense fallback={null}>
          <DesignDialog
            open
            onOpenChange={setDesignOpen}
            theme={theme}
            onCycleTheme={() => cycleThemeNow()}
          />
        </Suspense>
      ) : null}
      <OnceOpened open={pluginsOpen}>
        <PluginsRemoteDialog
          open={pluginsOpen}
          onOpenChange={setPluginsOpen}
          onCatalogChanged={() => void refreshPluginCommands()}
        />
      </OnceOpened>
      <OnceOpened open={messagingOpen}>
        <MessagingDialog
          open={messagingOpen}
          onOpenChange={setMessagingOpen}
        />
      </OnceOpened>
      <OnceOpened open={modelsOpen}>
        <ModelsDialog
          open={modelsOpen}
          onOpenChange={(open) => {
            setModelsOpen(open)
            if (!open && typeof localStorage !== 'undefined') {
              localStorage.setItem('elucid.models.intro.v1', '1')
            }
          }}
          onStartVoice={() => {
            setModelsOpen(false)
            setVoiceSetup(false)
            setVoiceMode(true)
          }}
          onOpenVoiceSetup={() => {
            setModelsOpen(false)
            setVoiceMode(false)
            setVoiceSetup(true)
          }}
        />
      </OnceOpened>
      {keymapOpen ? (
        <KeymapDialog
          open
          onOpenChange={(open) => {
            setKeymapOpen(open)
            if (!open) {
              setCapturingCommand(null)
              captureLeader.current = false
            }
          }}
          keymap={keymap}
          capturingId={capturingCommand}
          onStartCapture={(id) => {
            setCapturingCommand(id)
            captureLeader.current = false
          }}
          onCancelCapture={() => {
            setCapturingCommand(null)
            captureLeader.current = false
          }}
          onReset={() => {
            setKeymap(resetKeymap())
            setCapturingCommand(null)
            captureLeader.current = false
          }}
        />
      ) : null}
    </div>
  )
}
