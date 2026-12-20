import type { AppCommand } from './components/CommandPalette'

const CONTROL_SELECTOR = [
  'button',
  'a[href]',
  'input:not([type="hidden"])',
  'select',
  'textarea',
  'summary',
  '[contenteditable="true"]',
  '[contenteditable=""]',
  '[role="button"]',
  '[role="link"]',
  '[role="checkbox"]',
  '[role="radio"]',
  '[role="switch"]',
  '[role="tab"]',
  '[role="menuitem"]',
  '[role="menuitemcheckbox"]',
  '[role="menuitemradio"]',
  '[role="option"]',
  '[role="combobox"]',
  '[role="textbox"]',
  '[role="searchbox"]',
  '[role="spinbutton"]',
  '[role="slider"]',
].join(', ')

type ControlKind = {
  noun: string
  focusOnly: boolean
}

function collapse(text: string): string {
  return text.replace(/\s+/g, ' ').trim()
}

function truncate(text: string, max: number): string {
  if (text.length <= max) return text
  return `${text.slice(0, max - 1)}…`
}

function collectText(node: Node): string {
  if (node.nodeType === Node.TEXT_NODE) return node.textContent ?? ''
  if (!(node instanceof HTMLElement)) return ''
  if (node.hidden || node.getAttribute('aria-hidden') === 'true') return ''
  return Array.from(node.childNodes).map(collectText).join(' ')
}

function labelledByText(element: Element): string {
  const ids = element.getAttribute('aria-labelledby')
  if (!ids) return ''
  return collapse(
    ids
      .split(/\s+/)
      .map((id) => document.getElementById(id))
      .filter((node): node is HTMLElement => node instanceof HTMLElement)
      .map(collectText)
      .join(' '),
  )
}

function nativeLabelText(
  element: HTMLInputElement | HTMLSelectElement | HTMLTextAreaElement,
): string {
  const labels = element.labels
  if (!labels || labels.length === 0) return ''
  return collapse(Array.from(labels).map(collectText).join(' '))
}

function accessibleName(element: HTMLElement): string {
  const labelledBy = labelledByText(element)
  if (labelledBy) return labelledBy
  const ariaLabel = collapse(element.getAttribute('aria-label') ?? '')
  if (ariaLabel) return ariaLabel
  if (
    element instanceof HTMLInputElement ||
    element instanceof HTMLSelectElement ||
    element instanceof HTMLTextAreaElement
  ) {
    const native = nativeLabelText(element)
    if (native) return native
  }
  if (
    element instanceof HTMLInputElement &&
    ['button', 'submit', 'reset'].includes(element.type) &&
    element.value.trim()
  ) {
    return collapse(element.value)
  }
  const visible = collapse(collectText(element))
  if (visible) return visible
  const placeholder = collapse(element.getAttribute('placeholder') ?? '')
  if (placeholder) return placeholder
  const title = collapse(element.getAttribute('title') ?? '')
  if (title) return title
  const name = collapse(element.getAttribute('name') ?? '')
  if (name) return name
  return 'unlabelled control'
}

function kindFor(element: HTMLElement): ControlKind {
  if (element.tagName === 'SUMMARY') {
    return { noun: 'Disclosure', focusOnly: false }
  }
  const role = element.getAttribute('role')
  switch (role) {
    case 'checkbox':
    case 'radio':
    case 'switch':
      return { noun: 'Toggle', focusOnly: false }
    case 'tab':
      return { noun: 'Tab', focusOnly: false }
    case 'option':
      return { noun: 'Option', focusOnly: false }
    case 'menuitem':
    case 'menuitemcheckbox':
    case 'menuitemradio':
      return { noun: 'Menu item', focusOnly: false }
    case 'link':
      return { noun: 'Link', focusOnly: false }
    case 'combobox':
    case 'textbox':
    case 'searchbox':
    case 'spinbutton':
      return { noun: 'Field', focusOnly: true }
    case 'slider':
      return { noun: 'Slider', focusOnly: true }
    case 'button':
      return { noun: 'Button', focusOnly: false }
    default:
      break
  }
  if (element instanceof HTMLInputElement) {
    if (element.type === 'checkbox' || element.type === 'radio') {
      return { noun: 'Toggle', focusOnly: false }
    }
    if (['button', 'submit', 'reset', 'image'].includes(element.type)) {
      return { noun: 'Button', focusOnly: false }
    }
    if (element.type === 'file') {
      return { noun: 'File picker', focusOnly: false }
    }
    if (element.type === 'range') {
      return { noun: 'Slider', focusOnly: true }
    }
    return { noun: 'Field', focusOnly: true }
  }
  if (element instanceof HTMLSelectElement || element instanceof HTMLTextAreaElement) {
    return { noun: 'Field', focusOnly: true }
  }
  if (element instanceof HTMLAnchorElement) {
    return { noun: 'Link', focusOnly: false }
  }
  if (element.isContentEditable) {
    return { noun: 'Field', focusOnly: true }
  }
  if (element.tagName === 'BUTTON') {
    return { noun: 'Button', focusOnly: false }
  }
  return { noun: 'Control', focusOnly: false }
}

