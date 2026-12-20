/// <reference types="node" />
import { readFileSync } from 'node:fs'
import { describe, expect, it } from 'vitest'

const styles = readFileSync('src/styles.css', 'utf8')

describe('motion system', () => {
  it('defines shared motion timing and keyframes', () => {
    expect(styles).toContain('--motion-fast: 140ms')
    expect(styles).toContain('--motion-spring:')
    expect(styles).toContain('@keyframes motion-brand-pop')
    expect(styles).toContain('@keyframes motion-shimmer')
  })

  it('honours prefers-reduced-motion for the icon and panel motion', () => {
    expect(styles).toContain('@media (prefers-reduced-motion: reduce)')
    expect(styles).toContain('animation: none !important')
    expect(styles).toContain('transform: none !important')
  })
})
