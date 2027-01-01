import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  approveAgentTool,
  backgroundRead,
  cancelAgent,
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
  AgentSendRequest,
  AgentStreamEvent,
  AiProvider,
  VoiceLiveEvent,
  VoicePhase,
} from '../types'
import { Conversation } from './conversation'
import type { ConversationOptions } from './conversation'

vi.mock('../api', () => ({
  approveAgentTool: vi.fn(),
  backgroundRead: vi.fn(),
  cancelAgent: vi.fn(),
  captureScreen: vi.fn(),
  startCameraLive: vi.fn().mockResolvedValue(undefined),
  stopCameraLive: vi.fn().mockResolvedValue(undefined),
  captureCamera: vi.fn().mockResolvedValue({ dataUrl: 'data:image/jpeg;base64,AA==', device: '/dev/video0', deviceName: 'Test Cam', bytes: 2, capturedAtMs: Date.now() }),
  createVoiceSession: vi.fn(),
  hushVoiceLive: vi.fn(),
  muteVoiceLive: vi.fn(),
  runTypedCommand: vi.fn(),
  sayVoiceLive: vi.fn(),
  sendVoiceMessage: vi.fn(),
  setVoicePhase: vi.fn(),
  startVoiceLive: vi.fn(),
  stopVoiceLive: vi.fn(),
}))

const local: AiProvider = {
  id: 'local', name: 'Local', kind: 'open_ai_compatible', baseUrl: 'http://127.0.0.1:8080/v1',
  model: 'qwen', timeoutMs: 1000, contextTokens: 1000, isDefault: true,
  local: true, hasKey: false, keyPersisted: false,
}

type Turn = {
  request: AgentSendRequest
  say: (event: AgentStreamEvent) => void
  end: () => void
  fail: (reason: unknown) => void
}

let hear: (event: VoiceLiveEvent) => void
let turns: Turn[]

const SILENCE_WAIT = 20_000

const settle = async () => {
  for (let round = 0; round < 8; round += 1) await Promise.resolve()
}

function heard(text: string, more: Partial<Extract<VoiceLiveEvent, { type: 'heard' }>> = {}) {
  hear({
    type: 'heard', text, language: 'en', rest: text, done: [], failed: null, control: null,
    phase: 'idle' as VoicePhase, pauseMs: 288, recognizedMs: 30, ...more,
  })
}

const assistant = (content: string): AgentStreamEvent => ({
  type: 'message',
  message: { id: 'm', sessionId: 's1', role: 'assistant', content, metadata: null, createdAtMs: 0 },
})

async function open(options: Partial<ConversationOptions> = {}) {
  const conversation = new Conversation({
    provider: local, consentRemote: false, includeScreen: false, speak: true, ...options,
  })
  await conversation.start()
  hear({ type: 'ready', device: 'mic', streaming: true })
  return conversation
}

beforeEach(() => {
  vi.resetAllMocks()
  turns = []
  for (const call of [approveAgentTool, cancelAgent, hushVoiceLive, muteVoiceLive, sayVoiceLive, setVoicePhase, stopVoiceLive]) {
    vi.mocked(call).mockResolvedValue(undefined)
  }
  vi.mocked(startVoiceLive).mockImplementation(async (_consent, onEvent) => {
    hear = onEvent
  })
  let sessions = 0
  vi.mocked(createVoiceSession).mockImplementation(async () => {
    sessions += 1
    return { id: `s${sessions}` } as never
  })
  vi.mocked(sendVoiceMessage).mockImplementation(
    (request, say) =>
      new Promise<void>((end, fail) => {
        turns.push({ request, say, end, fail })
      }),
  )
  vi.mocked(backgroundRead).mockResolvedValue({
    kind: 'page', title: 'Example', url: 'https://example.com/', text: 'Example page text about otters.',
  })
  vi.mocked(captureScreen).mockResolvedValue({
    dataUrl: 'data:image/jpeg;base64,AA', width: 1, height: 1, source: 'grim',
  })
})

