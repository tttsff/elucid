import { describe, expect, it } from 'vitest'
import { primaryCommand, primaryPort, selectLaunch } from './launch'
import { planFixture, runPlanViewFixture } from './test/fixtures'
import type { RunNode } from './types'

function runNode(id: string, overrides: Partial<RunNode> = {}): RunNode {
  return {
    id,
    label: id,
    kind: 'app',
    command: { program: 'npm', args: ['run', 'start'] },
    cwd: '.',
    env: {},
    ports: [{ name: 'http', preferred: 8787, env: 'PORT' }],
    readiness: [],
    dependsOn: [],
    ownership: 'engine_owned',
    evidence: [],
    ...overrides,
  }
}

describe('launch selection', () => {
  it('keeps the saved plan by default even when detection changed', () => {
    const saved = planFixture({ title: 'saved plan' })
    const detected = planFixture({ title: 'detected plan' })
    const choice = selectLaunch({
      view: runPlanViewFixture({
        saved,
        detected: { fingerprint: 'fp', candidates: [detected], warnings: [] },
        changed: true,
      }),
      mode: 'plan',
      preferDetected: false,
      program: '',
      args: '',
      port: '',
    })
    expect(choice.mode).toBe('plan')
    expect(choice.source).toBe('saved')
    expect(choice.plan?.title).toBe('saved plan')
    expect(choice.title).toBe('saved plan')
    expect(choice.changed).toBe(true)
    expect(choice.hasSaved).toBe(true)
    expect(choice.hasDetected).toBe(true)
    expect(choice.startEnabled).toBe(true)
    expect(choice.command).toBe('npm run start')
    expect(choice.port).toBe(8787)
  })

  it('selects the first detected candidate when there is no saved plan', () => {
    const first = planFixture({ title: 'first candidate' })
    const second = planFixture({ title: 'second candidate' })
    const choice = selectLaunch({
      view: runPlanViewFixture({
        saved: null,
        detected: { fingerprint: 'fp', candidates: [first, second], warnings: [] },
        changed: true,
      }),
      mode: 'plan',
      preferDetected: false,
      program: '',
      args: '',
      port: '',
    })
    expect(choice.source).toBe('detected')
    expect(choice.plan?.title).toBe('first candidate')
    expect(choice.changed).toBe(true)
    expect(choice.hasSaved).toBe(false)
    expect(choice.hasDetected).toBe(true)
    expect(choice.startEnabled).toBe(true)
  })

  it('prefers the detected candidate while a saved plan still exists', () => {
    const saved = planFixture({ title: 'saved plan' })
    const detected = planFixture({ title: 'detected plan' })
    const choice = selectLaunch({
      view: runPlanViewFixture({
        saved,
        detected: { fingerprint: 'fp', candidates: [detected], warnings: [] },
        changed: true,
      }),
      mode: 'plan',
      preferDetected: true,
      program: '',
      args: '',
      port: '',
    })
    expect(choice.source).toBe('detected')
    expect(choice.plan?.title).toBe('detected plan')
    expect(choice.hasSaved).toBe(true)
    expect(choice.hasDetected).toBe(true)
    expect(choice.changed).toBe(true)
    expect(choice.startEnabled).toBe(true)
  })

  it('falls back to the saved plan when preferDetected has no candidate', () => {
    const saved = planFixture({ title: 'saved plan' })
    const choice = selectLaunch({
      view: runPlanViewFixture({
        saved,
        detected: { fingerprint: 'fp', candidates: [], warnings: [] },
        changed: false,
      }),
      mode: 'plan',
      preferDetected: true,
      program: '',
      args: '',
      port: '',
    })
    expect(choice.source).toBe('saved')
    expect(choice.plan?.title).toBe('saved plan')
    expect(choice.hasDetected).toBe(false)
    expect(choice.startEnabled).toBe(true)
  })

  it('reports no source and disabled Start without a saved plan or candidate', () => {
    const choice = selectLaunch({
      view: runPlanViewFixture({
        saved: null,
        detected: { fingerprint: 'fp', candidates: [], warnings: [] },
      }),
      mode: 'plan',
      preferDetected: false,
      program: '',
      args: '',
      port: '',
    })
    expect(choice.source).toBeNull()
    expect(choice.plan).toBeNull()
    expect(choice.title).toBeNull()
    expect(choice.command).toBeNull()
    expect(choice.port).toBeNull()
    expect(choice.changed).toBe(false)
    expect(choice.hasSaved).toBe(false)
    expect(choice.hasDetected).toBe(false)
    expect(choice.startEnabled).toBe(false)

    const missingView = selectLaunch({
      view: null,
      mode: 'plan',
      preferDetected: false,
      program: '',
      args: '',
      port: '',
    })
    expect(missingView.source).toBeNull()
    expect(missingView.startEnabled).toBe(false)
  })

  it('formats the manual command and gates Start on program and port', () => {
    const valid = selectLaunch({
      view: runPlanViewFixture({ changed: true }),
      mode: 'manual',
      preferDetected: false,
      program: 'npm',
      args: 'run dev --port "8080 x"',
      port: '3000',
    })
    expect(valid.mode).toBe('manual')
    expect(valid.source).toBe('manual')
    expect(valid.plan).toBeNull()
    expect(valid.title).toBeNull()
    expect(valid.command).toBe(`npm run dev --port '8080 x'`)
    expect(valid.port).toBe(3000)
    expect(valid.changed).toBe(false)
    expect(valid.hasSaved).toBe(false)
    expect(valid.hasDetected).toBe(true)
    expect(valid.startEnabled).toBe(true)

    const emptyProgram = selectLaunch({
      view: null,
      mode: 'manual',
      preferDetected: false,
      program: '   ',
      args: '',
      port: '3000',
    })
    expect(emptyProgram.source).toBe('manual')
    expect(emptyProgram.startEnabled).toBe(false)

    for (const port of ['', '  ', 'abc', '80.5', '-1', '0', '65536', '8080x']) {
      const invalid = selectLaunch({
        view: null,
        mode: 'manual',
        preferDetected: false,
        program: 'npm',
        args: '',
        port,
      })
      expect(invalid.port).toBeNull()
      expect(invalid.startEnabled).toBe(false)
    }

    const boundary = selectLaunch({
      view: null,
      mode: 'manual',
      preferDetected: false,
      program: 'npm',
      args: '',
      port: '65535',
    })
    expect(boundary.port).toBe(65535)
    expect(boundary.startEnabled).toBe(true)
  })

  it('follows the preview node for the primary command and quotes arguments', () => {
    const plan = planFixture({
      preview: { nodeId: 'web', port: 'http', path: '/' },
      nodes: [
        runNode('app'),
        runNode('web', {
          command: { program: 'node server', args: ['--host', '0.0.0.0', '--note', 'hello world'] },
        }),
      ],
    })
    expect(primaryCommand(plan)).toBe(`'node server' --host 0.0.0.0 --note 'hello world'`)

    const noPreview = planFixture({
      preview: null,
      nodes: [
        runNode('app', { command: { program: 'npm', args: ['run', 'dev mode'] } }),
        runNode('web'),
      ],
    })
    expect(primaryCommand(noPreview)).toBe(`npm run 'dev mode'`)

    expect(primaryCommand(planFixture({ preview: null, nodes: [] }))).toBeNull()
  })

  it('returns the preview port and falls back to the first node port', () => {
    const plan = planFixture({
      preview: { nodeId: 'web', port: 'https', path: '/' },
      nodes: [
        runNode('app', { ports: [{ name: 'http', preferred: 8787, env: 'PORT' }] }),
        runNode('web', {
          ports: [
            { name: 'http', preferred: 8080, env: 'PORT' },
            { name: 'https', preferred: 8443, env: 'HTTPS_PORT' },
          ],
        }),
      ],
    })
    expect(primaryPort(plan)).toBe(8443)

    const noPreview = planFixture({
      preview: null,
      nodes: [
        runNode('app', { ports: [{ name: 'http', preferred: 8787, env: 'PORT' }] }),
        runNode('web', { ports: [{ name: 'https', preferred: 8443, env: 'HTTPS_PORT' }] }),
      ],
    })
    expect(primaryPort(noPreview)).toBe(8787)

    const unknownPortName = planFixture({
      preview: { nodeId: 'app', port: 'missing', path: '/' },
      nodes: [runNode('app')],
    })
    expect(primaryPort(unknownPortName)).toBe(8787)

    expect(primaryPort(planFixture({ preview: null, nodes: [] }))).toBeNull()
  })
})
