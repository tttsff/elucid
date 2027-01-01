import { beforeEach, describe, expect, it, vi } from 'vitest'
import { EditorWorkspaceService } from './editorWorkspace'
import { sha256Hex } from './io'

describe('EditorWorkspaceService', () => {
  beforeEach(() => window.localStorage.clear())

  it('opens once, versions transactions and resets on close', () => {
    const service = new EditorWorkspaceService()
    const document = service.openDocument({ path: 'src/a.ts' })
    expect(service.openDocument({ path: 'src/a.ts' }).handle).toBe(document.handle)
    service.updateContent(document.handle, 'a')
    service.updateContent(document.handle, 'ab')
    expect(service.getDocument(document.handle)?.version).toBe(3)
    expect(service.getDocument(document.handle)?.dirty).toBe(true)
    service.closeDocument(document.handle)
    expect(service.getDocument(document.handle)).toBeUndefined()
    expect(service.openDocument({ path: 'src/a.ts' }).version).toBe(1)
  })

  it('clamps reveal and preserves cursor state', () => {
    const service = new EditorWorkspaceService()
    const document = service.openDocument({ path: 'src/a.ts' })
    service.setSavedContent(document.handle, {
      content: 'a😀b\nsecond',
      fileHash: 'hash',
    })
    expect(service.reveal({ handle: document.handle, line: 99, column: 99 })).toEqual({
      line: 2,
      column: 7,
    })
    service.setCursor(document.handle, { line: 1, column: 3 })
    expect(service.getDocument(document.handle)?.cursor).toEqual({ line: 1, column: 3 })
  })

  it('serializes saves and releases only the owner token', async () => {
    const service = new EditorWorkspaceService()
    const document = service.openDocument({ path: 'src/a.ts' })
    await service.setSavedContent(document.handle, {
      content: 'a',
      fileHash: 'old',
    })
    service.updateContent(document.handle, 'ab')
    const result = await service.saveDocument(document.handle, async ({ content, expectedHash }) => {
      expect(content).toBe('ab')
      expect(expectedHash).toBe('old')
      return { fileHash: 'new' }
    })
    expect(result.fileHash).toBe('new')
    expect(service.getDocument(document.handle)?.dirty).toBe(false)
    expect(service.locks.reason(document.path)).toBeNull()
  })

  it('hashes saved disk content and guards overlapping saves', async () => {
    const service = new EditorWorkspaceService()
    const document = service.openDocument({ path: 'src/a.ts' })
    const emptyHash = await sha256Hex(new TextEncoder().encode(''))
    await service.setSavedContent(document.handle, { content: '', fileHash: emptyHash })
    await expect(service.savedContentHash(document.handle)).resolves.toBe(emptyHash)
    service.updateContent(document.handle, 'a')
    let release: (() => void) | undefined
    const writer = vi.fn(() => new Promise<{ fileHash: string }>((resolve) => {
      release = () => resolve({ fileHash: 'new' })
    }))
    const first = service.saveDocument(document.handle, writer)
    await expect(service.saveDocument(document.handle, writer)).rejects.toThrow(
      /already in flight/,
    )
    release?.()
    await first
    expect(service.locks.reason(document.path)).toBeNull()
  })

  it('keeps text entered during a save as unsaved with the new hash', async () => {
    const service = new EditorWorkspaceService()
    const document = service.openDocument({ path: 'src/a.ts' })
    await service.setSavedContent(document.handle, { content: 'a', fileHash: 'old' })
    service.updateContent(document.handle, 'ab')
    await service.saveDocument(document.handle, async () => {
      service.updateContent(document.handle, 'abc')
      return { fileHash: 'new' }
    })
    expect(service.getDocument(document.handle)).toMatchObject({
      content: 'abc',
      savedContent: 'ab',
      fileHash: 'new',
      dirty: true,
    })
  })

  it('keeps the handle and unsaved text across a rename', async () => {
    const service = new EditorWorkspaceService()
    const document = service.openDocument({ path: 'src/a.ts' })
    await service.setSavedContent(document.handle, { content: 'a', fileHash: 'hash' })
    service.updateContent(document.handle, 'ab')
    const events: string[] = []
    service.subscribe((event) => events.push(`${event.type}:${event.document.path}`))
    expect(service.renameDocument('src/a.ts', 'src/b.ts')).toBe(true)
    expect(events).toEqual(['close:src/a.ts', 'open:src/b.ts'])
    expect(service.getDocument('src/a.ts')).toBeUndefined()
    expect(service.getDocument('src/b.ts')).toMatchObject({
      handle: document.handle,
      content: 'ab',
      dirty: true,
    })
  })

  it('aborts a save when the document closes during the write', async () => {
    const service = new EditorWorkspaceService()
    const document = service.openDocument({ path: 'src/a.ts' })
    await service.setSavedContent(document.handle, { content: 'a', fileHash: 'old' })
    service.updateContent(document.handle, 'ab')
    await expect(
      service.saveDocument(document.handle, async () => {
        service.closeDocument(document.handle)
        return { fileHash: 'new' }
      }),
    ).rejects.toThrow(/closed during save/)
    expect(service.getDocument(document.handle)).toBeUndefined()
  })

  it('blocks close and reopen during an apply hold and releases all locks', async () => {
    const service = new EditorWorkspaceService()
    const first = service.openDocument({ path: 'src/a.ts' })
    const second = service.openDocument({ path: 'src/b.ts' })
    await service.setSavedContent(first.handle, { content: 'a', fileHash: 'a' })
    await service.setSavedContent(second.handle, { content: 'b', fileHash: 'b' })
    const hold = await service.acquireDocumentApplyHold(
      [first.handle, second.handle, 'src/new.ts'],
      { owner: 'phase5', reason: 'apply' },
    )

    expect(service.closeDocument(first.handle)).toBe(false)
    expect(() => service.openDocument({ path: 'src/new.ts' })).toThrow(/apply hold/)
    expect(service.isDocumentApplyHeld(second.handle)).toBe(true)
    expect(service.applyHoldReason(first.handle)).toBe('apply')
    const version = second.version
    service.updateContent(second.handle, 'changed')
    expect(second.version).toBe(version)

    service.locks.lose(first.path)
    expect(service.isDocumentApplyHeld(second.handle)).toBe(false)
    expect(service.locks.reason(second.path)).toBeNull()
    expect(service.releaseDocumentApplyHold(hold.token)).toBe(false)

    const secondHold = await service.acquireDocumentApplyHold(first.handle, {
      owner: 'phase5',
      reason: 'apply',
    })
    expect(service.releaseDocumentApplyHold(secondHold.token)).toBe(true)
    expect(service.locks.reason(first.path)).toBeNull()
    expect(service.closeDocument(first.handle)).toBe(true)
  })

  it('refuses a dirty document for an apply hold', async () => {
    const service = new EditorWorkspaceService()
    const document = service.openDocument({ path: 'src/a.ts' })
    await service.setSavedContent(document.handle, { content: 'a', fileHash: 'a' })
    service.updateContent(document.handle, 'ab')
    await expect(
      service.acquireDocumentApplyHold(document.handle, {
        owner: 'phase5',
        reason: 'apply',
      }),
    ).rejects.toThrow(/dirty document/)
  })


  it('preserves the raw saved disk hash across BOM and CRLF normalization', async () => {
    const service = new EditorWorkspaceService()
    const document = service.openDocument({ path: 'src/a.ts' })
    const raw = '\uFEFFa\r\nb'
    const normalized = 'a\nb'
    const rawHash = await sha256Hex(new TextEncoder().encode(raw))
    const normalizedHash = await sha256Hex(new TextEncoder().encode(normalized))
    expect(rawHash).not.toBe(normalizedHash)

    await service.setSavedContent(document.handle, {
      content: normalized,
      fileHash: rawHash,
      lineEnding: '\r\n',
    })
    await expect(service.savedContentHash(document.handle)).resolves.toBe(rawHash)
    expect(service.getDocument(document.handle)?.savedContent).toBe(normalized)
  })

})
