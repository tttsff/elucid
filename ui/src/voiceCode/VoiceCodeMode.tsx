import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from 'react'
import { open as openFolderDialog } from '@tauri-apps/plugin-dialog'
import { currentMonitor, getCurrentWindow } from '@tauri-apps/api/window'
import {
  AlertTriangle,
  Box,
  Check,
  Code2,
  Download,
  ExternalLink,
  Eye,
  EyeOff,
  FileText,
  FolderOpen,
  History,
  LoaderCircle,
  Mic,
  MicOff,
  Monitor,
  MousePointer2,
  Play,
  Plus,
  RefreshCw,
  RotateCcw,
  Send,
  Smartphone,
  Sparkles,
  Square,
  Tablet,
  Volume2,
  VolumeX,
  X,
} from 'lucide-react'
import {
  approveAgentTool,
  cancelAgent,
  captureScreen,
  createAgentSession,
  createVoiceCodeSnapshot,
  evaluateForm,
  exportForm,
  getAiProviders,
  getVoiceCodePreview,
  getVoiceStatus,
  listAiModels,
  listVoiceCodeSnapshots,
  hushVoiceLive,
  openExternal,
  openProject,
  readVoiceCodeFile,
  restoreVoiceCodeSnapshot,
  saveAiProvider,
  sayVoiceLive,
  sendVoiceCodeMessage,
  startVoiceLive,
  stopVoiceLive,
  voiceCodeNewProject,
  writeVoiceCodeForm,
} from '../api'
import type {
  AgentStreamEvent,
  AiProvider,
  FormExport,
  FormPreview,
  ProjectSummary,
  VoiceCodeFileContent,
  VoiceCodePreview,
  VoiceCodeSnapshot,
  VoiceLiveEvent,
  VoiceStatus,
} from '../types'
import { speakableText } from '../voice'
import { readVoicePreferences, writeVoicePreferences } from '../voice/preferences'
import { cropImageDataUrl, isVisionProvider, loadImage, previewCropRect } from './vision'
import {
  approvalDecision,
  approvalQuestion,
  defaultProvider,
  providerLabel,
} from '../voice/runtime'

type VoiceCodeModeProps = {
  onExit: () => void
  project: ProjectSummary | null
  onProjectChange: (project: ProjectSummary) => void
  onOpenModels?: () => void
  onOpenVoiceSetup?: () => void
}

type ChatEntry = {
  id: string
  role: 'user' | 'assistant' | 'notice'
  text: string
  tool?: string
  image?: string
}

type PendingApproval = {
  callId: string
  tool: string
  summary: string
  detail?: string
  diff?: string | null
}

type PickedElement = {
  selector: string
  tag: string
  id: string
  classes: string
  text: string
}

type PreviewTab = 'preview' | 'form' | 'files' | 'timeline'
type DeviceWidth = 'desktop' | 'tablet' | 'phone'

const FORM_VIEWS = ['quad', 'iso', 'front', 'back', 'left', 'right', 'top'] as const
const FORM_MODES = ['shaded', 'wire', 'section', 'scale'] as const
const FORM_EXPORTS = ['glb', 'stl', 'obj', '3mf', 'step', 'svg', 'png'] as const

const SUGGESTIONS = [
  {
    label: 'Coffee shop landing page',
    prompt:
      'Build a polished landing page for a small coffee shop called Moss & Bean: hero, menu cards, opening hours and a contact section.',
  },
  {
    label: 'Todo app',
    prompt:
      'Build a beautiful todo app with add, complete, filter and delete, saved in localStorage, with a clean modern interface.',
  },
  {
    label: '3D chess pawn',
    prompt:
      'Create a 3D chess pawn in model.form with a stepped base, tapered body, collar and sphere head, using the Form language.',
  },
  {
    label: '3D mug',
    prompt:
      'Create a 3D coffee mug in model.form: rounded body, open top, handle, matching saucer and a subtle material.',
  },
]