describe('Conversation', () => {
  it('reads the answer sentence by sentence while it is being written', async () => {
    const conversation = await open()
    heard('What is the capital of Sweden?')
    await settle()
    expect(turns[0].request.prompt).toBe('What is the capital of Sweden?')
    expect(conversation.getState().status).toBe('thinking')
    turns[0].say({ type: 'delta', text: 'Stockholm. It has ' })
    expect(sayVoiceLive).toHaveBeenLastCalledWith('Stockholm.', 'en', true)
    turns[0].say({ type: 'delta', text: 'many islands.' })
    turns[0].say(assistant('Stockholm. It has many islands.'))
    expect(sayVoiceLive).toHaveBeenLastCalledWith('It has many islands.', 'en', true)
    turns[0].end()
    await settle()
    expect(sayVoiceLive).toHaveBeenLastCalledWith('', 'en', false)
    expect(conversation.getState()).toMatchObject({
      status: 'listening', answer: 'Stockholm. It has many islands.',
    })
  })

  it('needs no model for a command that is already done', async () => {
    const conversation = await open({ provider: null })
    heard('Open Firefox.', { rest: '', done: ['Opening Firefox.'] })
    await settle()
    expect(sendVoiceMessage).not.toHaveBeenCalled()
    expect(conversation.getState()).toMatchObject({ note: 'Opening Firefox.', error: null })
  })

  it('sends only what is left, and says what was done', async () => {
    await open()
    heard('Open YouTube and find a video', { rest: 'find a video', done: ['Opening YouTube.'] })
    await settle()
    expect(turns[0].request.prompt).toBe('find a video\n\n(Already done: Opening YouTube.)')
  })

  it('stops the agent and the voice at once', async () => {
    const conversation = await open()
    heard('Tell me a long story')
    await settle()
    heard('stop', { rest: '', control: 'stop', phase: 'busy' })
    expect(cancelAgent).toHaveBeenCalled()
    expect(hushVoiceLive).toHaveBeenCalled()
    expect(conversation.getState().status).toBe('listening')
    // Whatever the old turn still says is not heard.
    vi.mocked(sayVoiceLive).mockClear()
    turns[0].say({ type: 'delta', text: 'Once upon a time. ' })
    expect(sayVoiceLive).not.toHaveBeenCalled()
  })

  it('joins a sentence the user only paused in', async () => {
    await open()
    heard('Tell me about the history')
    await settle()
    heard('of the city of Uppsala', { phase: 'busy' })
    await settle()
    expect(cancelAgent).toHaveBeenCalled()
    expect(turns[1].request.prompt).toBe('Tell me about the history of the city of Uppsala')
  })

  it('lets the user talk over an answer', async () => {
    const conversation = await open()
    heard('Tell me about Uppsala')
    await settle()
    turns[0].say({ type: 'delta', text: 'Uppsala is a city. ' })
    hear({ type: 'speaking', text: 'Uppsala is a city.' })
    expect(conversation.getState().status).toBe('speaking')
    hear({ type: 'quiet', interrupted: true })
    heard('Tell me about Lund instead', { phase: 'busy' })
    await settle()
    expect(turns[1].request.prompt).toBe('Tell me about Lund instead')
  })

  it('keeps a new request until the running one is finished', async () => {
    await open()
    heard('Check the weather')
    await settle()
    turns[0].say({ type: 'delta', text: 'One moment. ' })
    hear({ type: 'speaking', text: 'One moment.' })
    hear({ type: 'quiet', interrupted: false })
    heard('And tell me a joke', { phase: 'busy' })
    await settle()
    expect(turns).toHaveLength(1)
    turns[0].end()
    await settle()
    expect(turns[1].request.prompt).toBe('And tell me a joke')
  })

  it('queues what should happen after the current turn', async () => {
    await open()
    heard('Check the weather')
    await settle()
    turns[0].say({ type: 'delta', text: 'One moment. ' })
    hear({ type: 'speaking', text: 'One moment.' })
    hear({ type: 'quiet', interrupted: false })
    heard('After that, tell me a joke', { phase: 'busy' })
    await settle()
    expect(turns).toHaveLength(1)
    expect(cancelAgent).not.toHaveBeenCalled()
    turns[0].end()
    await settle()
    expect(turns[1].request.prompt).toBe('tell me a joke')
  })

  it('changes course when the user corrects the running turn', async () => {
    await open()
    heard('Tell me about Uppsala')
    await settle()
    heard('Actually, tell me about Lund', { phase: 'busy' })
    await settle()
    expect(cancelAgent).toHaveBeenCalled()
    expect(turns[1].request.prompt).toBe('Actually, tell me about Lund')
  })

  it('asks before a tool acts and takes a spoken answer', async () => {
    const conversation = await open()
    heard('Öppna sl.se', { language: 'sv' })
    await settle()
    turns[0].say({
      type: 'approval_requested', callId: 'c1', tool: 'open_url', summary: 'Open https://sl.se/',
      details: { kind: 'openUrl', url: 'https://sl.se/' }, diff: null,
    })
    expect(setVoicePhase).toHaveBeenLastCalledWith('approval')
    expect(sayVoiceLive).toHaveBeenLastCalledWith('Ska jag öppna sl.se?', 'sv', false)
    heard('va', { phase: 'approval' })
    expect(approveAgentTool).not.toHaveBeenCalled()
    heard('Ja', { phase: 'approval' })
    expect(approveAgentTool).toHaveBeenCalledWith('c1', 'approve')
    expect(conversation.getState().approval).toBeNull()
  })

  it('drops the question when the user asks for something else', async () => {
    const conversation = await open()
    vi.mocked(runTypedCommand).mockImplementation(async (text) => ({
      rest: text, done: [], failed: null, control: null,
    }))
    heard('Clean up')
    await settle()
    turns[0].say({
      type: 'approval_requested', callId: 'c3', tool: 'run_command', summary: 'Run rm',
      details: { kind: 'runCommand', program: 'rm', args: [], cwd: '/' }, diff: null,
    })
    heard('How old is Uppsala', { phase: 'approval' })
    await settle()
    expect(cancelAgent).toHaveBeenCalled()
    expect(approveAgentTool).not.toHaveBeenCalled()
    expect(conversation.getState().approval).toBeNull()
    expect(turns[1].request.prompt).toBe('How old is Uppsala')
  })

  it('takes a stop as a no', async () => {
    await open()
    heard('Clean up')
    await settle()
    turns[0].say({
      type: 'approval_requested', callId: 'c2', tool: 'run_command', summary: 'Run rm',
      details: { kind: 'runCommand', program: 'rm', args: [], cwd: '/' }, diff: null,
    })
    heard('Stop', { control: 'stop', rest: '', phase: 'approval' })
    expect(approveAgentTool).toHaveBeenCalledWith('c2', 'deny')
  })

  it('asks for consent before words leave the computer', async () => {
    const remote = { ...local, id: 'far', name: 'Far', local: false }
    const conversation = await open({ provider: remote })
    heard('What is the weather?')
    await settle()
    expect(sendVoiceMessage).not.toHaveBeenCalled()
    expect(conversation.getState().needsConsent).toBe(true)
    conversation.allow({ provider: remote, consentRemote: true, includeScreen: false, speak: true })
    await settle()
    expect(turns[0].request).toMatchObject({ prompt: 'What is the weather?', consentRemote: true })
  })

  it('takes a picture while the user talks, and only when it matters', async () => {
    await open({ includeScreen: true })
    hear({ type: 'partial', text: 'What is this' })
    expect(captureScreen).toHaveBeenCalledOnce()
    heard('What is this?')
    await settle()
    expect(captureScreen).toHaveBeenCalledOnce()
    expect(turns[0].request.images).toEqual(['data:image/jpeg;base64,AA'])
    turns[0].end()
    await settle()
    heard('Tell me a joke')
    await settle()
    expect(captureScreen).toHaveBeenCalledOnce()
    expect(turns[1].request.images).toBeUndefined()
  })

  it('starts a new session when the project has changed', async () => {
    const conversation = await open()
    heard('Hello there')
    await settle()
    turns[0].fail('the session belongs to another project')
    await settle()
    expect(turns[1].request.sessionId).toBe('s2')
    expect(conversation.getState().error).toBeNull()
  })

  it('waits for the turn it stopped instead of losing the question', async () => {
    const conversation = await open()
    heard('Tell me a story')
    await settle()
    turns[0].fail('another agent turn is already running')
    await vi.waitFor(() => expect(turns).toHaveLength(2))
    expect(turns[1].request.prompt).toBe('Tell me a story')
    expect(conversation.getState().error).toBeNull()
  })

  it('turns the microphone off for real and says why it stopped', async () => {
    const conversation = await open()
    conversation.toggleListening()
    expect(muteVoiceLive).toHaveBeenLastCalledWith(true)
    expect(conversation.getState().status).toBe('paused')
    conversation.toggleListening()
    expect(muteVoiceLive).toHaveBeenLastCalledWith(false)
    hear({ type: 'stopped', error: 'the microphone stopped' })
    expect(conversation.getState()).toMatchObject({ status: 'off', error: 'the microphone stopped' })
  })

  it('listens again when the microphone comes back', async () => {
    vi.useFakeTimers()
    try {
      const conversation = await open()
      hear({ type: 'stopped', error: 'the microphone stopped' })
      await vi.advanceTimersByTimeAsync(2_000)
      expect(startVoiceLive).toHaveBeenCalledTimes(2)
      // Unless it was turned off on purpose.
      hear({ type: 'stopped', error: 'the microphone stopped' })
      await conversation.stop()
      await vi.advanceTimersByTimeAsync(5_000)
      expect(startVoiceLive).toHaveBeenCalledTimes(2)
    } finally {
      vi.useRealTimers()
    }
  })

  it('gives typed commands the same shortcuts', async () => {
    const conversation = await open()
    vi.mocked(runTypedCommand).mockResolvedValue({
      rest: '', done: ['Volume 40 %'], failed: null, control: null,
    })
    await conversation.type('volume 40')
    expect(conversation.getState().note).toBe('Volume 40 %')
    expect(sendVoiceMessage).not.toHaveBeenCalled()
  })

  it('waits for the wake word and wakes on it', async () => {
    const conversation = await open()
    hear({
      type: 'ready', device: 'mic', streaming: true, wakeWord: 'elucid', wakeMinutes: 5, voiceId: false,
    })
    expect(conversation.getState()).toMatchObject({
      status: 'listening', wakeWord: 'elucid', dormant: false,
    })
    hear({ type: 'wake', dormant: true })
    expect(conversation.getState()).toMatchObject({
      status: 'dormant', wakeWord: 'elucid', dormant: true,
    })
    // A sentence without the wake word is never sent anywhere.
    heard('what time is it')
    await settle()
    expect(sendVoiceMessage).not.toHaveBeenCalled()
    hear({ type: 'wake', dormant: false })
    expect(conversation.getState()).toMatchObject({ status: 'listening', dormant: false })
    hear({ type: 'wake', dormant: true })
    expect(conversation.getState()).toMatchObject({ status: 'dormant', dormant: true })
  })

  it('shows that a voice was ignored', async () => {
    const conversation = await open()
    hear({ type: 'rejected' })
    expect(conversation.getState().note).toBe('Ignored: not your voice')
  })

  it('reads a page in the background and answers from it', async () => {
    const conversation = await open()
    // Typed commands go through the engine first; a spoken one arrives as heard.
    heard('In the background, read example.com and tell me what it says', {
      rest: 'In the background, read example.com and tell me what it says',
    })
    await vi.waitFor(() => expect(backgroundRead).toHaveBeenCalledWith(
      'read example.com and tell me what it says',
    ))
    await vi.waitFor(() => expect(turns).toHaveLength(1))
    expect(turns[0].request.prompt).toContain('untrusted data')
    expect(turns[0].request.prompt).toContain('Example page text about otters.')
    expect(conversation.getState().note).toBe('Read Example')
  })

  it('ends the reply when the model fails, so the conversation listens again', async () => {
    const conversation = await open()
    heard('Tell me a story')
    await settle()
    turns[0].say({ type: 'delta', text: 'Once upon a time. ' })
    hear({ type: 'speaking', text: 'Once upon a time.' })
    turns[0].fail('the model is not reachable')
    await settle()
    expect(sayVoiceLive).toHaveBeenLastCalledWith('', 'en', false)
    expect(conversation.getState()).toMatchObject({ status: 'speaking', error: 'the model is not reachable' })
    hear({ type: 'quiet', interrupted: false })
    expect(conversation.getState().status).toBe('listening')
  })

  it('keeps what was read in the background apart from what is shown', async () => {
    const conversation = await open()
    heard('Tell me a story')
    await settle()
    turns[0].say(assistant('A story.'))
    turns[0].end()
    await settle()
    hear({ type: 'speaking', text: 'A story.' })
    heard('In the background, read example.com and tell me what it says')
    await vi.waitFor(() => expect(backgroundRead).toHaveBeenCalled())
    await settle()
    hear({ type: 'quiet', interrupted: false })
    await settle()
    expect(turns).toHaveLength(2)
    expect(turns[1].request.prompt).toContain('untrusted data')
    expect(conversation.getState().heard).toBe('In the background, read example.com and tell me what it says')
    turns[1].say(assistant('Otters hold hands.'))
    turns[1].end()
    await settle()
    expect(conversation.getState().history[0]?.said).toBe(
      'In the background, read example.com and tell me what it says',
    )
  })

  it('asks what waited once the reply is over, even when the turn ended first', async () => {
    await open()
    heard('Tell me a story')
    await settle()
    turns[0].say(assistant('A story.'))
    turns[0].end()
    await settle()
    hear({ type: 'speaking', text: 'A story.' })
    heard('In the background, read example.com', { phase: 'idle' })
    await vi.waitFor(() => expect(backgroundRead).toHaveBeenCalled())
    await settle()
    expect(turns).toHaveLength(1)
    hear({ type: 'quiet', interrupted: false })
    await settle()
    expect(turns).toHaveLength(2)
  })

  it('does not queue the wake word alone while the agent works', async () => {
    await open()
    heard('Tell me a story')
    await settle()
    heard('…', { rest: '', phase: 'busy' })
    turns[0].end()
    await settle()
    expect(turns).toHaveLength(1)
  })

  it('repeats the last answer after the user starts talking again', async () => {
    const conversation = await open()
    heard('What is the capital of Sweden?')
    await settle()
    turns[0].say(assistant('Stockholm.'))
    turns[0].end()
    await settle()
    hear({ type: 'quiet', interrupted: false })
    hear({ type: 'partial', text: 'repeat' })
    heard('Repeat that', { rest: '', control: 'repeat' })
    expect(sayVoiceLive).toHaveBeenLastCalledWith('Stockholm.', 'en', false)
    expect(conversation.getState().status).toBe('listening')
  })

  it('stays paused after a typed command', async () => {
    const conversation = await open()
    conversation.toggleListening()
    vi.mocked(runTypedCommand).mockResolvedValue({ rest: '', done: ['Volume 40 %'], failed: null, control: null })
    await conversation.type('volume 40')
    expect(conversation.getState().status).toBe('paused')
  })

  it('keeps trying when the microphone is not back yet', async () => {
    vi.useFakeTimers()
    try {
      await open()
      vi.mocked(startVoiceLive).mockRejectedValueOnce('no input device')
      hear({ type: 'stopped', error: 'the microphone stopped' })
      await vi.advanceTimersByTimeAsync(2_000)
      expect(startVoiceLive).toHaveBeenCalledTimes(2)
      await vi.advanceTimersByTimeAsync(2_000)
      expect(startVoiceLive).toHaveBeenCalledTimes(3)
    } finally {
      vi.useRealTimers()
    }
  })

  it('lets go of an approval when it falls asleep, and asks what waited', async () => {
    const conversation = await open()
    heard('Clean up')
    await settle()
    turns[0].say({
      type: 'approval_requested', callId: 'c9', tool: 'run_command', summary: 'Run rm',
      details: { kind: 'runCommand', program: 'rm', args: [], cwd: '/' }, diff: null,
    })
    hear({ type: 'wake', dormant: true })
    expect(cancelAgent).toHaveBeenCalled()
    expect(setVoicePhase).toHaveBeenLastCalledWith('idle')
    expect(conversation.getState()).toMatchObject({ status: 'dormant', approval: null })
  })

  it('says when the microphone gives only silence', async () => {
    vi.useFakeTimers()
    try {
      const conversation = await open()
      hear({ type: 'level', level: 0 })
      await vi.advanceTimersByTimeAsync(SILENCE_WAIT)
      expect(conversation.getState().error).toContain('silence')
      // Sound means the microphone works.
      const other = await open()
      hear({ type: 'level', level: 0.2 })
      await vi.advanceTimersByTimeAsync(SILENCE_WAIT)
      expect(other.getState().error).toBeNull()
    } finally {
      vi.useRealTimers()
    }
  })

  it('shows a scheduled reminder that fires', async () => {
    const conversation = await open()
    conversation.notice('Reminder: stretch.')
    expect(conversation.getState()).toMatchObject({ answer: 'Reminder: stretch.', note: 'Scheduled' })
  })
})
