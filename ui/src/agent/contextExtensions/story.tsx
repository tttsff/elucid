import type { ContextExtensionModule } from '../contextExtensions'
import {
  AgentStoryChips,
  STORY_CONTEXT_SOURCE,
} from '../../components/AgentStoryContext'

const story: ContextExtensionModule = {
  id: STORY_CONTEXT_SOURCE,
  // Stories are added with "Send to agent" in the Story pane.
  renderControls: () => null,
  renderChip: (props) => <AgentStoryChips {...props} />,
}

export default story
