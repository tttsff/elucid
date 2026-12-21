import {
  closeTerminal,
  openTerminal,
  resizeTerminal,
  writeTerminal,
} from '../api'
import type {
  TerminalEvent,
  TerminalInfo,
  TerminalOpenRequest,
} from '../types'

/**
 * Transport seam for terminal PTYs. The workspace controller only talks to
 * this interface, so a later daemon/remote transport can replace the
 * Tauri adapter without touching tab or view code.
 */
export type TerminalClient = {
  open(
    request: TerminalOpenRequest,
    onEvent: (event: TerminalEvent) => void,
  ): Promise<TerminalInfo>
  write(terminalId: string, data: string): Promise<void>
  resize(terminalId: string, cols: number, rows: number): Promise<void>
  close(terminalId: string): Promise<void>
}

export const tauriTerminalClient: TerminalClient = {
  open: (request, onEvent) => openTerminal(request, onEvent),
  write: (terminalId, data) => writeTerminal(terminalId, data),
  resize: (terminalId, cols, rows) =>
    resizeTerminal(terminalId, cols, rows),
  close: (terminalId) => closeTerminal(terminalId),
}
