import { buildTestDecorations } from '../../components/testDecorations'
import type { DecorationLane } from '../../workspace/decorationLanes'
import type { TestEditorDecoration } from '../../components/testDecorations'

export type TestLaneContext = {
  catalog: Parameters<typeof buildTestDecorations>[0]['catalog']
  owners: Parameters<typeof buildTestDecorations>[0]['owners']
  file: string | null
  profilesByRoot: Parameters<typeof buildTestDecorations>[0]['profilesByRoot']
}

/** The landed 2B test decorations, owned by the extension lane registry. */
export const testDecorationLane: DecorationLane<TestEditorDecoration> = {
  id: 'tests',
  order: 20,
  getDecorations: (context) =>
    buildTestDecorations(context as TestLaneContext),
}
