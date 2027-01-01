import { describe, expect, it } from 'vitest'
import { renderDiagram, type MermaidPalette } from './render'

const dark: MermaidPalette = {
  dark: true,
  background: '#080b10',
  node: '#151b24',
  nodeBorder: '#566376',
  text: '#eef3f9',
  line: '#7f8ca0',
  group: '#0a0e14',
  note: '#1b2430',
}

const light: MermaidPalette = {
  dark: false,
  background: '#ffffff',
  node: '#e8edf4',
  nodeBorder: '#6e7b8e',
  text: '#121822',
  line: '#5a6678',
  group: '#f8fafc',
  note: '#e4ebf4',
}

async function svgOf(source: string, palette = dark): Promise<string> {
  const result = await renderDiagram(source, palette)
  if (!result.ok) throw new Error(result.message)
  return result.svg
}

describe('renderDiagram', () => {
  it('draws a flowchart with the app colours written into the SVG', async () => {
    const result = await renderDiagram('flowchart LR\n  A[Start] --> B{Ok?}', dark)
    expect(result.ok).toBe(true)
    if (!result.ok) return
    expect(result.svg).toMatch(/^<svg/)
    expect(result.svg).toContain('Start')
    expect(result.svg).toContain(dark.node)
    expect(result.svg).toContain(dark.line)
    expect(result.svg).not.toContain('var(')
    expect(result.width).toBeGreaterThan(0)
    expect(result.label).toBe('Mermaid diagram (flowchart)')
  })

  it('switches to the light theme and uses the diagram title as its label', async () => {
    const result = await renderDiagram(
      'flowchart LR\n  accTitle: Order flow & more\n  A --> B',
      light,
    )
    expect(result.ok).toBe(true)
    if (!result.ok) return
    expect(result.svg).toContain(light.node)
    expect(result.svg).not.toContain(dark.node)
    expect(result.label).toBe('Order flow & more')
  })

  it.each([
    ['sequence', 'sequenceDiagram\n  A->>B: hi'],
    ['classDiagram', 'classDiagram\n  A <|-- B'],
    ['stateDiagram', 'stateDiagram-v2\n  [*] --> Idle'],
    ['er', 'erDiagram\n  A ||--o{ B : has'],
    ['pie', 'pie\n  "a" : 1\n  "b" : 2'],
    ['gantt', 'gantt\n  dateFormat YYYY-MM-DD\n  A :a, 2027-01-01, 3d'],
    ['mindmap', 'mindmap\n  root\n    a'],
    ['gitGraph', 'gitGraph\n  commit'],
  ])('draws a %s diagram', async (type, source) => {
    const result = await renderDiagram(source, dark)
    expect(result.ok).toBe(true)
    if (result.ok) expect(result.label).toBe(`Mermaid diagram (${type})`)
  })

  it('reports syntax errors with the line and a hint', async () => {
    const result = await renderDiagram('flowchart LR\n  A[Start --> B', dark)
    expect(result.ok).toBe(false)
    if (result.ok) return
    expect(result.message).toContain('Error at line 2')
    expect(result.message).toContain('Expected')
  })

  it('reports unknown diagram types without the plugin hint', async () => {
    const result = await renderDiagram('hello world', dark)
    expect(result).toEqual({ ok: false, message: 'Unknown diagram type.' })
    expect(await renderDiagram('', dark)).toEqual({
      ok: false,
      message: 'Unknown diagram type.',
    })
  })

  it('refuses diagrams that are too large to draw', async () => {
    const huge = 'flowchart LR\n' + 'A'.repeat(60_000)
    expect(await renderDiagram(huge, dark)).toEqual({
      ok: false,
      message: 'The diagram is too large to draw.',
    })
    const packet = await renderDiagram('packet-beta\n0-99999999: "x"', dark)
    expect(packet).toEqual({ ok: false, message: 'The diagram is too large to draw.' })
  })

  describe('malicious input', () => {
    it('keeps HTML in labels as text', async () => {
      const svg = await svgOf(
        'flowchart LR\n  A["<img src=x onerror=alert(1)>"] --> B["<script>alert(1)</script>"]',
      )
      expect(svg).not.toMatch(/<(script|img)\b|\sonerror=/i)
      expect(svg).toContain('&lt;script&gt;')
    })

    it('drops external and javascript: links and click callbacks', async () => {
      const svg = await svgOf(
        'flowchart LR\n  A --> B\n  click A href "https://evil.test" _blank\n' +
          '  click B href "javascript:alert(1)"\n  click A call alert(1)',
      )
      expect(svg).not.toMatch(/evil\.test|javascript:|<a\b|alert\(1\)/)
    })

    it('drops remote images', async () => {
      const svg = await svgOf(
        'flowchart LR\n  A@{ img: "https://evil.test/p.png", label: "x", w: 60, h: 60 }',
      )
      expect(svg).not.toMatch(/evil\.test|<image/)
    })

    it('ignores theme, security and CSS overrides in the diagram text', async () => {
      const svg = await svgOf(
        '%%{init: {"theme":"forest","securityLevel":"loose","htmlLabels":true,' +
          '"themeCSS":"@import url(https://evil.test/x.css);",' +
          '"themeVariables":{"primaryColor":"#ff0000"},"maxTextSize":9999999}}%%\n' +
          'flowchart LR\n  A --> B\n  click A href "https://evil.test"',
      )
      expect(svg).toContain(dark.node)
      expect(svg).not.toMatch(/#ff0000|evil\.test|@import|<style|<a\b/i)
    })

    it('ignores theme overrides in front matter', async () => {
      const svg = await svgOf(
        '---\nconfig:\n  theme: forest\n  securityLevel: loose\n---\nflowchart LR\n  A --> B',
      )
      expect(svg).toContain(dark.node)
    })

    it('rejects style values that could load external resources', async () => {
      const result = await renderDiagram(
        'flowchart LR\n  A --> B\n  style A fill:url(https://evil.test/a)',
        dark,
      )
      expect(result.ok).toBe(false)
    })

    it('never emits script, foreignObject or event attributes', async () => {
      for (const source of [
        'sequenceDiagram\n  A->>B: <img src=x onerror=alert(1)>',
        'classDiagram\n  A : +"<script>alert(1)</script>"',
        'stateDiagram-v2\n  s1 : <svg onload=alert(1)>',
        'pie\n  "<script>alert(1)</script>" : 1',
        'mindmap\n  root("<foreignObject><iframe src=x></iframe></foreignObject>")',
      ]) {
        const svg = await svgOf(source)
        // Markup only: the same text inside a label is escaped and harmless.
        const markup = svg.replace(/<text\b[\s\S]*?<\/text>/g, '')
        expect(markup).not.toMatch(/<(script|foreignObject|iframe)\b|<[^>]+\son\w+=/i)
        expect(svg).not.toContain('<script>')
      }
    })
  })
})
