/// <reference types="node" />
import { readFileSync } from 'node:fs'
import { describe, expect, it } from 'vitest'

const styles = readFileSync('src/styles.css', 'utf8')

describe('workspace typography floor', () => {
  it('reserves uppercase for the terminal mode readout', () => {
    const uppercase = styles.match(/text-transform:\s*uppercase;/g)
    expect(uppercase).toHaveLength(1)
    expect(styles).toMatch(
      /\.terminal-view-status\s*\{[^}]*text-transform:\s*uppercase;/,
    )
  })

  it('keeps every explicit font size at or above the 11px label floor', () => {
    const sizes = [...styles.matchAll(/font-size:\s*(0\.\d+)rem/g)].map((match) =>
      Number(match[1]),
    )
    expect(sizes.length).toBeGreaterThan(0)
    expect(sizes.filter((size) => size < 0.6875)).toEqual([])
  })

  it('defines shared label sizes for workspace surfaces', () => {
    expect(styles).toContain('--type-label-size: 0.6875rem')
    expect(styles).toContain('--type-label-title-size: 0.75rem')
    expect(styles).toContain('/* Typography floor:')
    expect(styles).toMatch(
      /\.pane-kicker,[\s\S]*?font-size: var\(--type-label-size\)/,
    )
  })
})
