import type { ContextExtensionModule } from '../contextExtensions'
import { AttachmentPicker } from '../../components/AttachmentPicker'
import { AgentAttachmentChips } from '../../components/AgentAttachmentChips'

const attachments: ContextExtensionModule = {
  id: 'attachments',
  renderControls: (props) => <AttachmentPicker {...props} />,
  renderChip: (props) => <AgentAttachmentChips {...props} />,
}

export default attachments