function visible(element: HTMLElement): boolean {
  if (element.matches(':disabled') || element.getAttribute('aria-disabled') === 'true') {
    return false
  }
  const closedDetails = element.closest('details:not([open])')
  if (closedDetails) {
    const summary = closedDetails.querySelector(':scope > summary')
    if (!summary || !summary.contains(element)) return false
  }
  for (
    let node: HTMLElement | null = element;
    node && node !== document.body;
    node = node.parentElement
  ) {
    if (node.hasAttribute('hidden')) return false
    if (node.getAttribute('aria-hidden') === 'true') return false
    if (node.hasAttribute('inert') || node.hasAttribute('data-base-ui-inert')) {
      return false
    }
    const style = window.getComputedStyle(node)
    if (style.display === 'none' || style.visibility === 'hidden') return false
  }
  return true
}

function dialogTitle(element: HTMLElement): string {
  const dialog = element.closest('[role="dialog"], [role="alertdialog"]')
  if (!dialog) return ''
  const labelled = labelledByText(dialog)
  if (labelled) return truncate(labelled, 90)
  const ariaLabel = collapse(dialog.getAttribute('aria-label') ?? '')
  if (ariaLabel) return truncate(ariaLabel, 90)
  const heading = dialog.querySelector('h1, h2, h3, h4, [role="heading"]')
  if (heading instanceof HTMLElement) {
    const text = collapse(collectText(heading))
    if (text) return truncate(text, 90)
  }
  return ''
}

function contextFor(element: HTMLElement, rawLabel: string): string | undefined {
  const item = element.closest('li, tr')
  if (item) {
    const text = collapse(collectText(item))
    const stripped = collapse(text.replace(rawLabel, ''))
    if (stripped) return truncate(stripped, 90)
  }
  const title = dialogTitle(element)
  if (title) return title
  const region = element.closest(
    'section[aria-label], aside[aria-label], nav[aria-label], [role="region"][aria-label]',
  )
  const regionLabel = collapse(region?.getAttribute('aria-label') ?? '')
  if (regionLabel) return truncate(regionLabel, 90)
  return undefined
}

function activate(element: HTMLElement, focusOnly: boolean): void {
  window.setTimeout(() => {
    if (!element.isConnected) return
    if (focusOnly) {
      element.focus()
    } else {
      element.click()
    }
  }, 0)
}

/**
 * Build palette commands for the controls currently on screen, including
 * controls inside an open dialog. This is the command-registry path for every
 * button, disclosure, field and option that a pointer can reach.
 */
export function collectScreenControls(): AppCommand[] {
  if (typeof document === 'undefined') return []
  const commands: AppCommand[] = []
  for (const candidate of document.querySelectorAll(CONTROL_SELECTOR)) {
    if (!(candidate instanceof HTMLElement)) continue
    if (candidate.closest('[role="dialog"][aria-label="Command palette"]')) continue
    if (!visible(candidate)) continue
    const rawLabel = accessibleName(candidate)
    const kind = kindFor(candidate)
    commands.push({
      id: `screen.${commands.length}`,
      label: `${kind.noun}: ${truncate(rawLabel, 100)}`,
      detail: contextFor(candidate, rawLabel),
      shortcut: '',
      run: () => activate(candidate, kind.focusOnly),
    })
  }
  return commands
}
