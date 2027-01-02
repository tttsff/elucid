import type { AiProvider } from '../types'

export type CropRect = { x: number; y: number; width: number; height: number }

const VISION_HINTS = [
  'minicpm',
  'gpt-4o',
  'gpt-4.1',
  'claude',
  'gemini',
  'vision',
  'qwen-vl',
  'qwen2-vl',
  'qwen2.5-vl',
  'qwen3-vl',
  'glm-4v',
  'glm-4.1v',
  'glm-4.5v',
  'glm-4.6v',
  'internvl',
  'llava',
  'pixtral',
  'moondream',
  'omni',
]

/** Whether a provider is likely to accept image input. */
export function isVisionProvider(provider: AiProvider | null): boolean {
  if (!provider) return false
  const text = `${provider.name} ${provider.model}`.toLowerCase()
  return VISION_HINTS.some((hint) => text.includes(hint))
}

/**
 * Map an iframe's CSS-pixel rectangle to a pixel crop inside a monitor
 * screenshot. All window/monitor positions are physical pixels, as Tauri
 * reports them.
 */
export function previewCropRect(
  frame: { left: number; top: number; width: number; height: number },
  innerPosition: { x: number; y: number },
  monitorPosition: { x: number; y: number },
  monitorSize: { width: number; height: number },
  scale: number,
  image: { width: number; height: number },
): CropRect | null {
  const safeScale = scale > 0 ? scale : 1
  const logicalMonitorWidth = monitorSize.width / safeScale
  if (logicalMonitorWidth <= 0 || image.width <= 0 || image.height <= 0) return null
  const ratio = image.width / logicalMonitorWidth
  const windowLeft = (innerPosition.x - monitorPosition.x) / safeScale
  const windowTop = (innerPosition.y - monitorPosition.y) / safeScale
  let x = (windowLeft + frame.left) * ratio
  let y = (windowTop + frame.top) * ratio
  let width = frame.width * ratio
  let height = frame.height * ratio
  if (!Number.isFinite(x) || !Number.isFinite(y) || width < 20 || height < 20) return null
  if (x < 0) {
    width += x
    x = 0
  }
  if (y < 0) {
    height += y
    y = 0
  }
  const right = Math.min(image.width, x + width)
  const bottom = Math.min(image.height, y + height)
  width = right - x
  height = bottom - y
  if (width < 20 || height < 20) return null
  return { x: Math.round(x), y: Math.round(y), width: Math.round(width), height: Math.round(height) }
}

export async function loadImage(dataUrl: string): Promise<HTMLImageElement> {
  const image = new Image()
  image.src = dataUrl
  if (typeof image.decode === 'function') {
    await image.decode()
  } else {
    await new Promise<void>((resolve, reject) => {
      image.onload = () => resolve()
      image.onerror = () => reject(new Error('could not load the screenshot'))
    })
  }
  return image
}

export function cropImageDataUrl(image: HTMLImageElement, crop: CropRect): string {
  const canvas = document.createElement('canvas')
  canvas.width = Math.max(1, crop.width)
  canvas.height = Math.max(1, crop.height)
  const context = canvas.getContext('2d')
  if (!context) return image.src
  context.drawImage(image, crop.x, crop.y, crop.width, crop.height, 0, 0, crop.width, crop.height)
  return canvas.toDataURL('image/jpeg', 0.86)
}
