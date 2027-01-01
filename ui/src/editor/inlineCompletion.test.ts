import { describe, expect, it } from 'vitest'
import {
  advanceSuggestion,
  completionContext,
  isSecretCompletionPath,
  shouldRequestCompletion,
  suggestionMatches,
} from './inlineCompletion'

describe('inline completion helpers', () => {
  it('never sends files that may hold secrets', () => {
    for (const path of [
      '.env',
      '.env.local',
      'config/.env.production',
      'certs/server.pem',
      '.ssh/config',
      'keys/id_ed25519',
      'client_secret.json',
      '.npmrc',
    ]) {
      expect(isSecretCompletionPath(path), path).toBe(true)
    }
    for (const path of ['src/main.rs', 'ui/src/environment.ts', 'src/monkey.py']) {
      expect(isSecretCompletionPath(path), path).toBe(false)
    }
  })

  it('asks only at the end of typed code', () => {
    const doc = 'fn main() {\n    let x = \n}\n'
    const head = doc.indexOf('= ') + 2
    expect(shouldRequestCompletion(doc, head)).toBe(true)
    // Cursor inside a word, after a closing bracket, on an empty line or in a comment.
    expect(shouldRequestCompletion('value', 3)).toBe(false)
    expect(shouldRequestCompletion('call()', 6)).toBe(false)
    expect(shouldRequestCompletion('fn a() {\n    ', 13)).toBe(false)
    expect(shouldRequestCompletion('let a = 1 // note', 17)).toBe(false)
  })

  it('sends a bounded window around the cursor', () => {
    const doc = 'a'.repeat(5000) + '|' + 'b'.repeat(2000)
    const { prefix, suffix } = completionContext(doc, 5000)
    expect(prefix).toHaveLength(3000)
    expect(suffix.startsWith('|')).toBe(true)
    expect(suffix).toHaveLength(800)
  })

  it('keeps the rest of a suggestion while the typed text matches it', () => {
    const suggestion = { from: 4, text: 'total + 1', doc: 'sum ;' }
    expect(advanceSuggestion(suggestion, 'sum t;', 5)).toEqual({
      from: 5,
      text: 'otal + 1',
      doc: 'sum t;',
    })
    expect(advanceSuggestion(suggestion, 'sum x;', 5)).toBeNull()
    expect(advanceSuggestion(suggestion, 'sum total + 1;', 14)).toBeNull()
    expect(suggestionMatches(suggestion, 'sum ;', 4, 4)).toBe(true)
    expect(suggestionMatches(suggestion, 'sum ;', 3, 3)).toBe(false)
  })
})
