import { createMermaid, MermaidError, type InitializeConfig } from 'mermaid'

/** App colours a diagram is drawn with, read from the design tokens in styles.css. */
export type MermaidPalette = {
  dark: boolean
  background: string
  node: string
  nodeBorder: string
  text: string
  line: string
  group: string
  note: string
}

export type MermaidResult =
  | { ok: true; svg: string; width: number; height: number; label: string }
  | { ok: false; message: string }

const FONT_FAMILY = 'system-ui, sans-serif'

/** Top-level keys a file may not set, on top of the ones Mermaid always locks. */
const LOCKED_KEYS = [
  'theme',
  'themeVariables',
  'themeCSS',
  'darkMode',
  'fontFamily',
  'altFontFamily',
]

const mermaid = createMermaid()

function config(palette: MermaidPalette): InitializeConfig {
  return {
    startOnLoad: false,
    // Like `strict`, but also drops links and images that point outside the app.
    securityLevel: 'stricter',
    secure: LOCKED_KEYS,
    // The SVG is shown as an image, which cannot see the page's CSS variables.
    output: { cssVariables: false },
    theme: palette.dark ? 'dark' : 'default',
    themeVariables: {
      darkMode: palette.dark,
      fontFamily: FONT_FAMILY,
      background: palette.background,
      primaryColor: palette.node,
      primaryBorderColor: palette.nodeBorder,
      primaryTextColor: palette.text,
      mainBkg: palette.node,
      nodeBorder: palette.nodeBorder,
      lineColor: palette.line,
      textColor: palette.text,
      tertiaryColor: palette.group,
      tertiaryBorderColor: palette.nodeBorder,
      tertiaryTextColor: palette.text,
      noteBkgColor: palette.note,
      noteBorderColor: palette.nodeBorder,
      noteTextColor: palette.text,
    },
  }
}

function unescapeXml(text: string): string {
  const entities: Record<string, string> = {
    amp: '&',
    lt: '<',
    gt: '>',
    quot: '"',
    '#39': "'",
  }
  return text.replace(/&(amp|lt|gt|quot|#39);/g, (_, name: string) => entities[name])
}

function errorMessage(error: unknown): string {
  if (error instanceof MermaidError) {
    if (error.code === 'UNSUPPORTED_DIAGRAM') return 'Unknown diagram type.'
    if (error.code === 'LIMIT') return 'The diagram is too large to draw.'
  }
  return error instanceof Error ? error.message : String(error)
}

/** Draws without a DOM, so it can run in the worker. Never throws. */
export async function renderDiagram(
  source: string,
  palette: MermaidPalette,
): Promise<MermaidResult> {
  try {
    mermaid.initialize(config(palette))
    const { svg, width, height, diagramType } = await mermaid.render('diagram', source)
    const title = /<title[^>]*>([^<]*)<\/title>/.exec(svg)?.[1]
    return {
      ok: true,
      svg,
      width,
      height,
      label: title ? unescapeXml(title) : `Mermaid diagram (${diagramType.replace(/-v\d+$/, '')})`,
    }
  } catch (error) {
    return { ok: false, message: errorMessage(error) }
  }
}
