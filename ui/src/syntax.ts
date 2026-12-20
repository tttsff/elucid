import type { HighlighterCore } from 'shiki/core'
import type { ThemedToken } from 'shiki'
import type { Theme } from './theme'
import type { SourceRef } from './types'

const SHIKI_LANGUAGES = [
  'typescript',
  'tsx',
  'javascript',
  'jsx',
  'python',
  'java',
  'yaml',
  'hcl',
  'json',
  'toml',
  'markdown',
  'html',
  'css',
  'bash',
  'sql',
  'rust',
  'go',
]

const THEME_NAMES: Record<Theme, string> = {
  dark: 'github-dark',
  light: 'github-light',
  contrast: 'github-dark-high-contrast',
}

const LANGUAGES = new Set<string>(SHIKI_LANGUAGES)

const EXTENSION_LANGUAGES: Record<string, string> = {
  ts: 'typescript',
  mts: 'typescript',
  cts: 'typescript',
  tsx: 'tsx',
  js: 'javascript',
  mjs: 'javascript',
  cjs: 'javascript',
  jsx: 'jsx',
  py: 'python',
  pyi: 'python',
  pyw: 'python',
  java: 'java',
  yaml: 'yaml',
  yml: 'yaml',
  hcl: 'hcl',
  tf: 'hcl',
  tfvars: 'hcl',
  json: 'json',
  toml: 'toml',
  md: 'markdown',
  markdown: 'markdown',
  html: 'html',
  htm: 'html',
  css: 'css',
  sh: 'bash',
  bash: 'bash',
  zsh: 'bash',
  ksh: 'bash',
  sql: 'sql',
  rs: 'rust',
  go: 'go',
}

const FILENAME_LANGUAGES: Record<string, string> = {
  '.bashrc': 'bash',
  '.bash_profile': 'bash',
  '.bash_login': 'bash',
  '.profile': 'bash',
  '.zshrc': 'bash',
  '.zprofile': 'bash',
  '.zshenv': 'bash',
  pkgbuild: 'bash',
  'cargo.lock': 'toml',
}

export type CodeToken = {
  text: string
  color?: string
  italic?: boolean
  bold?: boolean
  underline?: boolean
}

export type CodeLineTokens = CodeToken[]

function extension(path: string): string | null {
  const file = path.split('/').pop() ?? path
  const dot = file.lastIndexOf('.')
  if (dot < 0 || dot === file.length - 1) return null
  return file.slice(dot + 1).toLowerCase()
}

/** Resolve an Engine language (or path when it is unknown) to a Shiki id. */
export function shikiLanguageFor(
  reference: Pick<SourceRef, 'language' | 'path'>,
): string | null {
  const path = reference.path.toLowerCase()
  if (reference.language) {
    const language = reference.language.toLowerCase()
    if (language === 'javascript' && path.endsWith('.jsx')) return 'jsx'
    if (language === 'typescript' && path.endsWith('.tsx')) return 'tsx'
    return LANGUAGES.has(language) ? language : null
  }

  const file = path.split('/').pop() ?? path
  if (FILENAME_LANGUAGES[file]) return FILENAME_LANGUAGES[file] ?? null
  const extensionLanguage = extension(path)
  return extensionLanguage ? (EXTENSION_LANGUAGES[extensionLanguage] ?? null) : null
}

let highlighterPromise: Promise<HighlighterCore> | null = null

function highlighter(): Promise<HighlighterCore> {
  if (!highlighterPromise) {
    highlighterPromise = (async () => {
      const [core, oniguruma, wasm] = await Promise.all([
        import('shiki/core'),
        import('shiki/engine/oniguruma'),
        import('shiki/wasm'),
      ])
      const languages = await Promise.all([
        import('shiki/langs/typescript.mjs'),
        import('shiki/langs/tsx.mjs'),
        import('shiki/langs/javascript.mjs'),
        import('shiki/langs/jsx.mjs'),
        import('shiki/langs/python.mjs'),
        import('shiki/langs/java.mjs'),
        import('shiki/langs/yaml.mjs'),
        import('shiki/langs/hcl.mjs'),
        import('shiki/langs/json.mjs'),
        import('shiki/langs/toml.mjs'),
        import('shiki/langs/markdown.mjs'),
        import('shiki/langs/html.mjs'),
        import('shiki/langs/css.mjs'),
        import('shiki/langs/bash.mjs'),
        import('shiki/langs/sql.mjs'),
        import('shiki/langs/rust.mjs'),
        import('shiki/langs/go.mjs'),
      ])
      const themes = await Promise.all([
        import('shiki/themes/github-dark.mjs'),
        import('shiki/themes/github-light.mjs'),
        import('shiki/themes/github-dark-high-contrast.mjs'),
      ])
      return core.createHighlighterCore({
        themes: themes.map((theme) => theme.default),
        langs: languages.flatMap((language) =>
          Array.isArray(language.default) ? language.default : [language.default],
        ),
        engine: oniguruma.createOnigurumaEngine(wasm),
      })
    })().catch((error: unknown) => {
      highlighterPromise = null
      throw error
    })
  }
  return highlighterPromise
}

function tokenStyle(token: ThemedToken): CodeToken {
  const flags = token.fontStyle ?? 0
  return {
    text: token.content,
    color: token.color,
    italic: flags > 0 && (flags & 1) !== 0 ? true : undefined,
    bold: flags > 0 && (flags & 2) !== 0 ? true : undefined,
    underline: flags > 0 && (flags & 4) !== 0 ? true : undefined,
  }
}

/**
 * Tokenize code with the pinned Shiki release. Returns null for unsupported
 * languages/themes or when the highlighter cannot load; callers then retain the
 * plain-text line view. The Shiki dependency is loaded lazily on first use.
 */
export async function highlightCode(
  code: string,
  language: string,
  theme: Theme,
): Promise<CodeLineTokens[] | null> {
  const themeName = THEME_NAMES[theme]
  if (!themeName || !LANGUAGES.has(language)) return null
  try {
    const instance = await highlighter()
    const { tokens } = instance.codeToTokens(code, {
      lang: language,
      theme: themeName,
    })
    return tokens.map((line) => line.map(tokenStyle))
  } catch {
    return null
  }
}
