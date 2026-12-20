/// <reference types="node" />
import { readFileSync } from 'node:fs'
import { describe, expect, it } from 'vitest'

const styles = readFileSync('src/styles.css', 'utf8')

function ruleBody(selector: string): string {
  const start = styles.indexOf(`${selector} {`)
  if (start < 0) throw new Error(`missing selector ${selector}`)
  const open = styles.indexOf('{', start)
  let depth = 0
  for (let index = open; index < styles.length; index += 1) {
    if (styles[index] === '{') depth += 1
    else if (styles[index] === '}') {
      depth -= 1
      if (depth === 0) return styles.slice(open + 1, index)
    }
  }
  throw new Error(`unterminated selector ${selector}`)
}

describe('theme tokens', () => {
  it('defines the editor panel and text tokens in every theme', () => {
    const required = [
      '--panel-raised',
      '--code-bg',
      '--hairline',
      '--ink-primary',
    ]
    for (const selector of [
      ':root',
      ':root[data-theme="light"]',
      ':root[data-theme="contrast"]',
    ]) {
      const body = ruleBody(selector)
      for (const token of required) {
        expect(body, `${selector} missing ${token}`).toContain(`${token}:`)
      }
    }
  })
})
