import type { ProjectFileInfo } from './types'

export type FileTreeEntry = {
  name: string
  path: string
  kind: 'dir' | 'file'
  language: string | null
  children: FileTreeEntry[]
}

type MutableEntry = Omit<FileTreeEntry, 'children'> & {
  children: Map<string, MutableEntry>
}

export function isEditableProjectFile(file: ProjectFileInfo): boolean {
  return file.state === 'parsed' || file.state === 'indexed_text'
}

export function editableProjectFiles(files: ProjectFileInfo[]): ProjectFileInfo[] {
  return files.filter(isEditableProjectFile)
}

export function buildFileTree(
  files: ProjectFileInfo[],
  directories: string[] = [],
): FileTreeEntry[] {
  const roots = new Map<string, MutableEntry>()

  for (const directory of directories) {
    const segments = directory.split('/').filter(Boolean)
    if (segments.length === 0) continue
    let siblings = roots
    let path = ''
    segments.forEach((segment) => {
      path = path.length > 0 ? `${path}/${segment}` : segment
      let entry = siblings.get(segment)
      if (!entry) {
        entry = {
          name: segment,
          path,
          kind: 'dir',
          language: null,
          children: new Map(),
        }
        siblings.set(segment, entry)
      }
      siblings = entry.children
    })
  }

  for (const file of files) {
    const segments = file.relativePath.split('/').filter(Boolean)
    if (segments.length === 0) continue
    let siblings = roots
    let path = ''
    segments.forEach((segment, index) => {
      path = path.length > 0 ? `${path}/${segment}` : segment
      const last = index === segments.length - 1
      let entry = siblings.get(segment)
      if (!entry) {
        entry = {
          name: segment,
          path,
          kind: last ? 'file' : 'dir',
          language: last ? file.language : null,
          children: new Map(),
        }
        siblings.set(segment, entry)
      }
      if (last) {
        entry.kind = 'file'
        entry.language = file.language
      } else {
        siblings = entry.children
      }
    })
  }

  return convert(roots)
}

function convert(entries: Map<string, MutableEntry>): FileTreeEntry[] {
  return [...entries.values()]
    .sort((left, right) => {
      if (left.kind !== right.kind) return left.kind === 'dir' ? -1 : 1
      return left.name.localeCompare(right.name)
    })
    .map((entry) => ({
      name: entry.name,
      path: entry.path,
      kind: entry.kind,
      language: entry.language,
      children: convert(entry.children),
    }))
}

export function parentDirectories(path: string): string[] {
  const segments = path.split('/').filter(Boolean)
  const parents: string[] = []
  for (let index = 1; index < segments.length; index += 1) {
    parents.push(segments.slice(0, index).join('/'))
  }
  return parents
}