function errorMessage(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return 'Something went wrong.'
}

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B'
  if (bytes < 1024) return `${bytes} B`
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`
}

function describePicked(element: PickedElement): string {
  const bits = [element.selector]
  if (element.text) bits.push(`text "${element.text}"`)
  if (element.classes) bits.push(`classes "${element.classes}"`)
  return bits.join(', ')
}

function formScriptLooksPresent(preview: VoiceCodePreview | null): boolean {
  return !!preview?.formScript && preview.formScript.trim().length > 0
}

export function VoiceCodeMode({
  onExit,
  project,
  onProjectChange,
  onOpenModels,
  onOpenVoiceSetup,
}: VoiceCodeModeProps) {
  const [providers, setProviders] = useState<AiProvider[]>([])
  const [providerId, setProviderId] = useState('')
  const [models, setModels] = useState<string[]>([])
  const [modelError, setModelError] = useState<string | null>(null)
  const [preferences, setPreferences] = useState(readVoicePreferences)
  const [speakReplies, setSpeakReplies] = useState(preferences.speak)
  const [voiceStatus, setVoiceStatus] = useState<VoiceStatus | null>(null)
  const [listening, setListening] = useState(false)
  const [listeningBusy, setListeningBusy] = useState(false)
  const [voiceLevel, setVoiceLevel] = useState(0)
  const [partial, setPartial] = useState('')
  const [voiceError, setVoiceError] = useState<string | null>(null)
  const [draft, setDraft] = useState('')
  const [visionOverride, setVisionOverride] = useState<boolean | null>(() => {
    try {
      const saved = localStorage.getItem('elucid.voiceCode.vision.v1')
      return saved === '1' ? true : saved === '0' ? false : null
    } catch {
      return null
    }
  })
  const [entries, setEntries] = useState<ChatEntry[]>([])
  const [streaming, setStreaming] = useState('')
  const [running, setRunning] = useState(false)
  const [activity, setActivity] = useState('')
  const [approval, setApproval] = useState<PendingApproval | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [tab, setTab] = useState<PreviewTab>('preview')
  const [preview, setPreview] = useState<VoiceCodePreview | null>(null)
  const [previewError, setPreviewError] = useState<string | null>(null)
  const [reloadKey, setReloadKey] = useState(0)
  const [device, setDevice] = useState<DeviceWidth>('desktop')
  const [picking, setPicking] = useState(false)
  const [picked, setPicked] = useState<PickedElement | null>(null)
  const [consoleErrors, setConsoleErrors] = useState<string[]>([])
  const [form, setForm] = useState<FormPreview | null>(null)
  const [formDraft, setFormDraft] = useState('')
  const [formDirty, setFormDirty] = useState(false)
  const [formView, setFormView] = useState<(typeof FORM_VIEWS)[number]>('quad')
  const [formMode, setFormMode] = useState<(typeof FORM_MODES)[number]>('shaded')
  const [showBlueprint, setShowBlueprint] = useState(false)
  const [formSaving, setFormSaving] = useState(false)
  const [formError, setFormError] = useState<string | null>(null)
  const [exporting, setExporting] = useState<string | null>(null)
  const [exportMessage, setExportMessage] = useState<string | null>(null)
  const [snapshots, setSnapshots] = useState<VoiceCodeSnapshot[]>([])
  const [selectedFile, setSelectedFile] = useState<string | null>(null)
  const [fileContent, setFileContent] = useState<VoiceCodeFileContent | null>(null)
  const [fileError, setFileError] = useState<string | null>(null)
  const [newProjectOpen, setNewProjectOpen] = useState(false)
  const [newProjectName, setNewProjectName] = useState('my-app')
  const [creatingProject, setCreatingProject] = useState(false)
  const [restoring, setRestoring] = useState<string | null>(null)
  const [notice, setNotice] = useState<string | null>(null)

  const iframeRef = useRef<HTMLIFrameElement | null>(null)
  const sessionRef = useRef<string | null>(null)
  const queuedRef = useRef<string | null>(null)
  const streamingRef = useRef('')
  const refreshTimerRef = useRef<number | null>(null)
  const entryIdRef = useRef(0)
  const providerRef = useRef<AiProvider | null>(null)
  const approvalRef = useRef<PendingApproval | null>(null)
  const activeRef = useRef(true)
  const pickedRef = useRef<PickedElement | null>(null)
  const entriesEndRef = useRef<HTMLDivElement | null>(null)
  const runningRef = useRef(false)
  const sendPromptRef = useRef<(prompt: string, origin?: 'typed' | 'voice' | 'queued') => Promise<void>>(
    async () => undefined,
  )

  const provider = providers.find((item) => item.id === providerId) ?? null
  const projectRoot = project?.root ?? ''
  const attachPreview = visionOverride ?? isVisionProvider(provider)
  providerRef.current = provider
  approvalRef.current = approval
  pickedRef.current = picked

  const pushEntry = useCallback((entry: Omit<ChatEntry, 'id'>) => {
    entryIdRef.current += 1
    const id = `entry-${entryIdRef.current}`
    setEntries((current) => [...current, { ...entry, id }])
  }, [])

  const loadSnapshots = useCallback(async () => {
    try {
      setSnapshots(await listVoiceCodeSnapshots())
    } catch {
      // Snapshots are optional when no project is open yet.
    }
  }, [])

  const refreshPreview = useCallback(async () => {
    if (!projectRoot) {
      setPreview(null)
      return
    }
    try {
      const next = await getVoiceCodePreview()
      if (!activeRef.current) return
      setPreview(next)
      setPreviewError(null)
    } catch (reason) {
      if (activeRef.current) setPreviewError(errorMessage(reason))
    }
  }, [projectRoot])

  const scheduleRefresh = useCallback(() => {
    if (refreshTimerRef.current !== null) window.clearTimeout(refreshTimerRef.current)
    refreshTimerRef.current = window.setTimeout(() => {
      refreshTimerRef.current = null
      void refreshPreview()
    }, 220)
  }, [refreshPreview])

  const reloadProviders = useCallback(async () => {
    try {
      const list = await getAiProviders()
      setProviders(list)
      const saved = localStorage.getItem('elucid.voiceCode.provider.v1') ?? ''
      setProviderId((current) => {
        if (list.some((item) => item.id === current)) return current
        if (list.some((item) => item.id === saved)) return saved
        return defaultProvider(list)?.id ?? ''
      })
    } catch (reason) {
      setModelError(errorMessage(reason))
    }
  }, [])

  const reloadVoiceStatus = useCallback(async () => {
    try {
      setVoiceStatus(await getVoiceStatus())
    } catch {
      setVoiceStatus(null)
    }
  }, [])

  useEffect(() => {
    activeRef.current = true
    void reloadProviders()
    void reloadVoiceStatus()
    void loadSnapshots()
    return () => {
      activeRef.current = false
      if (refreshTimerRef.current !== null) window.clearTimeout(refreshTimerRef.current)
      void stopVoiceLive().catch(() => undefined)
    }
  }, [loadSnapshots, reloadProviders, reloadVoiceStatus])

  useEffect(() => {
    if (!providerId) {
      setModels([])
      return
    }
    localStorage.setItem('elucid.voiceCode.provider.v1', providerId)
    let over = false
    listAiModels(providerId)
      .then((next) => {
        if (!over) setModels(next)
      })
      .catch(() => {
        if (!over) setModels([])
      })
    return () => {
      over = true
    }
  }, [providerId])

  useEffect(() => {
    if (!projectRoot) {
      setPreview(null)
      return
    }
    sessionRef.current = null
    setEntries([])
    setPreview(null)
    setForm(null)
    setFormDraft('')
    setFormDirty(false)
    setSelectedFile(null)
    setFileContent(null)
    setConsoleErrors([])
    void refreshPreview()
    void loadSnapshots()
  }, [projectRoot, loadSnapshots, refreshPreview])

  const previewRevision = preview?.revision
  useEffect(() => {
    if (!previewRevision) return
    setConsoleErrors([])
  }, [previewRevision])

  // Evaluate the Form model whenever the script or view changes.
  useEffect(() => {
    const script = preview?.formScript ?? ''
    if (!script.trim()) {
      setForm(null)
      setFormError(null)
      return
    }
    let live = true
    evaluateForm(script, formView, 760, formMode)
      .then((next) => {
        if (!live) return
        setForm(next)
        setFormError(null)
      })
      .catch((reason) => {
        if (live) setFormError(errorMessage(reason))
      })
    return () => {
      live = false
    }
  }, [preview?.revision, preview?.formScript, formView, formMode])

  useEffect(() => {
    if (!preview?.formScript) {
      if (!formDirty) setFormDraft('')
      return
    }
    if (!formDirty) setFormDraft(preview.formScript)
    // formDirty is intentionally read, not a trigger: typing must not reload the preview.
    // oxlint-disable-next-line react-hooks/exhaustive-deps
  }, [preview?.formScript, preview?.revision])

  useEffect(() => {
    entriesEndRef.current?.scrollIntoView?.({ block: 'end' })
  }, [entries, streaming, activity])

  useEffect(() => {
    const handler = (event: MessageEvent) => {
      if (!iframeRef.current || event.source !== iframeRef.current.contentWindow) return
      const data = event.data as Record<string, unknown> | null
      if (!data || data.source !== 'elucid-preview') return
      if (data.type === 'pick') {
        setPicked({
          selector: String(data.selector ?? ''),
          tag: String(data.tag ?? ''),
          id: String(data.id ?? ''),
          classes: String(data.classes ?? ''),
          text: String(data.text ?? ''),
        })
        setPicking(false)
      } else if (data.type === 'error' || (data.type === 'console' && data.level === 'error')) {
        const message = String(data.message ?? '').trim()
        if (!message) return
        setConsoleErrors((current) =>
          current.includes(message) ? current : [...current.slice(-7), message],
        )
      }
    }
    window.addEventListener('message', handler)
    return () => window.removeEventListener('message', handler)
  }, [])

  useEffect(() => {
    const windowRef = iframeRef.current?.contentWindow
    if (!windowRef) return
    windowRef.postMessage({ source: 'elucid-parent', type: 'pick', enabled: picking }, '*')
  }, [picking, preview?.revision])

  const resolveApproval = useCallback(
    async (decision: 'approve' | 'deny') => {
      const current = approvalRef.current
      if (!current) return
      setApproval(null)
      approvalRef.current = null
      try {
        await approveAgentTool(current.callId, decision)
        pushEntry({
          role: 'notice',
          text: decision === 'approve' ? `Approved: ${current.summary}` : `Denied: ${current.summary}`,
          tool: current.tool,
        })
      } catch (reason) {
        setError(errorMessage(reason))
      }
    },
    [pushEntry],
  )

  const handleVoiceEvent = useCallback(
    (event: VoiceLiveEvent) => {
      if (!activeRef.current) return
      switch (event.type) {
        case 'partial':
          setPartial(event.text)
          break
        case 'hearing':
          setPartial('…')
          break
        case 'level':
          setVoiceLevel(event.level)
          break
        case 'speaking':
          break
        case 'quiet':
          break
        case 'wake':
          if (event.dormant) setPartial('')
          break
        case 'problem':
          setVoiceError(event.message)
          break
        case 'stopped':
          setListening(false)
          setPartial('')
          if (event.error) setVoiceError(event.error)
          break
        case 'heard': {
          setPartial('')
          setVoiceLevel(0)
          const text = (event.rest || event.text || '').trim()
          if (event.control === 'stop') {
            void cancelAgent(sessionRef.current ?? undefined).catch(() => undefined)
            break
          }
          if (!text || text === '…') break
          if (approvalRef.current) {
            const decision = approvalDecision(text)
            if (decision) void resolveApproval(decision)
            break
          }
          if (runningRef.current) {
            queuedRef.current = text
            break
          }
          void sendPromptRef.current(text, 'voice')
          break
        }
        default:
          break
      }
    },
    [resolveApproval],
  )

  // Keep the latest sendPrompt reachable from the voice event callback.
  runningRef.current = running

  const toggleListening = useCallback(async () => {
    if (listeningBusy) return
    setVoiceError(null)
    if (listening) {
      await stopVoiceLive().catch((reason) => setVoiceError(errorMessage(reason)))
      setListening(false)
      return
    }
    if (voiceStatus && !voiceStatus.sttConfigured) {
      setVoiceError('Speech recognition is not configured. Open Voice setup to choose TinyASR or an endpoint.')
      return
    }
    setListeningBusy(true)
    try {
      await startVoiceLive(preferences.consentRemote, handleVoiceEvent)
      setListening(true)
    } catch (reason) {
      setVoiceError(errorMessage(reason))
      setListening(false)
    } finally {
      setListeningBusy(false)
    }
  }, [handleVoiceEvent, listening, listeningBusy, preferences.consentRemote, voiceStatus])

  const capturePreviewForModel = useCallback(async (): Promise<string | null> => {
    if (tab === 'form' && form?.ok && form.renderPng) {
      return `data:image/png;base64,${form.renderPng}`
    }
    const frame = iframeRef.current
    if (preview?.indexHtml && frame) {
      let shotUrl = ''
      try {
        const shot = await captureScreen()
        shotUrl = shot.dataUrl
        const rect = frame.getBoundingClientRect()
        const windowHandle = getCurrentWindow()
        const scale = await windowHandle.scaleFactor()
        const inner = await windowHandle.innerPosition()
        const monitor = await currentMonitor()
        if (monitor) {
          const image = await loadImage(shot.dataUrl)
          const crop = previewCropRect(
            rect,
            inner,
            monitor.position,
            monitor.size,
            monitor.scaleFactor || scale,
            { width: image.naturalWidth, height: image.naturalHeight },
          )
          if (crop) return cropImageDataUrl(image, crop)
        }
        return shot.dataUrl
      } catch {
        if (shotUrl) return shotUrl
        // Fall back to the 3D render below when the screenshot cannot be taken.
      }
    }
    if (form?.ok && form.renderPng) {
      return `data:image/png;base64,${form.renderPng}`
    }
    return null
  }, [form, preview?.indexHtml, tab])

  const toggleAttachPreview = useCallback(() => {
    const next = !attachPreview
    setVisionOverride(next)
    try {
      localStorage.setItem('elucid.voiceCode.vision.v1', next ? '1' : '0')
    } catch {
      // The toggle still works for this session.
    }
  }, [attachPreview])

  const sendPrompt = useCallback(
    async (raw: string, origin: 'typed' | 'voice' | 'queued' = 'typed') => {
      const prompt = raw.trim()
      if (!prompt) return
      if (!project) {
        setError('Create or open a project first.')
        return
      }
      const activeProvider = providerRef.current
      if (!activeProvider) {
        setError('Connect an AI model first (Models & AI).')
        return
      }
      if (!activeProvider.local && !preferences.consentRemote) {
        setError('Allow remote AI APIs to use a paid provider in Voice Code Mode.')
        return
      }
      if (runningRef.current) {
        queuedRef.current = prompt
        return
      }
      setError(null)
      setNotice(null)
      setConsoleErrors([])
      let previewImage: string | null = null
      if (attachPreview) {
        previewImage = await capturePreviewForModel()
      }
      pushEntry({ role: 'user', text: prompt, image: previewImage ?? undefined })
      setRunning(true)
      runningRef.current = true
      setStreaming('')
      streamingRef.current = ''
      setActivity('Thinking…')
      setApproval(null)
      approvalRef.current = null
      setPicked(null)
      pickedRef.current = null
      if (origin === 'voice') setPartial('')

      const selected = pickedRef.current
      const selectedNote = selected ? `\n\n(Selected element in the live preview: ${describePicked(selected)})` : ''
      const agentPrompt = `${prompt}${selectedNote}`

      try {
        if (preview && preview.files.length > 0) {
          try {
            await createVoiceCodeSnapshot(prompt.slice(0, 140))
            await loadSnapshots()
          } catch {
            // A failed snapshot must never block the build.
          }
        }
        sessionRef.current ??= (await createAgentSession('build')).id
        const sessionId = sessionRef.current
        let firstDelta = true
        await sendVoiceCodeMessage(
          {
            sessionId,
            prompt: agentPrompt,
            profileId: activeProvider.id,
            consentRemote: preferences.consentRemote,
            skillActivations: [],
            contextItems: [],
            images: previewImage ? [previewImage] : [],
          },
          (event: AgentStreamEvent) => {
            if (event.type === 'delta') {
              if (firstDelta) {
                firstDelta = false
                setActivity('')
              }
              streamingRef.current += event.text
              setStreaming(streamingRef.current)
              return
            }
            if (event.type === 'message') {
              const message = event.message
              if (message.role !== 'assistant') return
              const content = message.content.trim()
              const metadata = message.metadata as { toolCall?: { summary?: string; name?: string } } | null
              const toolCall = metadata?.toolCall
              if (content) pushEntry({ role: 'assistant', text: content, tool: toolCall?.name })
              streamingRef.current = ''
              setStreaming('')
              if (toolCall) {
                setActivity(`${toolCall.summary ?? toolCall.name ?? 'Working'}…`)
              } else {
                setActivity('')
                if (speakReplies && content) {
                  void sayVoiceLive(speakableText(content), null, false).catch(() => undefined)
                }
              }
              scheduleRefresh()
              return
            }
            if (event.type === 'approval_requested') {
              const details = (event.details ?? {}) as Record<string, unknown>
              const field = (name: string): string | undefined =>
                typeof details[name] === 'string' ? (details[name] as string) : undefined
              if (event.tool === 'write_file' || event.tool === 'write_local_file') {
                // Writes inside the generated project are approved automatically.
                setActivity(`Writing ${field('path') ?? 'file'}…`)
                void approveAgentTool(event.callId, 'approve').catch((reason) =>
                  setError(errorMessage(reason)),
                )
                scheduleRefresh()
                return
              }
              const detail = field('command') ?? field('path') ?? field('text')
              const pending = {
                callId: event.callId,
                tool: event.tool,
                summary: event.summary,
                detail,
                diff: event.diff,
              }
              setApproval(pending)
              approvalRef.current = pending
              setActivity('')
              if (speakReplies) {
                void sayVoiceLive(approvalQuestion(event.tool, event.details, 'en'), null, false).catch(
                  () => undefined,
                )
              }
              return
            }
            if (event.type === 'error') {
              setError(event.message)
            }
          },
        )
      } catch (reason) {
        setError(errorMessage(reason))
      } finally {
        setRunning(false)
        runningRef.current = false
        setStreaming('')
        streamingRef.current = ''
        setActivity('')
        setApproval(null)
        approvalRef.current = null
        scheduleRefresh()
        void loadSnapshots()
        const queued = queuedRef.current
        queuedRef.current = null
        if (queued) window.setTimeout(() => void sendPromptRef.current(queued, 'queued'), 60)
      }
    },
    [
      attachPreview,
      capturePreviewForModel,
      loadSnapshots,
      preferences.consentRemote,
      preview,
      project,
      pushEntry,
      scheduleRefresh,
      speakReplies,
    ],
  )
  sendPromptRef.current = sendPrompt

  const changeModel = async (model: string) => {
    if (!provider) return
    try {
      const updated = await saveAiProvider({
        id: provider.id,
        name: provider.name,
        kind: provider.kind,
        baseUrl: provider.baseUrl,
        model,
        timeoutMs: provider.timeoutMs,
        contextTokens: provider.contextTokens,
        isDefault: provider.isDefault,
      })
      setProviders((current) => current.map((item) => (item.id === updated.id ? updated : item)))
      void reloadProviders()
    } catch (reason) {
      setModelError(errorMessage(reason))
    }
  }

  const createProject = async () => {
    setCreatingProject(true)
    setError(null)
    try {
      const opened = await voiceCodeNewProject(newProjectName)
      onProjectChange(opened)
      setNewProjectOpen(false)
    } catch (reason) {
      setError(errorMessage(reason))
    } finally {
      setCreatingProject(false)
    }
  }

  const openFolder = async () => {
    try {
      const selection = await openFolderDialog({ directory: true, multiple: false })
      if (typeof selection !== 'string' || !selection) return
      const opened = await openProject(selection)
      onProjectChange(opened)
    } catch (reason) {
      setError(errorMessage(reason))
    }
  }

  const saveForm = async () => {
    setFormSaving(true)
    setFormError(null)
    setExportMessage(null)
    try {
      const next = await writeVoiceCodeForm(formDraft)
      setPreview(next)
      setFormDirty(false)
      const evaluated = await evaluateForm(formDraft, formView, 760, formMode)
      setForm(evaluated)
    } catch (reason) {
      setFormError(errorMessage(reason))
    } finally {
      setFormSaving(false)
    }
  }

  const startStarterModel = async () => {
    const starter =
      'bracket = box(4, 2, 0.4)\n  | cut(cyl(0.5, 1))\n  | cut(cyl(0.25, 1), at=[(-1.4, -0.5, 0), (-1.4, 0.5, 0), (1.4, -0.5, 0), (1.4, 0.5, 0)])\n  | mat("steel", color=(0.55, 0.68, 0.85), metallic=0.85, roughness=0.3)\n'
    setFormDraft(starter)
    setFormDirty(true)
    setTab('form')
    try {
      const next = await writeVoiceCodeForm(starter)
      setPreview(next)
      setFormDirty(false)
    } catch (reason) {
      setFormError(errorMessage(reason))
    }
  }

  const doExport = async (format: string) => {
    const script = preview?.formScript ?? formDraft
    if (!script.trim()) return
    setExporting(format)
    setExportMessage(null)
    try {
      const result: FormExport = await exportForm(script, format, 'model')
      setExportMessage(`Saved exports/${result.path.split('/').pop() ?? `model.${format}`} (${formatBytes(result.bytes)})`)
    } catch (reason) {
      setFormError(errorMessage(reason))
    } finally {
      setExporting(null)
    }
  }

  const restore = async (id: string) => {
    setRestoring(id)
    setError(null)
    try {
      const restored = await restoreVoiceCodeSnapshot(id)
      setNotice(`Restored snapshot: ${restored.label || restored.id}`)
      await refreshPreview()
    } catch (reason) {
      setError(errorMessage(reason))
    } finally {
      setRestoring(null)
    }
  }

  const openFile = async (path: string) => {
    setSelectedFile(path)
    setFileError(null)
    try {
      setFileContent(await readVoiceCodeFile(path))
    } catch (reason) {
      setFileContent(null)
      setFileError(errorMessage(reason))
    }
  }

  const togglePreviewPick = useCallback(() => {
    setPicking((current) => !current)
  }, [])

  const previewPath = useMemo(() => {
    if (!preview) return ''
    const separator = preview.url.includes('?') ? '&' : '?'
    return `${preview.url}${separator}v=${preview.revision}&r=${reloadKey}`
  }, [preview, reloadKey])

  const selectedModel = provider?.model ?? ''
  const deviceWidth = device === 'desktop' ? '100%' : device === 'tablet' ? '834px' : '390px'
  const hasForm = formScriptLooksPresent(preview)
  const sttConfigured = voiceStatus?.sttConfigured ?? true

  const sendDraft = () => {
    const text = draft.trim()
    if (!text) return
    setDraft('')
    void sendPrompt(text, 'typed')
  }

  return (
    <section className="voice-code" aria-label="Voice Code">
      <header className="voice-code-header">
        <div className="voice-code-identity">
          <span className="brand-mark" aria-hidden="true">
            <Sparkles size={15} />
          </span>
          <div>
            <h1>Voice Code</h1>
            <p>Describe it by voice. Watch it build live. Ask for changes in real time.</p>
          </div>
        </div>
        <div className="voice-code-project">
          <span className="voice-code-project-name">
            <Code2 size={14} aria-hidden="true" /> {project ? project.root.split('/').pop() : 'No project yet'}
          </span>
          <button type="button" className="vc-button" onClick={() => setNewProjectOpen(true)}>
            <Plus size={14} aria-hidden="true" /> New project
          </button>
          <button type="button" className="vc-button" onClick={() => void openFolder()}>
            <FolderOpen size={14} aria-hidden="true" /> Open folder
          </button>
        </div>
        <div className="voice-code-models">
          <label>
            Model
            <select
              value={providerId}
              onChange={(event) => setProviderId(event.target.value)}
              aria-label="Voice Code AI provider"
            >
              <option value="">Choose provider</option>
              {providers.map((item) => (
                <option key={item.id} value={item.id}>
                  {providerLabel(item)}
                </option>
              ))}
            </select>
          </label>
          {provider ? (
            <select
              value={selectedModel}
              onChange={(event) => void changeModel(event.target.value)}
              aria-label="Voice Code model"
            >
              {models.length > 0 && !models.includes(selectedModel) ? (
                <option value={selectedModel}>{selectedModel}</option>
              ) : null}
              {models.length > 0 ? (
                models.map((item) => (
                  <option key={item} value={item}>
                    {item}
                  </option>
                ))
              ) : (
                <option value={selectedModel}>{selectedModel || 'Default'}</option>
              )}
            </select>
          ) : null}
          {provider && !provider.local ? (
            <label className="vc-consent">
              <input
                type="checkbox"
                checked={preferences.consentRemote}
                onChange={(event) => {
                  const next = { ...preferences, consentRemote: event.target.checked }
                  setPreferences(next)
                  writeVoicePreferences(next)
                }}
              />
              Allow remote API
            </label>
          ) : null}
          {onOpenModels ? (
            <button type="button" className="vc-link" onClick={onOpenModels}>
              Models &amp; AI…
            </button>
          ) : null}
          {modelError ? <span className="vc-inline-error">{modelError}</span> : null}
        </div>
        <div className="voice-code-header-actions">
          {onOpenVoiceSetup ? (
            <button type="button" className="vc-button" onClick={onOpenVoiceSetup}>
              Voice setup
            </button>
          ) : null}
          <button type="button" className="vc-button" onClick={onExit}>
            Project mode
          </button>
        </div>
      </header>

      {newProjectOpen ? (
        <div className="vc-dialog-backdrop" role="presentation">
          <form
            className="vc-dialog"
            role="dialog"
            aria-label="New project"
            onSubmit={(event) => {
              event.preventDefault()
              void createProject()
            }}
          >
            <h2>Start a new project</h2>
            <p>Creates a folder under ~/Elucid Projects and opens it here.</p>
            <label>
              Project name
              <input
                value={newProjectName}
                onChange={(event) => setNewProjectName(event.target.value)}
                autoFocus
                placeholder="my-app"
              />
            </label>
            <div className="vc-dialog-actions">
              <button type="button" className="vc-button" onClick={() => setNewProjectOpen(false)}>
                Cancel
              </button>
              <button type="submit" className="vc-primary" disabled={creatingProject || !newProjectName.trim()}>
                {creatingProject ? <LoaderCircle size={14} className="spin" aria-hidden="true" /> : <Plus size={14} aria-hidden="true" />}
                Create project
              </button>
            </div>
          </form>
        </div>
      ) : null}

      <div className="voice-code-body">
        <aside className="voice-code-chat" aria-label="Voice and conversation">
          <div className="vc-voice-bar">
            <button
              type="button"
              className={`vc-mic${listening ? ' is-listening' : ''}`}
              onClick={() => void toggleListening()}
              disabled={listeningBusy}
              aria-label={listening ? 'Stop listening' : 'Start listening'}
              title={sttConfigured ? undefined : 'Configure speech recognition in Voice setup'}
            >
              {listeningBusy ? (
                <LoaderCircle size={16} className="spin" aria-hidden="true" />
              ) : listening ? (
                <Mic size={16} aria-hidden="true" />
              ) : (
                <MicOff size={16} aria-hidden="true" />
              )}
            </button>
            <div className="vc-voice-status">
              <strong>{listening ? 'Listening' : 'Talk to build'}</strong>
              <span>
                {partial
                  ? partial
                  : listening
                    ? 'Say what to build, or ask for a change.'
                    : 'Click the mic and speak, or type below.'}
              </span>
              {listening ? (
                <span className="vc-level" aria-hidden="true">
                  <span style={{ width: `${Math.round(Math.min(1, Math.max(0, voiceLevel)) * 100)}%` }} />
                </span>
              ) : null}
            </div>
            <button
              type="button"
              className="vc-icon-button"
              onClick={() => {
                const next = { ...preferences, speak: !speakReplies }
                setSpeakReplies(next.speak)
                setPreferences(next)
                writeVoicePreferences(next)
                if (!next.speak) void hushVoiceLive().catch(() => undefined)
              }}
              aria-label={speakReplies ? 'Mute spoken replies' : 'Speak replies'}
              title={speakReplies ? 'Spoken replies on' : 'Spoken replies off'}
            >
              {speakReplies ? <Volume2 size={15} aria-hidden="true" /> : <VolumeX size={15} aria-hidden="true" />}
            </button>
          </div>
          {voiceError ? (
            <p className="vc-banner is-error" role="alert">
              <AlertTriangle size={14} aria-hidden="true" /> {voiceError}
            </p>
          ) : null}

          <div className="vc-transcript" aria-live="polite">
            {!project ? (
              <div className="vc-empty-card">
                <Sparkles size={18} aria-hidden="true" />
                <h2>What should we build?</h2>
                <p>Create a project to start. Then speak or type what you want, and watch it appear live.</p>
                <div className="vc-suggestions">
                  {SUGGESTIONS.map((item) => (
                    <button
                      key={item.label}
                      type="button"
                      className="vc-suggestion"
                      onClick={() => {
                        void navigator.clipboard?.writeText(item.prompt).catch(() => undefined)
                        setNewProjectOpen(true)
                        setDraft(item.prompt)
                      }}
                    >
                      {item.label}
                    </button>
                  ))}
                </div>
              </div>
            ) : entries.length === 0 && !running ? (
              <div className="vc-empty-card">
                <Sparkles size={18} aria-hidden="true" />
                <h2>Describe it. See it live.</h2>
                <p>Ask for a website, app or 3D model. Everything updates in the playground beside you.</p>
                <div className="vc-suggestions">
                  {SUGGESTIONS.map((item) => (
                    <button
                      key={item.label}
                      type="button"
                      className="vc-suggestion"
                      onClick={() => void sendPrompt(item.prompt, 'typed')}
                    >
                      {item.label}
                    </button>
                  ))}
                </div>
              </div>
            ) : null}
            {entries.map((entry) => (
              <article key={entry.id} className={`vc-message is-${entry.role}`}>
                {entry.role === 'notice' ? (
                  <Check size={13} aria-hidden="true" />
                ) : null}
                <div>
                  {entry.tool ? <span className="vc-tool-tag">{entry.tool}</span> : null}
                  {entry.image ? (
                    <img
                      className="vc-message-image"
                      src={entry.image}
                      alt="Preview seen by the model"
                    />
                  ) : null}
                  <p>{entry.text}</p>
                </div>
              </article>
            ))}
            {streaming ? (
              <article className="vc-message is-assistant is-streaming">
                <p>{streaming}</p>
              </article>
            ) : null}
            {running && activity ? (
              <div className="vc-activity" role="status">
                <LoaderCircle size={13} className="spin" aria-hidden="true" /> {activity}
              </div>
            ) : null}
            <div ref={entriesEndRef} />
          </div>

          {approval ? (
            <div className="vc-approval" role="alert">
              <div className="vc-approval-head">
                <AlertTriangle size={14} aria-hidden="true" />
                <strong>{approval.summary}</strong>
              </div>
              {approval.detail ? <code>{approval.detail}</code> : null}
              {approval.diff ? (
                <details>
                  <summary>Show diff</summary>
                  <pre>{approval.diff}</pre>
                </details>
              ) : null}
              <div className="vc-approval-actions">
                <button type="button" className="vc-primary" onClick={() => void resolveApproval('approve')}>
                  Approve
                </button>
                <button type="button" className="vc-button" onClick={() => void resolveApproval('deny')}>
                  Deny
                </button>
                <span>Or say “yes” / “no”.</span>
              </div>
            </div>
          ) : null}

          {error ? (
            <p className="vc-banner is-error" role="alert">
              <AlertTriangle size={14} aria-hidden="true" /> {error}
            </p>
          ) : null}
          {notice ? (
            <p className="vc-banner is-info" role="status">
              <Check size={14} aria-hidden="true" /> {notice}
            </p>
          ) : null}

          {picked ? (
            <div className="vc-picked">
              <MousePointer2 size={13} aria-hidden="true" />
              <span>
                Selected: <strong>{picked.selector}</strong>
                {picked.text ? ` · “${picked.text}”` : ''}
              </span>
              <button
                type="button"
                className="vc-icon-button"
                onClick={() => setPicked(null)}
                aria-label="Clear selected element"
              >
                <X size={13} aria-hidden="true" />
              </button>
            </div>
          ) : null}

          <div className="vc-composer">
            <textarea
              value={draft}
              onChange={(event) => setDraft(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === 'Enter' && !event.shiftKey) {
                  event.preventDefault()
                  sendDraft()
                }
              }}
              placeholder={project ? 'Say or type what to build or change…' : 'Create a project first…'}
              aria-label="Voice Code message"
              disabled={!project}
              rows={2}
            />
            <div className="vc-composer-actions">
              <button
                type="button"
                className="vc-icon-button"
                onClick={() => void toggleListening()}
                aria-label={listening ? 'Stop listening' : 'Start listening'}
                disabled={!sttConfigured && !listening}
                title={listening ? 'Stop listening' : 'Talk'}
              >
                {listening ? <Mic size={15} aria-hidden="true" /> : <MicOff size={15} aria-hidden="true" />}
              </button>
              <button
                type="button"
                className={`vc-button${attachPreview ? ' is-active' : ''}`}
                onClick={toggleAttachPreview}
                aria-pressed={attachPreview}
                title="Let the model see the current preview or 3D render (vision models such as Local MiniCPM-o 5.5)"
              >
                {attachPreview ? <Eye size={14} aria-hidden="true" /> : <EyeOff size={14} aria-hidden="true" />}
                See preview
              </button>
              <span className="vc-tabs-spacer" />
              {running ? (
                <button
                  type="button"
                  className="vc-button"
                  onClick={() => {
                    void cancelAgent(sessionRef.current ?? undefined).catch((reason) => setError(errorMessage(reason)))
                  }}
                >
                  <Square size={13} aria-hidden="true" /> Stop
                </button>
              ) : (
                <button
                  type="button"
                  className="vc-primary"
                  onClick={sendDraft}
                  disabled={!project || !draft.trim()}
                >
                  <Send size={13} aria-hidden="true" /> Send
                </button>
              )}
            </div>
          </div>
        </aside>

        <section className="voice-code-stage" aria-label="Live playground">
          <div className="vc-tabs" role="tablist" aria-label="Voice Code views">
            {(
              [
                ['preview', 'Preview', <Monitor size={14} key="i" aria-hidden="true" />],
                ['form', '3D', <Box size={14} key="i" aria-hidden="true" />],
                ['files', 'Files', <FileText size={14} key="i" aria-hidden="true" />],
                ['timeline', 'Timeline', <History size={14} key="i" aria-hidden="true" />],
              ] as [PreviewTab, string, React.ReactNode][]
            ).map(([id, label, icon]) => (
              <button
                key={id}
                type="button"
                role="tab"
                aria-selected={tab === id}
                className={`vc-tab${tab === id ? ' is-active' : ''}`}
                onClick={() => {
                  setTab(id)
                  if (id === 'timeline') void loadSnapshots()
                  if (id === 'files') scheduleRefresh()
                }}
              >
                {icon}
                {label}
                {id === 'form' && hasForm ? <span className="vc-dot" aria-hidden="true" /> : null}
              </button>
            ))}
            <span className="vc-tabs-spacer" />
            {project ? (
              <button type="button" className="vc-icon-button" onClick={() => void refreshPreview()} aria-label="Refresh preview">
                <RefreshCw size={14} aria-hidden="true" />
              </button>
            ) : null}
          </div>

          {previewError ? (
            <p className="vc-banner is-error" role="alert">
              <AlertTriangle size={14} aria-hidden="true" /> {previewError}
            </p>
          ) : null}

          {tab === 'preview' ? (
            <div className="vc-pane vc-preview-pane">
              {!project ? (
                <div className="vc-pane-empty">
                  <Monitor size={22} aria-hidden="true" />
                  <h3>Your live preview appears here</h3>
                  <p>Start a project, then describe the website or app you want. Changes show up as they are made.</p>
                </div>
              ) : preview && preview.indexHtml ? (
                <>
                  <div className="vc-preview-toolbar">
                    <div className="vc-devices" role="group" aria-label="Preview size">
                      <button
                        type="button"
                        className={device === 'desktop' ? 'is-active' : ''}
                        onClick={() => setDevice('desktop')}
                        aria-label="Desktop preview"
                        title="Desktop"
                      >
                        <Monitor size={14} aria-hidden="true" />
                      </button>
                      <button
                        type="button"
                        className={device === 'tablet' ? 'is-active' : ''}
                        onClick={() => setDevice('tablet')}
                        aria-label="Tablet preview"
                        title="Tablet (834 px)"
                      >
                        <Tablet size={14} aria-hidden="true" />
                      </button>
                      <button
                        type="button"
                        className={device === 'phone' ? 'is-active' : ''}
                        onClick={() => setDevice('phone')}
                        aria-label="Phone preview"
                        title="Phone (390 px)"
                      >
                        <Smartphone size={14} aria-hidden="true" />
                      </button>
                    </div>
                    <button
                      type="button"
                      className={`vc-button${picking ? ' is-active' : ''}`}
                      onClick={togglePreviewPick}
                      aria-pressed={picking}
                    >
                      <MousePointer2 size={14} aria-hidden="true" /> {picking ? 'Click an element…' : 'Pick element'}
                    </button>
                    <button
                      type="button"
                      className="vc-icon-button"
                      onClick={() => setReloadKey((key) => key + 1)}
                      aria-label="Reload preview"
                      title="Reload"
                    >
                      <RefreshCw size={14} aria-hidden="true" />
                    </button>
                    <button
                      type="button"
                      className="vc-icon-button"
                      onClick={() => void openExternal(preview.url).catch((reason) => setPreviewError(errorMessage(reason)))}
                      aria-label="Open preview in browser"
                      title="Open in browser"
                    >
                      <ExternalLink size={14} aria-hidden="true" />
                    </button>
                    <span className="vc-revision" title="Preview revision">
                      {preview.revision.slice(0, 6)}
                    </span>
                  </div>
                  {consoleErrors.length > 0 ? (
                    <div className="vc-console" role="status">
                      <div>
                        <AlertTriangle size={13} aria-hidden="true" /> Console errors ({consoleErrors.length}):{' '}
                        <code>{consoleErrors[consoleErrors.length - 1]}</code>
                      </div>
                      <button
                        type="button"
                        className="vc-button"
                        onClick={() =>
                          void sendPrompt(
                            `Fix the browser console errors in the preview:\n${consoleErrors.join('\n')}`,
                            'typed',
                          )
                        }
                      >
                        Ask Elucid to fix
                      </button>
                    </div>
                  ) : null}
                  <div className="vc-frame-wrap">
                    <iframe
                      ref={iframeRef}
                      key={`${preview.revision}-${reloadKey}-${device}`}
                      title="Voice Code live preview"
                      src={previewPath}
                      className={`vc-frame is-${device}`}
                      style={{ width: deviceWidth }}
                      sandbox="allow-scripts allow-forms allow-popups allow-modals allow-downloads"
                      onLoad={() => {
                        iframeRef.current?.contentWindow?.postMessage(
                          { source: 'elucid-parent', type: 'pick', enabled: picking },
                          '*',
                        )
                      }}
                    />
                  </div>
                </>
              ) : (
                <div className="vc-pane-empty">
                  <Code2 size={22} aria-hidden="true" />
                  <h3>No preview yet</h3>
                  <p>
                    Ask for a website or app, for example <em>“Build a landing page for a bakery”</em>. Elucid writes
                    the files and they appear here instantly.
                  </p>
                  {project ? (
                    <div className="vc-suggestions">
                      {SUGGESTIONS.slice(0, 2).map((item) => (
                        <button
                          key={item.label}
                          type="button"
                          className="vc-suggestion"
                          onClick={() => void sendPrompt(item.prompt, 'typed')}
                        >
                          {item.label}
                        </button>
                      ))}
                    </div>
                  ) : null}
                </div>
              )}
            </div>
          ) : null}

          {tab === 'form' ? (
            <div className="vc-pane vc-form-pane">
              {!project ? (
                <div className="vc-pane-empty">
                  <Box size={22} aria-hidden="true" />
                  <h3>3D modeling appears here</h3>
                  <p>Create a project and ask for a part, product or sculpture.</p>
                </div>
              ) : !hasForm ? (
                <div className="vc-pane-empty">
                  <Box size={26} aria-hidden="true" />
                  <h3>Build something in 3D</h3>
                  <p>
                    Ask by voice: <em>“Make a 3D chess pawn”</em>, <em>“Design a mug with a handle”</em> or
                    <em>“Create a flange with four bolt holes”</em>. Elucid writes <code>model.form</code> and it
                    renders live here.
                  </p>
                  <button type="button" className="vc-primary" onClick={() => void startStarterModel()}>
                    <Play size={13} aria-hidden="true" /> Start with a sample bracket
                  </button>
                </div>
              ) : (
                <div className="vc-form-layout">
                  <div className="vc-form-viewer">
                    <div className="vc-form-toolbar">
                      <label>
                        View
                        <select
                          value={formView}
                          onChange={(event) => setFormView(event.target.value as (typeof FORM_VIEWS)[number])}
                          aria-label="3D view"
                        >
                          {FORM_VIEWS.map((view) => (
                            <option key={view} value={view}>
                              {view}
                            </option>
                          ))}
                        </select>
                      </label>
                      <label>
                        Style
                        <select
                          value={formMode}
                          onChange={(event) => setFormMode(event.target.value as (typeof FORM_MODES)[number])}
                          aria-label="3D render style"
                        >
                          {FORM_MODES.map((mode) => (
                            <option key={mode} value={mode}>
                              {mode}
                            </option>
                          ))}
                        </select>
                      </label>
                      <button
                        type="button"
                        className={`vc-button${showBlueprint ? ' is-active' : ''}`}
                        onClick={() => setShowBlueprint((current) => !current)}
                        aria-pressed={showBlueprint}
                      >
                        <FileText size={13} aria-hidden="true" /> Blueprint
                      </button>
                      <span className="vc-tabs-spacer" />
                      {FORM_EXPORTS.map((format) => (
                        <button
                          key={format}
                          type="button"
                          className="vc-button"
                          onClick={() => void doExport(format)}
                          disabled={exporting !== null}
                          title={`Export model.${format}`}
                        >
                          {exporting === format ? (
                            <LoaderCircle size={12} className="spin" aria-hidden="true" />
                          ) : (
                            <Download size={12} aria-hidden="true" />
                          )}
                          {format.toUpperCase()}
                        </button>
                      ))}
                    </div>
                    {exportMessage ? (
                      <p className="vc-banner is-info" role="status">
                        <Check size={14} aria-hidden="true" /> {exportMessage}
                      </p>
                    ) : null}
                    {formError ? (
                      <p className="vc-banner is-error" role="alert">
                        <AlertTriangle size={14} aria-hidden="true" /> {formError}
                      </p>
                    ) : null}
                    {form?.error ? (
                      <p className="vc-banner is-error" role="alert">
                        <AlertTriangle size={14} aria-hidden="true" /> {form.error}
                      </p>
                    ) : null}
                    {form?.ok && showBlueprint && form.blueprintSvg ? (
                      <div className="vc-blueprint">
                        <img
                          src={`data:image/svg+xml;charset=utf-8,${encodeURIComponent(form.blueprintSvg)}`}
                          alt="3D blueprint"
                        />
                      </div>
                    ) : form?.ok && form.renderPng ? (
                      <div className="vc-render">
                        <img src={`data:image/png;base64,${form.renderPng}`} alt="3D model render" />
                      </div>
                    ) : form && !form.ok ? null : (
                      <div className="vc-render is-loading">
                        <LoaderCircle size={20} className="spin" aria-hidden="true" />
                      </div>
                    )}
                    {form?.ok ? (
                      <div className="vc-form-stats">
                        <div className="vc-part-list">
                          {form.parts.map((part) => (
                            <span key={part.name} className={`vc-part${part.watertight ? ' is-ok' : ' is-warn'}`}>
                              <Box size={12} aria-hidden="true" />
                              {part.name} · {part.tris} tris · {part.volume.toFixed(2)} m³
                              {part.watertight ? '' : ` · ${part.nonManifoldEdges} non-manifold`}
                            </span>
                          ))}
                        </div>
                        <p className="vc-observation">{form.observation}</p>
                        {form.lint ? (
                          <pre className="vc-lint">{form.lint}</pre>
                        ) : (
                          <span className="vc-clean">
                            <Check size={12} aria-hidden="true" /> Clean geometry
                          </span>
                        )}
                        {form.warnings.map((warning) => (
                          <p key={warning} className="vc-banner is-warn">
                            {warning}
                          </p>
                        ))}
                      </div>
                    ) : null}
                  </div>
                  <div className="vc-form-editor">
                    <div className="vc-form-editor-head">
                      <strong>{preview?.formFile ?? 'model.form'}</strong>
                      <button
                        type="button"
                        className="vc-primary"
                        onClick={() => void saveForm()}
                        disabled={formSaving || !formDirty}
                      >
                        {formSaving ? (
                          <LoaderCircle size={13} className="spin" aria-hidden="true" />
                        ) : (
                          <Check size={13} aria-hidden="true" />
                        )}
                        Save &amp; render
                      </button>
                    </div>
                    <textarea
                      value={formDraft}
                      onChange={(event) => {
                        setFormDraft(event.target.value)
                        setFormDirty(true)
                      }}
                      aria-label="Form script"
                      spellCheck={false}
                    />
                  </div>
                </div>
              )}
            </div>
          ) : null}

          {tab === 'files' ? (
            <div className="vc-pane vc-files-pane">
              {!preview || preview.files.length === 0 ? (
                <div className="vc-pane-empty">
                  <FileText size={22} aria-hidden="true" />
                  <h3>No files yet</h3>
                  <p>Generated files appear here as soon as Elucid writes them.</p>
                </div>
              ) : (
                <div className="vc-files-layout">
                  <div className="vc-file-list" role="list" aria-label="Project files">
                    {preview.files.map((file) => (
                      <button
                        key={file.path}
                        type="button"
                        role="listitem"
                        className={`vc-file${selectedFile === file.path ? ' is-active' : ''}`}
                        onClick={() => void openFile(file.path)}
                      >
                        <span className="vc-file-name">{file.path}</span>
                        <span className="vc-file-meta">
                          {file.kind} · {formatBytes(file.bytes)}
                        </span>
                      </button>
                    ))}
                  </div>
                  <div className="vc-file-view">
                    {fileError ? (
                      <p className="vc-banner is-error" role="alert">
                        {fileError}
                      </p>
                    ) : fileContent ? (
                      <>
                        <div className="vc-file-view-head">
                          <strong>{fileContent.path}</strong>
                          <span>
                            {formatBytes(fileContent.bytes)}
                            {fileContent.truncated ? ' · truncated' : ''}
                          </span>
                        </div>
                        <pre>{fileContent.content}</pre>
                      </>
                    ) : (
                      <div className="vc-pane-empty">
                        <FileText size={20} aria-hidden="true" />
                        <p>Choose a file to read it.</p>
                      </div>
                    )}
                  </div>
                </div>
              )}
            </div>
          ) : null}

          {tab === 'timeline' ? (
            <div className="vc-pane vc-timeline-pane">
              {snapshots.length === 0 ? (
                <div className="vc-pane-empty">
                  <History size={22} aria-hidden="true" />
                  <h3>No versions yet</h3>
                  <p>A snapshot is kept before every change, so you can go back in time.</p>
                </div>
              ) : (
                <div className="vc-timeline-list">
                  {snapshots.map((snapshot) => (
                    <div key={snapshot.id} className="vc-snapshot">
                      <div>
                        <strong>{snapshot.label || 'Project snapshot'}</strong>
                        <span>
                          {new Date(snapshot.createdAtMs).toLocaleString()} · {snapshot.files} file
                          {snapshot.files === 1 ? '' : 's'}
                        </span>
                      </div>
                      <button
                        type="button"
                        className="vc-button"
                        onClick={() => void restore(snapshot.id)}
                        disabled={restoring === snapshot.id}
                      >
                        {restoring === snapshot.id ? (
                          <LoaderCircle size={13} className="spin" aria-hidden="true" />
                        ) : (
                          <RotateCcw size={13} aria-hidden="true" />
                        )}
                        Restore
                      </button>
                    </div>
                  ))}
                </div>
              )}
            </div>
          ) : null}
        </section>
      </div>
    </section>
  )
}
