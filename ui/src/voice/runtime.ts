import type { AiProvider } from '../types'

export type VoiceRisk = 'readonly' | 'approval' | 'blocked'

export function classifyVoiceCommand(text: string): VoiceRisk {
  const value = text.toLowerCase()
  if (
    ['.ssh/', '.aws/credentials', '.git-credentials', 'id_rsa', 'keychain'].some(
      (needle) => value.includes(needle),
    ) ||
    ['javascript:', 'file:', 'data:', 'vbscript:'].some((needle) =>
      value.includes(needle),
    ) ||
    ['self-tamper', 'noca.config', 'safetygate'].some((needle) =>
      value.includes(needle),
    )
  ) {
    return 'blocked'
  }
  if (
    [
      'delete', 'remove', 'send', 'submit', 'post', 'publish', 'pay', 'buy',
      'install', 'allow', 'approve', 'confirm', 'restart', 'shutdown',
      'overwrite', 'uninstall', 'transfer', 'withdraw', 'deploy', 'merge',
    ].some((needle) => value.includes(needle))
  ) {
    return 'approval'
  }
  return 'readonly'
}

export function providerLabel(provider: AiProvider): string {
  return `${provider.name} · ${provider.local ? 'local model' : 'paid API'} · ${provider.model}`
}

export function defaultProvider(providers: AiProvider[]): AiProvider | undefined {
  return providers.find((provider) => provider.isDefault) ?? providers[0]
}

const ABBREVIATION =
  /(?:^|\s)(?:e\.g|i\.e|etc|vs|dr|mr|mrs|ms|st|no|t\.ex|bl\.a|dvs|osv|ca|kl|nr|m\.m|s\.k|f\.d)\.$/i

/**
 * Cuts a reply that is still being written into sentences to read aloud, each
 * one as soon as it is complete. Code blocks are left out.
 */
export class SentenceFeed {
  private rest = ''
  private inCode = false

  push(delta: string): string[] {
    this.rest += delta
    return this.cut(false)
  }

  /** The reply is complete: whatever is left. */
  finish(): string[] {
    const sentences = this.cut(true)
    this.rest = ''
    this.inCode = false
    return sentences
  }

  private cut(all: boolean): string[] {
    const sentences: string[] = []
    const add = (text: string) => {
      const clean = text.trim()
      if (/[\p{L}\p{N}]/u.test(clean)) sentences.push(clean)
    }
    for (;;) {
      const fence = this.rest.indexOf('```')
      if (this.inCode) {
        if (fence < 0) {
          // A fence may be cut in two between deltas.
          this.rest = this.rest.slice(-2)
          return sentences
        }
        this.rest = this.rest.slice(fence + 3)
        this.inCode = false
        continue
      }
      const prose = fence < 0 ? this.rest : this.rest.slice(0, fence)
      const end = sentenceEnd(prose)
      if (end > 0) {
        add(prose.slice(0, end))
        this.rest = this.rest.slice(end)
        continue
      }
      if (fence >= 0) {
        add(prose)
        this.rest = this.rest.slice(fence + 3)
        this.inCode = true
        continue
      }
      if (all) {
        add(this.rest)
        this.rest = ''
      }
      return sentences
    }
  }
}

function sentenceEnd(text: string): number {
  // The space after it shows that the mark is not inside a number or a name.
  const marks = /[.!?…]+["'”’)\]]*(?=\s)|\n+/g
  for (let mark = marks.exec(text); mark; mark = marks.exec(text)) {
    const end = mark.index + mark[0].length
    const sentence = text.slice(0, end)
    if (mark[0].startsWith('\n')) {
      if (sentence.trim()) return end
      continue
    }
    if (ABBREVIATION.test(sentence) || /(?:^|\n)\s*\d+\.$/.test(sentence)) continue
    return end
  }
  // A sentence without end is read in parts, at a comma.
  if (text.length > 220) {
    const comma = text.lastIndexOf(', ', 200)
    if (comma > 80) return comma + 1
  }
  return 0
}

const SCREEN_WORDS = new RegExp(
  String.raw`(?<![\p{L}])(?:screen|look|looking|see|seeing|this|these|here|window|page|tab|image|picture|photo|video|button|icon|menu|error|chart|diagram|highlighted|selected|summari[sz]e|translate|skärm\p{L}*|titta|tittar|ser|se|syns|detta|denna|dessa|den här|det här|de här|här|fönst\p{L}*|sida|sidan|flik\p{L}*|bild|bilden|videon|knapp\p{L}*|ikon\p{L}*|meny\p{L}*|fel|felet|markera\p{L}*|sammanfatta|översätt)(?![\p{L}])`,
  'iu',
)

/** Whether a question may be about what is on the screen. */
export function refersToScreen(text: string): boolean {
  return SCREEN_WORDS.test(text)
}

const NO = [
  'no', 'nope', 'deny', 'cancel', 'stop', "don't", 'dont', 'not', 'wait', 'never',
  'nej', 'nä', 'avbryt', 'inte', 'neka', 'vänta', 'aldrig', 'stopp',
]
const YES = [
  'yes', 'yeah', 'yep', 'approve', 'ok', 'okay', 'sure', 'go', 'ja', 'jo', 'japp', 'okej',
  'godkänn', 'godkann', 'kör', 'kor', 'tillåt', 'tillat', 'absolut', 'gärna',
]

/** A spoken yes or no. Anything longer or unclear is neither. */
export function approvalDecision(text: string): 'approve' | 'deny' | null {
  const words = text
    .toLowerCase()
    .replace(/[^\p{L}'\s]/gu, ' ')
    .split(/\s+/)
    .filter(Boolean)
  if (words.length === 0 || words.length > 5) return null
  if (words.some((word) => NO.includes(word))) return 'deny'
  if (words.some((word) => YES.includes(word)) || words.join(' ') === 'do it') return 'approve'
  return null
}

function field(details: unknown, name: string): string {
  if (details === null || typeof details !== 'object') return ''
  const value = (details as Record<string, unknown>)[name]
  return typeof value === 'string' ? value : ''
}

/** The question read aloud before a tool may act. */
export function approvalQuestion(tool: string, details: unknown, language: string): string {
  const swedish = language.toLowerCase().startsWith('sv')
  const ask = (english: string, svenska: string) => (swedish ? svenska : english)
  const file = field(details, 'path').split('/').filter(Boolean).pop() ?? ''
  if (tool === 'open_url') {
    let host = ''
    try {
      host = new URL(field(details, 'url')).hostname.replace(/^www\./, '')
    } catch {
      // The bar shows the whole address.
    }
    if (host) return ask(`Shall I open ${host}?`, `Ska jag öppna ${host}?`)
  }
  if (tool === 'open_path' && file) return ask(`Shall I open ${file}?`, `Ska jag öppna ${file}?`)
  if (tool === 'write_file' && file) return ask(`Shall I write ${file}?`, `Ska jag skriva ${file}?`)
  const program = field(details, 'program').split('/').pop() ?? ''
  if (tool === 'launch_app' && program) {
    return ask(`Shall I start ${program}?`, `Ska jag starta ${program}?`)
  }
  if (tool === 'run_command' && program) {
    return ask(`Shall I run ${program}?`, `Ska jag köra ${program}?`)
  }
  return ask('Is that all right?', 'Går det bra?')
}

/** The end of a sentence that is still being said: the newest words matter. */
export function newestWords(text: string, longest = 62): string {
  if (text.length <= longest) return text
  const cut = text.slice(-longest)
  const space = cut.indexOf(' ')
  return `…${space < 0 ? cut : cut.slice(space)}`
}
