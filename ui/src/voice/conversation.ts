import {
  approveAgentTool,
  backgroundRead,
  cancelAgent,
  captureCamera,
  captureScreen,
  createVoiceSession,
  hushVoiceLive,
  muteVoiceLive,
  runTypedCommand,
  sayVoiceLive,
  sendVoiceMessage,
  setVoicePhase,
  startVoiceLive,
  stopVoiceLive,
} from '../api'
import type {
  AgentStreamEvent,
  AiProvider,
  VoiceControl,
  VoiceLiveEvent,
  VoiceOutcome,
  VoicePhase,
} from '../types'
import { speakableText } from '../voice'
import {
  SentenceFeed,
  approvalDecision,
  approvalQuestion,
  backgroundPrompt,
  backgroundRequest,
  isScreenAction,
  refersToCamera,
  refersToScreen,
} from './runtime'

/** How long a turn that was stopped may take to end. */
const ENDING_PATIENCE_MS = 6_000

/** A microphone that was unplugged is looked for again, this often at most. */
const RESTARTS = 5
const RESTART_AFTER_MS = 1_500

/** Words that come this soon after a sentence belong to it. */
const CONTINUES_WITHIN_MS = 2_500

export type ConversationStatus =
  | 'off'
  | 'starting'
  | 'listening'
  | 'hearing'
  | 'thinking'
  | 'approval'
  | 'speaking'
  | 'paused'
  | 'dormant'

export type Approval = { callId: string; tool?: string; summary: string; detail?: string }

export type VoiceTurn = { id: string; said: string; reply: string; atMs: number }

export type ConversationState = {
  status: ConversationStatus
  /** What the user is saying, or said last. */
  heard: string
  answer: string
  /** What was done without a model, for example "Volume 40 %". */
  note: string
  /** Live tool step while the agent works (e.g. "Finding 'Reject all' on screen"). */
  activity: string
  error: string | null
  approval: Approval | null
  /** Consent to send words to the chosen provider is missing. */
  needsConsent: boolean
  /** From the end of speech to the first word of the answer. */
  answeredMs: number | null
  /** The word that wakes Elucid; null listens always. */
  wakeWord: string | null
  /** Waiting for the wake word. */
  dormant: boolean
  /** Only the enrolled voice is followed. */
  voiceId: boolean
  /** Recent spoken/typed turns for quick copy or replay. */
  history: VoiceTurn[]
}

export type ConversationOptions = {
  provider: AiProvider | null
  consentRemote: boolean
  /** A picture of the screen may go with questions about it. */
  includeScreen: boolean
  /** Camera mode is on: attach a webcam photo (diagrams, sketches, notes) to questions. */
  includeCamera?: boolean
  /** Latest preview frame from the toolbar, reused if fresh. */
  getCameraFrame?: () => { dataUrl: string; capturedAtMs: number } | null
  onCameraFrame?: (capture: { dataUrl: string; deviceName: string; capturedAtMs: number }) => void
  speak: boolean
  /** Resolves when the local model can answer. */
  ready?: () => Promise<void>
  onExit?: () => void
}

const START: ConversationState = {
  status: 'off',
  heard: '',
  answer: '',
  note: '',
  activity: '',
  error: null,
  approval: null,
  needsConsent: false,
  answeredMs: null,
  wakeWord: null,
  dormant: false,
  voiceId: false,
  history: [],
}

export function errorMessage(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return String(error)
}

function isStale(message: string): boolean {
  return message.includes('belongs to another project') || message.includes('session not found')
}

/**
 * One spoken conversation: what is heard goes in, and commands, questions and
 * sentences to read aloud come out. Independent of React, so that nothing in it
 * depends on when a component renders.
 */
export class Conversation {
  private state = START
  private readonly listeners = new Set<() => void>()
  private readonly levels = new Set<(level: number) => void>()
  private options: ConversationOptions
  private session: string | null = null
  private describeSession: string | null = null
  /** Counts up with every command: what an older one still says is dropped. */
  private turn = 0
  private alive = 0
  private phase: VoicePhase = 'idle'
  private speaking = false
  private interrupted = false
  private language = 'en'
  private sentAt = 0
  private answering = false
  private current = ''
  private queued = ''
  private waitingForConsent = ''
  private restarts = 0
  private backgroundToken = 0
  private picture: Promise<string | null> | null = null

  constructor(options: ConversationOptions) {
    this.options = options
  }

