import type { DecorationLane } from '../workspace/decorationLanes'
import type { GitGutterView } from '../types'

export const gitLane: DecorationLane<GitGutterView> = {
  id: 'git',
  order: 30,
  getDecorations: (context) => context as GitGutterView[],
  onClick: (view) => {
    window.dispatchEvent(new CustomEvent('elucid:open-git-diff', { detail: { path: view.path } }))
  },
}
