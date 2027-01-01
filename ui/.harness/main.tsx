import { createRoot } from 'react-dom/client'
import '../src/styles.css'
import { MarkdownPreview } from '../src/components/MarkdownPreview'
import { applyTheme } from '../src/theme'
const root = createRoot(document.getElementById('root')!)
Object.assign(window, { show: (content: string) => root.render(<div className="markdown-preview-host"><MarkdownPreview content={content} /></div>), applyTheme })
