/**
 * Pure helpers for inline code suggestions from a local model. The editor
 * shows one suggestion as ghost text after the cursor; Tab accepts it and any
 * other edit dismisses it.
 */

export type InlineSuggestion = {
  /** Document offset the suggestion was requested for. */
  from: number
  /** Text to insert at `from`. */
  text: string
  /** Document text at request time; a suggestion for older text is stale. */
  doc: string
}

/** Pause in typing before a suggestion is requested. */
export const INLINE_COMPLETION_DELAY_MS = 300

/** Characters of code sent before and after the cursor. */
export const INLINE_PREFIX_CHARS = 3000
export const INLINE_SUFFIX_CHARS = 800

const SECRET_FOLDERS = new Set([
  '.ssh',
  '.gnupg',
  '.aws',
  '.kube',
  '.docker',
  '.password-store',
  'secrets',
])

const SECRET_NAMES = new Set([
  '.npmrc',
  '.netrc',
  '_netrc',
  '.pypirc',
  '.git-credentials',
  '.dockercfg',
  'credentials',
  'credentials.json',
  'credentials.yml',
  'credentials.yaml',
  'secrets.json',
  'secrets.yml',
  'secrets.yaml',
  'secrets.toml',
  'service-account.json',
  'id_rsa',
  'id_dsa',
  'id_ecdsa',
  'id_ed25519',
])

const SECRET_EXTENSIONS = [
  '.pem',
  '.key',
  '.p12',
  '.pfx',
  '.jks',
  '.keystore',
  '.kdbx',
  '.asc',
  '.gpg',
  '.ppk',
]

/** Files whose contents are never sent to a model, even a local one. */
export function isSecretCompletionPath(path: string): boolean {
  const segments = path
    .replace(/\\/g, '/')
    .toLowerCase()
    .split('/')
    .filter((part) => part.length > 0)
  const name = segments.at(-1)
  if (!name) return true
  if (segments.slice(0, -1).some((folder) => SECRET_FOLDERS.has(folder))) {
    return true
  }
  if (name === '.env' || name.startsWith('.env.') || name.endsWith('.env')) {
    return true
  }
  return (
    SECRET_NAMES.has(name) ||
    SECRET_EXTENSIONS.some((extension) => name.endsWith(extension)) ||
    name.includes('secret')
  )
}

/** Code around the cursor, trimmed to the sizes the model request uses. */
export function completionContext(
  doc: string,
  head: number,
): { prefix: string; suffix: string } {
  return {
    prefix: doc.slice(Math.max(0, head - INLINE_PREFIX_CHARS), head),
    suffix: doc.slice(head, head + INLINE_SUFFIX_CHARS),
  }
}

/**
 * Whether typing at this cursor should ask for a suggestion: a collapsed
 * cursor at the end of the typed code, not inside a word or right after a
 * closing bracket that the language server already handles.
 */
export function shouldRequestCompletion(doc: string, head: number): boolean {
  const before = doc.slice(0, head)
  const lineStart = before.lastIndexOf('\n') + 1
  const lineBefore = before.slice(lineStart)
  if (lineBefore.trim().length === 0) return false
  const after = doc.slice(head)
  const nextChar = after.charAt(0)
  if (/[\w$]/.test(nextChar)) return false
  const lastChar = before.charAt(before.length - 1)
  if (/[)\]}'"`;,]/.test(lastChar)) return false
  // Prose in comments rarely benefits from code suggestions.
  if (/(^|\s)(\/\/|#)(\s|$)/.test(lineBefore) || /^\s*\*/.test(lineBefore)) {
    return false
  }
  return true
}

/** The suggestion is still valid for this document and cursor. */
export function suggestionMatches(
  suggestion: InlineSuggestion,
  doc: string,
  head: number,
  anchor: number,
): boolean {
  return suggestion.doc === doc && suggestion.from === head && head === anchor
}

/**
 * When the user types text that the suggestion starts with, keep the rest of
 * the suggestion instead of asking again.
 */
export function advanceSuggestion(
  suggestion: InlineSuggestion,
  doc: string,
  head: number,
): InlineSuggestion | null {
  const insertedLength = doc.length - suggestion.doc.length
  if (insertedLength <= 0 || head !== suggestion.from + insertedLength) {
    return null
  }
  const inserted = doc.slice(suggestion.from, head)
  if (
    doc.slice(0, suggestion.from) !== suggestion.doc.slice(0, suggestion.from) ||
    doc.slice(head) !== suggestion.doc.slice(suggestion.from)
  ) {
    return null
  }
  if (!suggestion.text.startsWith(inserted)) return null
  const rest = suggestion.text.slice(inserted.length)
  if (rest.length === 0) return null
  return { from: head, text: rest, doc }
}
