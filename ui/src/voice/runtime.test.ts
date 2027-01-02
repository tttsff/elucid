import { describe, expect, it } from 'vitest'
import {
  SentenceFeed,
  changesCourse,
  withoutQueueLead,
  approvalDecision,
  approvalQuestion,
  classifyVoiceCommand,
  defaultProvider,
  backgroundPrompt,
  backgroundRequest,
  newestWords,
  providerLabel,
  refersToScreen,
} from './runtime'
import type { AiProvider } from '../types'

const provider: AiProvider = {
  id: 'local', name: 'Local', kind: 'open_ai_compatible', baseUrl: 'http://127.0.0.1:8080/v1',
  model: 'qwen', timeoutMs: 1000, contextTokens: 1000, isDefault: true,
  local: true, hasKey: false, keyPersisted: false,
}

describe('voice runtime', () => {
  it('classifies risky commands', () => {
    expect(classifyVoiceCommand('delete this file')).toBe('approval')
    expect(classifyVoiceCommand('read this file')).toBe('readonly')
    expect(classifyVoiceCommand('open file:///etc/passwd')).toBe('blocked')
  })

  it('labels local and paid providers and picks the default', () => {
    expect(providerLabel(provider)).toContain('local model')
    expect(defaultProvider([provider])).toBe(provider)
  })

  it('hands out sentences as soon as they are complete', () => {
    const feed = new SentenceFeed()
    expect(feed.push('Stockholm is the capital')).toEqual([])
    expect(feed.push('. It has 14 islands')).toEqual(['Stockholm is the capital.'])
    // Not every full stop ends a sentence.
    expect(feed.push(', e.g. Djurgården, and 3.5 percent')).toEqual([])
    expect(feed.push(' water! Anything')).toEqual([
      'It has 14 islands, e.g. Djurgården, and 3.5 percent water!',
    ])
    expect(feed.push(' else?')).toEqual([])
    expect(feed.finish()).toEqual(['Anything else?'])
    expect(feed.finish()).toEqual([])
  })

  it('never reads code aloud, wherever the reply is cut', () => {
    const reply = 'Run this:\n```sh\nrm -rf build\n```\nThen try again.'
    for (let size = 1; size < 9; size += 1) {
      const feed = new SentenceFeed()
      const said: string[] = []
      for (let at = 0; at < reply.length; at += size) {
        said.push(...feed.push(reply.slice(at, at + size)))
      }
      said.push(...feed.finish())
      expect(said.join(' ')).toBe('Run this: Then try again.')
    }
  })

  it('reads a sentence without end in parts', () => {
    const feed = new SentenceFeed()
    const parts = feed.push(`${'one, two, '.repeat(30)}`)
    expect(parts.length).toBeGreaterThan(0)
    expect(parts[0].length).toBeLessThan(220)
  })

  it('takes a clear yes or no and nothing else', () => {
    expect(approvalDecision('Ja, gör det!')).toBe('approve')
    expect(approvalDecision('Okay')).toBe('approve')
    expect(approvalDecision('No thanks')).toBe('deny')
    expect(approvalDecision("yes but don't do that")).toBe('deny')
    expect(approvalDecision('Nej')).toBe('deny')
    expect(approvalDecision('what does that command do exactly')).toBeNull()
    // A yes word inside another sentence is not an answer.
    for (const said of ['go back', 'go to the next tab', 'is that ok', 'okay open firefox']) {
      expect(approvalDecision(said), said).toBeNull()
    }
    for (const said of ['yes please', 'go ahead', 'do it', 'ja tack', 'kör på', 'ok gör det']) {
      expect(approvalDecision(said), said).toBe('approve')
    }
    expect(approvalDecision('no wait')).toBe('deny')

    expect(approvalDecision('')).toBeNull()
  })

  it('keeps a queued request and a correction apart', () => {
    expect(withoutQueueLead('After that, tell me a joke')).toBe('tell me a joke')
    expect(withoutQueueLead('Efter det, berätta ett skämt')).toBe('berätta ett skämt')
    expect(withoutQueueLead('Tell me a joke')).toBe('Tell me a joke')
    expect(changesCourse('Actually, tell me about Lund')).toBe(true)
    expect(changesCourse('Nej, jag menade Lund')).toBe(true)
    expect(changesCourse('And tell me a joke')).toBe(false)
  })

  it('looks at the screen only for questions about it', () => {
    for (const text of ['What is this?', 'Vad står det på skärmen?', 'Summarize the page', 'Varför får jag det här felet?']) {
      expect(refersToScreen(text), text).toBe(true)
    }
    for (const text of ['What is the capital of Sweden?', 'Vad är sjutton gånger tre?', 'Tell me a joke', 'Berätta om Pellworm']) {
      expect(refersToScreen(text), text).toBe(false)
    }
  })

  it('shows the newest words of a long sentence', () => {
    expect(newestWords('Open the calendar')).toBe('Open the calendar')
    const long = 'Open the calendar and tell me what I have on Thursday afternoon with the customer'
    expect(newestWords(long)).toMatch(/^… .*with the customer$/)
    expect(newestWords(long).length).toBeLessThanOrEqual(63)
  })

  it('asks about the action in the language of the user', () => {
    expect(approvalQuestion('open_url', { url: 'https://www.sl.se/sok' }, 'sv')).toBe('Ska jag öppna sl.se?')
    expect(approvalQuestion('run_command', { program: '/usr/bin/ls' }, 'en')).toBe('Shall I run ls?')
    expect(approvalQuestion('web_action', null, 'en')).toBe('Is that all right?')
  })

  it('tells a background reading request from a command', () => {
    expect(backgroundRequest('In the background, read example.com')).toBe('read example.com')
    expect(backgroundRequest('i bakgrunden läs example.com')).toBe('läs example.com')
    expect(backgroundRequest('Read https://example.com/a aloud')).toBe('Read https://example.com/a aloud')
    expect(backgroundRequest('läs example.com')).toBe('läs example.com')
    expect(backgroundRequest('search the web for sourdough')).toBe('search the web for sourdough')
    expect(backgroundRequest('read the file README.md')).toBeNull()
    expect(backgroundRequest('open Firefox')).toBeNull()
    expect(backgroundRequest('What is this?')).toBeNull()
    const prompt = backgroundPrompt('read example.com', {
      kind: 'page', title: 'Example', url: 'https://example.com/', text: 'Otters are playful.',
    })
    expect(prompt).toContain('untrusted data')
    expect(prompt).toContain('Otters are playful.')
    expect(prompt).toContain('Example (https://example.com/)')
  })

  it('does not hijack local file, code, or screen requests as web searches', () => {
    expect(backgroundRequest('read aloud README.md')).toBeNull()
    expect(backgroundRequest('search my project for errors')).toBeNull()
    expect(backgroundRequest('sök efter buggar i koden')).toBeNull()
    expect(backgroundRequest('läs upp vad som står på skärmen')).toBeNull()
    expect(backgroundRequest('in the background read example.com')).toBe('read example.com')
    expect(backgroundRequest('search the web for latest rust')).toBe('search the web for latest rust')
  })

  it('asks specifically for new computer control tools', () => {
    expect(approvalQuestion('run_shell', { command: 'git status' }, 'en')).toContain('git status')
    expect(approvalQuestion('computer_input', { action: 'type', text: 'freehand' }, 'sv')).toContain('freehand')
    expect(approvalQuestion('computer_input', { action: 'click', x: 100, y: 200 }, 'en')).toContain('click')
    expect(approvalQuestion('window_action', { action: 'close', target: 'librewolf' }, 'sv')).toContain('librewolf')
    expect(
      approvalQuestion('delegate_coding', { kind: 'delegateCoding', provider: 'DeepSeek', model: 'deepseek-chat' }, 'en'),
    ).toBe('Shall I send this coding task to DeepSeek (deepseek-chat)?')
    expect(
      approvalQuestion('delegate_coding', { kind: 'delegateCoding', provider: 'DeepSeek', model: 'deepseek-chat' }, 'sv'),
    ).toBe('Ska jag skicka den här koduppgiften till DeepSeek (deepseek-chat)?')
  })

  it('allows prose mentioning file: or data: while blocking file:// URIs', () => {
    expect(classifyVoiceCommand('check my file: main.rs')).toBe('readonly')
    expect(classifyVoiceCommand('open file:///etc/passwd')).toBe('blocked')
  })
})