  getState = (): ConversationState => this.state

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener)
    return () => this.listeners.delete(listener)
  }

  /** The loudness of the microphone, ten times a second, past React. */
  onLevel = (listener: (level: number) => void): (() => void) => {
    this.levels.add(listener)
    return () => this.levels.delete(listener)
  }

  configure(options: ConversationOptions): void {
    this.options = options
  }

  private set(change: Partial<ConversationState>): void {
    this.state = { ...this.state, ...change }
    for (const listener of this.listeners) listener()
  }

  async start(): Promise<void> {
    const life = ++this.alive
    this.phase = 'idle'
    this.speaking = false
    this.set({ status: 'starting', error: null })
    try {
      await startVoiceLive(this.options.consentRemote, (event) => {
        if (life === this.alive) this.receive(event)
      })
      if (life !== this.alive) await stopVoiceLive()
    } catch (reason) {
      if (life === this.alive) this.set({ status: 'off', error: errorMessage(reason) })
    }
  }

  async stop(): Promise<void> {
    this.alive += 1
    this.turn += 1
    this.backgroundToken += 1
    if (this.phase !== 'idle') void cancelAgent().catch(() => undefined)
    this.phase = 'idle'
    this.speaking = false
    this.queued = ''
    this.set({ status: 'off', approval: null })
    await stopVoiceLive().catch(() => undefined)
  }

  get isPaused(): boolean {
    return this.state.status === 'paused' || this.state.status === 'off'
  }

  toggleListening(): void {
    if (this.state.status === 'off') {
      void this.start()
      return
    }
    const pause = this.state.status !== 'paused'
    void muteVoiceLive(pause).catch(() => undefined)
    if (pause) {
      this.set({ status: 'paused', heard: '' })
      for (const listener of this.levels) listener(0)
    } else {
      this.set({ status: 'listening', error: null })
    }
  }

  /** Stop the reply and the agent, and listen again. */
  halt(): void {
    this.turn += 1
    this.backgroundToken += 1
    this.queued = ''
    if (this.phase !== 'idle') void cancelAgent().catch(() => undefined)
    void hushVoiceLive().catch(() => undefined)
    this.speaking = false
    this.setPhase('idle')
    this.set({ approval: null, activity: '', error: null, needsConsent: false, status: this.resting() })
  }

  async decide(decision: 'approve' | 'deny'): Promise<void> {
    const approval = this.state.approval
    if (!approval) return
    this.set({ approval: null, status: 'thinking' })
    this.setPhase('busy')
    void hushVoiceLive().catch(() => undefined)
    try {
      await approveAgentTool(approval.callId, decision)
    } catch (reason) {
      this.set({ error: errorMessage(reason) })
    }
  }

  /** Real-time camera narration in an isolated session so command history stays clean. */
  async describeLiveCamera(initial: boolean): Promise<void> {
    if (this.phase !== 'idle' || this.speaking || this.state.status !== 'listening' || this.state.approval) {
      return
    }
    const { provider, consentRemote, ready } = this.options
    if (!provider || (!provider.local && !consentRemote)) return
    const cameraImg = await this.takeCameraPicture()
    if (!cameraImg || this.phase !== 'idle' || this.speaking || this.state.status !== 'listening') {
      return
    }
    const turn = ++this.turn
    const isCurrent = () => turn === this.turn
    this.setPhase('busy')
    this.set({ status: 'thinking', note: initial ? 'Live camera' : 'Scene changed', error: null })
    try {
      await ready?.()
      if (!isCurrent()) return
      this.describeSession ??= (await createVoiceSession()).id
      if (!isCurrent()) return
      const feed = new SentenceFeed()
      const speak = (sentences: string[], more: boolean) => {
        const text = speakableText(sentences.join(' '))
        if (text || !more) this.say(text, more)
      }
      let answer = ''
      const prompt = initial
        ? 'In one or two short spoken sentences, describe what you see on my live webcam right now (especially any diagram, sketch, text, or object held up).'
        : 'In one or two short spoken sentences, describe what is new on my live webcam right now.'
      await sendVoiceMessage(
        {
          sessionId: this.describeSession,
          prompt,
          profileId: provider.id,
          consentRemote,
          skillActivations: [],
          contextItems: [],
          images: [cameraImg],
        },
        (event: AgentStreamEvent) => {
          if (!isCurrent()) return
          if (event.type === 'delta') {
            answer += event.text
            this.set({ answer })
            const sents = feed.push(event.text)
            if (sents.length > 0) speak(sents, true)
          } else if (event.type === 'message' && event.message.role === 'assistant') {
            const sents = feed.finish()
            if (sents.length > 0) speak(sents, true)
            if (event.message.content.trim()) this.set({ answer: event.message.content })
          }
        },
      )
      if (isCurrent()) speak(feed.finish(), false)
    } catch {
      // Ignore transient narration errors without disrupting voice listening.
    }
    if (!isCurrent()) return
    this.setPhase('idle')
    this.set({ status: this.resting() })
  }

  /** A typed command. */
  async type(text: string): Promise<void> {
    const clean = text.trim()
    if (!clean) return
    if (this.phase !== 'idle') this.halt()
    this.set({ heard: clean, answer: '', note: '', error: null })
    let outcome: VoiceOutcome
    try {
      outcome = await runTypedCommand(clean)
    } catch {
      outcome = { rest: clean, done: [], failed: null, control: null }
    }
    this.follow(clean, outcome)
  }

  /** The user allowed the provider: send what waited for it. */
  allow(options: ConversationOptions): void {
    this.options = options
    const waiting = this.waitingForConsent
    this.waitingForConsent = ''
    this.set({ needsConsent: false, error: null })
    if (waiting) void this.ask(waiting)
  }

  private recordTurn(said: string, reply: string): void {
    const entry: VoiceTurn = {
      id: `${Date.now()}-${Math.random().toString(36).slice(2, 7)}`,
      said: said.trim(),
      reply: reply.trim(),
      atMs: Date.now(),
    }
    if (!entry.said || !entry.reply) return
    const next = [entry, ...this.state.history].slice(0, 10)
    this.set({ history: next })
  }

  private resting(): ConversationStatus {
    if (this.state.status === 'off' || this.state.status === 'paused') return this.state.status
    if (this.state.approval) return 'approval'
    if (this.speaking) return 'speaking'
    if (this.phase !== 'idle') return 'thinking'
    return this.state.dormant ? 'dormant' : 'listening'
  }

  private setPhase(phase: VoicePhase): void {
    if (this.phase === phase) return
    this.phase = phase
    void setVoicePhase(phase).catch(() => undefined)
  }

  private receive(event: VoiceLiveEvent): void {
    switch (event.type) {
      case 'level':
        for (const listener of this.levels) listener(event.level)
        break
      case 'ready': {
        const wakeWord = event.wakeWord || null
        this.set({
          status: 'listening',
          wakeWord,
          dormant: false,
          voiceId: Boolean(event.voiceId),
          error: null,
        })
        break
      }
      case 'wake': {
        const losingApproval = event.dormant && this.state.approval !== null
        if (losingApproval) {
          this.turn += 1
          void cancelAgent().catch(() => undefined)
        }
        this.set({
          dormant: event.dormant,
          approval: event.dormant ? null : this.state.approval,
          status: event.dormant
            ? 'dormant'
            : this.phase === 'idle' && !this.speaking
              ? 'listening'
              : this.state.status,
        })
        break
      }
      case 'rejected':
        this.set({ note: 'Ignored: not your voice', status: this.resting() })
        break
      case 'hearing':
        if (!this.state.approval) this.set({ status: 'hearing', error: null })
        break
      case 'partial':
        if (this.options.includeScreen && !this.picture && refersToScreen(event.text)) {
          // Taken while the user still talks: that is what they mean, and it
          // is ready when they are.
          this.picture = this.takePicture()
        }
        if (this.phase === 'idle') {
          this.set({ heard: event.text, answer: '', note: '', status: 'hearing' })
        } else {
          this.set({ heard: event.text })
        }
        break
      case 'nothing':
        this.picture = null
        this.set({ status: this.resting(), heard: this.current })
        break
      case 'early':
        this.set({ note: event.label })
        break
      case 'heard':
        this.language = event.language
        if (this.state.dormant) {
          // The engine does not send this while it waits; never act on it.
          this.set({ heard: event.text })
          break
        }
        this.hear(event.text, event)
        break
      case 'speaking':
        this.speaking = true
        if (this.answering) {
          this.answering = false
          this.set({ answeredMs: Math.round(performance.now() - this.sentAt) })
        }
        if (!this.state.approval) this.set({ status: this.resting() })
        break
      case 'quiet':
        this.speaking = false
        this.interrupted ||= event.interrupted
        this.set({ status: this.resting() })
        break
      case 'problem':
        this.set({ error: event.message })
        break
      case 'stopped':
        this.alive += 1
        this.set({ status: 'off', error: event.error })
        if (event.error && this.restarts < RESTARTS) {
          const life = this.alive
          this.restarts += 1
          setTimeout(() => {
            if (life === this.alive) void this.start()
          }, RESTART_AFTER_MS)
        }
        break
    }
  }

  private hear(text: string, outcome: VoiceOutcome): void {
    this.restarts = 0
    if (this.state.approval) {
      const decision = outcome.control === 'stop' ? 'deny' : approvalDecision(text)
      if (decision) {
        void this.decide(decision)
        this.set({ heard: text, status: this.resting() })
      } else if (text.trim().split(/\s+/).length > 2) {
        // Something else altogether: the question is off the table.
        void this.type(text)
      } else {
        this.set({ heard: text, status: this.resting() })
      }
      return
    }
    if (outcome.control || this.phase === 'idle' || outcome.done.length > 0) {
      this.follow(text, outcome)
      return
    }
    if (this.interrupted) {
      this.halt()
      void this.ask(text)
    } else if (this.answering && performance.now() - this.sentAt < CONTINUES_WITHIN_MS) {
      // The user had only paused: both halves are one question.
      const whole = `${this.current} ${text}`
      this.halt()
      this.set({ heard: whole })
      void this.ask(whole)
    } else {
      this.queued = text
      this.set({ heard: text, note: 'Next', status: this.resting() })
    }
  }

  private follow(text: string, outcome: VoiceOutcome): void {
    const request = backgroundRequest(text)
    if (request) {
      this.readInBackground(text, request)
      return
    }
    const { control, done, failed, rest } = outcome
    if (control) {
      this.control(control)
      return
    }
    this.current = text
    const note = done.join(' ')
    this.set({ heard: text, note, error: failed, answer: '', answeredMs: null })
    if (rest) {
      void this.ask(done.length > 0 ? `${rest}\n\n(Already done: ${note})` : rest, text)
    } else {
      if (note) this.recordTurn(text, note)
      this.set({ status: this.resting() })
    }
  }

  /**
   * Reading goes on while the conversation keeps listening. When the page is
   * here, the model is asked about it like any other question.
   */
  private readInBackground(text: string, request: string): void {
    const token = ++this.backgroundToken
    this.current = text
    this.set({
      heard: text,
      note: 'Reading in the background…',
      answer: '',
      error: null,
      answeredMs: null,
      status: this.resting(),
    })
    void backgroundRead(request)
      .then((result) => {
        if (token !== this.backgroundToken) return
        const prompt = backgroundPrompt(request, result)
        this.set({ note: result.title ? `Read ${result.title}` : 'Read' })
        if (
          this.phase === 'idle' &&
          !this.speaking &&
          this.state.status !== 'thinking' &&
          this.state.approval === null
        ) {
          void this.ask(prompt, text)
        } else {
          this.queued = prompt
        }
      })
      .catch((reason: unknown) => {
        if (token === this.backgroundToken) {
          this.set({ error: errorMessage(reason), note: '' })
        }
      })
  }

  /** What came from outside the conversation, such as a scheduled reminder. */
  notice(text: string): void {
    if (!text.trim()) return
    this.set({ answer: text, note: 'Scheduled' })
  }

  private control(control: VoiceControl): void {
    switch (control) {
      case 'stop':
        this.halt()
        break
      case 'sleep':
        this.halt()
        if (!this.isPaused) this.toggleListening()
        break
      case 'exit':
        this.halt()
        this.options.onExit?.()
        break
      case 'repeat':
        if (this.state.answer) this.say(speakableText(this.state.answer), false)
        this.set({ status: this.resting() })
        break
    }
  }

  private say(text: string, more: boolean): void {
    if (!this.options.speak) return
    void sayVoiceLive(text, this.language, more).catch(() => undefined)
  }

  private async takePicture(): Promise<string | null> {
    try {
      return (await captureScreen()).dataUrl
    } catch (reason) {
      this.set({ error: `Screen capture failed: ${errorMessage(reason)}` })
      return null
    }
  }

  private async takeCameraPicture(): Promise<string | null> {
    const cached = this.options.getCameraFrame?.()
    if (cached && Date.now() - cached.capturedAtMs < 15_000) {
      return cached.dataUrl
    }
    try {
      const snap = await captureCamera()
      this.options.onCameraFrame?.(snap)
      return snap.dataUrl
    } catch (reason) {
      this.set({ error: `Camera capture failed: ${errorMessage(reason)}` })
      return null
    }
  }

  private async ask(prompt: string, shown = prompt): Promise<void> {
    const { provider, consentRemote, includeScreen, includeCamera, ready } = this.options
    if (!provider) {
      this.set({ error: 'Connect an AI model to answer questions.', status: this.resting() })
      return
    }
    if (!provider.local && !consentRemote) {
      this.waitingForConsent = prompt
      this.set({ needsConsent: true, status: this.resting() })
      return
    }
    const turn = ++this.turn
    const isCurrent = () => turn === this.turn
    this.current = shown
    this.interrupted = false
    this.sentAt = performance.now()
    this.answering = true
    this.setPhase('busy')
    this.set({ status: 'thinking', answer: '', activity: '', error: null, answeredMs: null })
    const screenAction = isScreenAction(shown)
    const wantsScreen = (includeScreen && refersToScreen(shown)) || (includeScreen && screenAction)
    const screenPic = this.picture ?? (wantsScreen ? this.takePicture() : null)
    const wantsCamera = Boolean(includeCamera && (!screenAction || refersToCamera(shown)))
    const cameraPic = wantsCamera ? this.takeCameraPicture() : null
    this.picture = null
    try {
      const [screenImg, cameraImg] = await Promise.all([screenPic, cameraPic, ready?.()])
      if (!isCurrent()) return
      const images = [screenImg, cameraImg].filter((img): img is string => Boolean(img))
      const finalPrompt = cameraImg
        ? `${prompt}

[Webcam photo attached: the user is showing something to their camera (such as a drawn diagram, sketch, whiteboard, or object). Read all labels, boxes, arrows, and text carefully and act on their request.]`
        : prompt
      await this.send(finalPrompt, images.length > 0 ? images : undefined, provider, isCurrent)
    } catch (reason) {
      if (isCurrent()) this.set({ error: errorMessage(reason) })
    }
    if (!isCurrent()) return
    this.answering = false
    this.setPhase('idle')
    const finalReply = speakableText(this.state.answer)
    if (shown.trim() && finalReply) this.recordTurn(shown, finalReply)
    this.set({ approval: null, activity: '', status: this.resting() })
    const next = this.queued
    this.queued = ''
    if (next) {
      this.set({ note: '' })
      void this.ask(next)
    }
  }

  private async send(
    prompt: string,
    images: string[] | undefined,
    provider: AiProvider,
    isCurrent: () => boolean,
  ): Promise<void> {
    const patience = performance.now() + ENDING_PATIENCE_MS
    let renewed = false
    for (;;) {
      this.session ??= (await createVoiceSession()).id
      if (!isCurrent()) return
      const feed = new SentenceFeed()
      const speak = (sentences: string[], more: boolean) => {
        const text = speakableText(sentences.join(' '))
        if (text || !more) this.say(text, more)
      }
      let answer = ''
      try {
        await sendVoiceMessage(
          {
            sessionId: this.session,
            prompt,
            profileId: provider.id,
            consentRemote: this.options.consentRemote,
            skillActivations: [],
            contextItems: [],
            images,
          },
          (event: AgentStreamEvent) => {
            if (!isCurrent()) return
            if (event.type === 'delta') {
              answer += event.text
              this.set({ answer })
              const sentences = feed.push(event.text)
              if (sentences.length > 0) speak(sentences, true)
            } else if (event.type === 'message' && event.message.role === 'assistant') {
              // One message of the reply is complete; a tool may follow.
              const sentences = feed.finish()
              if (sentences.length > 0) speak(sentences, true)
              const toolCall = (event.message.metadata as { toolCall?: { summary?: string } } | null | undefined)?.toolCall
              const activity = toolCall?.summary ? `${toolCall.summary}…` : ''
              if (event.message.content.trim()) {
                this.set({ answer: event.message.content, activity })
              } else if (activity) {
                this.set({ activity })
              }
              answer = ''
            } else if (event.type === 'approval_requested') {
              const detailsObj = event.details && typeof event.details === 'object' ? (event.details as Record<string, unknown>) : null
              const detail =
                typeof detailsObj?.command === 'string'
                  ? detailsObj.command
                  : typeof detailsObj?.path === 'string'
                    ? detailsObj.path
                    : typeof detailsObj?.text === 'string'
                      ? detailsObj.text
                      : typeof detailsObj?.url === 'string'
                        ? detailsObj.url
                        : ''
              this.set({
                approval: { callId: event.callId, tool: event.tool, summary: event.summary, detail: detail || undefined },
                status: 'approval',
                activity: '',
              })
              this.setPhase('approval')
              this.say(approvalQuestion(event.tool, event.details, this.language), true)
            } else if (event.type === 'error') {
              this.set({ error: event.message })
            }
          },
        )
        if (isCurrent()) speak(feed.finish(), false)
        return
      } catch (reason) {
        const message = errorMessage(reason)
        if (!isCurrent()) return
        if (message.includes('already running') && performance.now() < patience) {
          // The turn that was just stopped is still putting its things away.
          await new Promise((resolve) => setTimeout(resolve, 60))
        } else if (isStale(message) && !renewed) {
          // A project was opened or closed since: start over in the new place.
          renewed = true
          this.session = null
        } else {
          throw reason
        }
      }
    }
  }
}
