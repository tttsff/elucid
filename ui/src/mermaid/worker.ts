import { renderDiagram, type MermaidPalette } from './render'

self.onmessage = async (
  event: MessageEvent<{ source: string; palette: MermaidPalette }>,
) => {
  self.postMessage(await renderDiagram(event.data.source, event.data.palette))
}
