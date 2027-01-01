import { readFileSync } from 'node:fs'
import { JSDOM } from 'jsdom'
import { afterEach, describe, expect, it } from 'vitest'

const recorderSource = readFileSync('../agents/browser/recorder.js', 'utf8')

type Locator = {
  by: string
  role?: string
  text?: string
  value?: string
  attribute?: string
  exact?: boolean
  count: number | null
  index: number
}

type RecorderEvent = {
  type: string
  label?: string
  trigger?: string
  attributes: Record<string, unknown> & {
    'ui.element'?: {
      tag: string
      type?: string
      control: string
      form?: number
      confidential?: boolean
      locators: Locator[]
    }
  }
}

let close: (() => void) | null = null
afterEach(() => close?.())

function record(html: string, url = 'http://localhost/') {
  const { window } = new JSDOM(html, {
    url,
    runScripts: 'outside-only',
    pretendToBeVisual: true,
  })
  const bodies: string[] = []
  Object.assign(window, {
    __ENGINE_RECORDER__: {
      token: 'test-token',
      events: '/_engine/events',
      values: false,
      config: '/_engine/config',
      adapters: [],
    },
    fetch: (_input: unknown, init?: { body?: unknown }) => {
      if (typeof init?.body === 'string') bodies.push(init.body)
      return Promise.resolve({ ok: true, json: async () => ({ valuesMode: false }) })
    },
  })
  window.eval(recorderSource)
  close = () => {
    window.dispatchEvent(new window.Event('pagehide'))
    window.close()
  }
  const find = (selector: string) => window.document.querySelector(selector) as HTMLInputElement
  return {
    bodies,
    fire(selector: string, type: string) {
      find(selector).dispatchEvent(
        type === 'click'
          ? new window.MouseEvent('click', { bubbles: true })
          : new window.Event(type, { bubbles: true }),
      )
    },
    find,
    press(selector: string, key: string) {
      find(selector).dispatchEvent(new window.KeyboardEvent('keydown', { key, bubbles: true }))
    },
    async events() {
      await new Promise((resolve) => setTimeout(resolve, 20))
      return bodies.map((body) => JSON.parse(body) as RecorderEvent)
    },
  }
}

async function clicked(html: string, selector: string) {
  const page = record(html)
  page.fire(selector, 'click')
  const started = (await page.events()).find((event) => event.type === 'action_started')
  return started?.attributes['ui.element']
}

describe('browser recorder element descriptors', () => {
  it('prefers a test id and still describes the role and name', async () => {
    const element = await clicked(
      '<button data-testid="save"><span>Save</span><div>changes</div></button>',
      'span',
    )
    expect(element?.locators.slice(0, 2)).toEqual([
      {
        by: 'testid',
        attribute: 'data-testid',
        value: 'save',
        count: 1,
        index: 0,
      },
      { by: 'role', role: 'button', text: 'Save changes', exact: false, count: 1, index: 0 },
    ])
  })

  it('asks for an exact name only when a longer name would also match', async () => {
    const element = await clicked('<button>Save all</button><button id="b">Save</button>', '#b')
    expect(element?.locators[0]).toMatchObject({ text: 'Save', exact: true, count: 1 })
  })

  it('records the position among identical controls and ignores hidden ones', async () => {
    const element = await clicked(
      `<div hidden><button>Remove</button></div>
       <li><button>Remove</button></li><li><button class="second">Remove</button></li>`,
      '.second',
    )
    expect(element?.locators[0]).toMatchObject({ by: 'role', count: 2, index: 1 })
    expect(element?.locators.at(-1)).toMatchObject({ by: 'css', count: 1 })
  })

  it('resolves menu items and tabs to the control, not the clicked child', async () => {
    const element = await clicked('<div role="tab"><i>Billing</i></div>', 'i')
    expect(element?.locators[0]).toMatchObject({ by: 'role', role: 'tab', text: 'Billing' })
  })

  it('skips generated ids', async () => {
    const element = await clicked('<div id="radix-12"><p id=":r1:">Open</p></div>', 'p')
    const css = element?.locators.filter((locator) => locator.by === 'css') ?? []
    expect(JSON.stringify(css)).not.toMatch(/radix|r1/)
    expect(element?.locators[0]).toMatchObject({ by: 'text', text: 'Open', count: 1 })
  })

  it('describes fields without ever recording what was typed or chosen', async () => {
    const page = record(
      `<form>
        <label>Name <input name="customer" placeholder="Full name"></label>
        <label>Plan <select id="plan"><option>Free</option><option>Gold</option></select></label>
      </form>`,
    )
    page.find('input').value = 'Zlatan-typed'
    page.fire('input', 'input')
    page.find('select').value = 'Gold'
    page.fire('select', 'change')
    const events = await page.events()
    const input = events.find((event) => event.attributes?.['engine.event'] === 'input')
    expect(input?.attributes['ui.element']).toMatchObject({
      tag: 'input',
      type: 'text',
      control: 'text',
      form: 1,
    })
    expect(input?.attributes['ui.element']?.locators.map(({ by }) => by)).toEqual([
      'role',
      'label',
      'placeholder',
      'css',
    ])
    const change = events.find((event) => event.attributes?.['engine.event'] === 'change')
    expect(change?.attributes['ui.element']).toMatchObject({ control: 'select', form: 1 })
    expect(JSON.stringify(change?.attributes['ui.element'])).not.toContain('Gold')
    expect(page.bodies.join('\n')).not.toContain('Zlatan-typed')
  })

  it('marks fields that hold confidential values', async () => {
    const page = record(
      '<input type="password" aria-label="Login"><input autocomplete="cc-number" aria-label="Card">',
    )
    page.fire('[type=password]', 'input')
    page.fire('[autocomplete]', 'input')
    const inputs = (await page.events()).filter(
      (event) => event.attributes?.['engine.event'] === 'input',
    )
    expect(inputs.map((event) => event.attributes['ui.element']?.confidential)).toEqual([
      true,
      true,
    ])
  })

  it('numbers steps in order and drops address fragments that are not routes', async () => {
    const page = record('<input aria-label="Name">', 'http://localhost/a?b=1#access_token=x')
    page.fire('input', 'input')
    page.fire('input', 'change')
    const attributes = (await page.events())
      .map((event) => event.attributes)
      .filter((entry) => entry?.['ui.sequence'] !== undefined)
    const order = attributes.map((entry) => Number(entry['ui.sequence']))
    expect(order.length).toBeGreaterThan(2)
    expect(order).toEqual([...order].sort((a, b) => a - b))
    expect(new Set(order).size).toBe(order.length)
    expect(attributes[0]['page.url']).toBe('http://localhost/a?b=1')
    expect(new Set(attributes.map((entry) => entry['page.id'])).size).toBe(1)
  })

  it('records Enter in a field outside a form', async () => {
    const page = record('<input aria-label="Search"><form><input name="q"></form>')
    page.press('[aria-label]', 'Enter')
    page.press('[name=q]', 'Enter')
    const enters = (await page.events()).filter(
      (event) => event.attributes?.['engine.event'] === 'enter',
    )
    expect(enters).toHaveLength(1)
  })

  it('leaves the existing label and trigger unchanged', async () => {
    const page = record('<button id="save" data-testid="t">Save</button>')
    page.fire('button', 'click')
    const started = (await page.events()).find((event) => event.type === 'action_started')
    expect(started).toMatchObject({ label: 'Click "Save"', trigger: 'button#save' })
  })
})
