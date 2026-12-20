import { describe, expect, it } from 'vitest'
import { formatArgs, parseArgs } from './args'

describe('argument text', () => {
  it('splits unquoted arguments on whitespace', () => {
    expect(parseArgs('  run   start --port 8787  ')).toEqual([
      'run',
      'start',
      '--port',
      '8787',
    ])
    expect(parseArgs('')).toEqual([])
  })

  it('keeps quoted, escaped and empty arguments together', () => {
    expect(parseArgs(`run --message="hello world" 'two words' empty=''`)).toEqual([
      'run',
      '--message=hello world',
      'two words',
      'empty=',
    ])
    expect(parseArgs(`a\\ b "c\\"d" 'e\\f'`)).toEqual(['a b', 'c"d', 'e\\f'])
    expect(parseArgs('a "" b')).toEqual(['a', '', 'b'])
  })

  it('keeps unfinished quotes while the user is still typing', () => {
    expect(parseArgs('--message="hello')).toEqual(['--message=hello'])
    expect(parseArgs("'hello world")).toEqual(['hello world'])
  })

  it('formats and round-trips arbitrary argv values', () => {
    expect(formatArgs(['run', '--port=8787'])).toBe('run --port=8787')
    const args = [
      'run',
      '--message=hello world',
      "it's",
      '',
      'a\\b',
      'plain/path:1',
      'semi;colon',
      'say "hi"',
    ]
    expect(parseArgs(formatArgs(args))).toEqual(args)
  })
})
