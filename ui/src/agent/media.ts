import { ContextMenuRegistry, type WorkspaceContextMenuTarget } from '../workspace/contextMenu'

const IMAGE_EXTENSIONS = /\.(png|jpe?g|gif|webp|bmp|ico|tiff?)$/i

export const mediaContextMenu = new ContextMenuRegistry<WorkspaceContextMenuTarget>(
  (source) => source as WorkspaceContextMenuTarget,
)

mediaContextMenu.register({
  id: 'media.open-image',
  label: 'Open image',
  order: 50,
  available: (target) => IMAGE_EXTENSIONS.test(target.path),
  run: (target) => {
    window.dispatchEvent(new CustomEvent('elucid:open-image', { detail: { path: target.path } }))
  },
})
