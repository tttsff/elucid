import { describe, expect, it, vi } from 'vitest'
import {
  openTerminalUrl,
  parseOsc133Exit,
  parseOsc133State,
  parseOsc7Cwd,
} from './osc'

describe('parseOsc7Cwd', () => {
  it('returns the decoded path of file URIs', () => {
    expect(parseOsc7Cwd('file://host/path')).toBe('/path')
    expect(parseOsc7Cwd('file:///path/with%20space')).toBe('/path/with space')
    // What the shell helpers emit for a directory containing ' ', '#',
    // '?' and '%'; the URI must decode back to the exact path.
    expect(
      parseOsc7Cwd('file://host/tmp/Engine%20SI%20%231%3F%202%253'),
    ).toBe('/tmp/Engine SI #1? 2%3')
    expect(parseOsc7Cwd('file://localhost/repo/dir')).toBe('/repo/dir')
    expect(parseOsc7Cwd('file://host/')).toBe('/')
  })

  it('accepts only file URIs and rejects invalid values', () => {
    expect(parseOsc7Cwd('http://host/path')).toBeNull()
    expect(parseOsc7Cwd('https://host/path')).toBeNull()
    expect(parseOsc7Cwd('mailto:a@b.c')).toBeNull()
    expect(parseOsc7Cwd('relative/path')).toBeNull()
    expect(parseOsc7Cwd('')).toBeNull()
  })

  it('keeps a malformed percent sequence instead of throwing', () => {
    expect(parseOsc7Cwd('file://host/path%ZZ')).toBe('/path%ZZ')
  })
})

describe('parseOsc133State', () => {
  it('maps the prompt markers to prompt states', () => {
    expect(parseOsc133State('A')).toBe('prompt-start')
    expect(parseOsc133State('B')).toBe('prompt-end')
    expect(parseOsc133State('C')).toBe('command-start')
    expect(parseOsc133State('D')).toBe('command-end')
    expect(parseOsc133State('D;0')).toBe('command-end')
    expect(parseOsc133State('D;1')).toBe('command-end')
  })

  it('returns null for unknown payloads', () => {
    expect(parseOsc133State('')).toBeNull()
    expect(parseOsc133State('X')).toBeNull()
    expect(parseOsc133State('E;0')).toBeNull()
  })
})

describe('parseOsc133Exit', () => {
  it('returns the exit code of D payloads', () => {
    expect(parseOsc133Exit('D;0')).toBe(0)
    expect(parseOsc133Exit('D;1')).toBe(1)
    expect(parseOsc133Exit('D;127')).toBe(127)
  })

  it('returns null for other markers and missing or invalid codes', () => {
    expect(parseOsc133Exit('A')).toBeNull()
    expect(parseOsc133Exit('B')).toBeNull()
    expect(parseOsc133Exit('C')).toBeNull()
    expect(parseOsc133Exit('D')).toBeNull()
    expect(parseOsc133Exit('D;abc')).toBeNull()
    expect(parseOsc133Exit('')).toBeNull()
  })
})

describe('openTerminalUrl', () => {
  it('opens http(s) through the opener and prevents the default', () => {
    const preventDefault = vi.fn()
    const opener = vi.fn(async () => {})
    expect(
      openTerminalUrl('https://example.com', { preventDefault }, opener),
    ).toBe(true)
    expect(preventDefault).toHaveBeenCalledTimes(1)
    expect(opener).toHaveBeenCalledWith('https://example.com')

    const secondPrevent = vi.fn()
    expect(
      openTerminalUrl('http://localhost:3000/x', { preventDefault: secondPrevent }, opener),
    ).toBe(true)
    expect(secondPrevent).toHaveBeenCalledTimes(1)
    expect(opener).toHaveBeenCalledWith('http://localhost:3000/x')
  })

  it('refuses file, javascript, mailto and relative values without opening', () => {
    const preventDefault = vi.fn()
    const opener = vi.fn(async () => {})
    for (const uri of [
      'file:///etc/passwd',
      'javascript:alert(1)',
      'mailto:a@b.c',
      '/relative/path',
      'not-a-url',
      '',
    ]) {
      expect(openTerminalUrl(uri, { preventDefault }, opener)).toBe(false)
    }
    expect(opener).not.toHaveBeenCalled()
    expect(preventDefault).not.toHaveBeenCalled()
  })
})
