import { invoke } from '@tauri-apps/api/core'
import type { StoryTestPreview, StoryTestPreviewRequest } from './types'

export function previewStoryTest(request: StoryTestPreviewRequest) {
  return invoke<StoryTestPreview>('preview_story_test', { request })
}

export function saveStoryTest(path: string, content: string) {
  return invoke<{ path: string; fileHash: string }>('save_story_test', {
    request: { path, content },
  })
}
