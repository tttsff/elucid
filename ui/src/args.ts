const SAFE_ARGUMENT = /^[A-Za-z0-9_@%+=:,./-]+$/

/**
 * Split the editable argument text into argv entries.
 *
 * This is a quoting convention for the UI, not a shell: whitespace separates
 * arguments, single/double quotes group characters, and a backslash escapes the
 * next character. Unfinished quotes are accepted so the editor does not rewrite
 * or discard what the user is still typing. The resulting strings are passed
 * directly to the process without shell interpolation.
 */
export function parseArgs(value: string): string[] {
  const args: string[] = []
  let token = ''
  let started = false
  let quote: "'" | '"' | null = null
  let escaped = false

  for (const character of value) {
    if (escaped) {
      token += character
      started = true
      escaped = false
      continue
    }
    if (quote === "'") {
      if (character === "'") {
        quote = null
      } else {
        token += character
        started = true
      }
      continue
    }
    if (quote === '"') {
      if (character === '"') {
        quote = null
      } else if (character === '\\') {
        escaped = true
        started = true
      } else {
        token += character
        started = true
      }
      continue
    }
    if (character === '\\') {
      escaped = true
      started = true
      continue
    }
    if (character === "'" || character === '"') {
      quote = character
      started = true
      continue
    }
    if (/\s/.test(character)) {
      if (started) {
        args.push(token)
        token = ''
        started = false
      }
      continue
    }
    token += character
    started = true
  }

  if (escaped) {
    token += '\\'
    started = true
  }
  if (started) args.push(token)
  return args
}

/** Format argv for the editable text so parseArgs(formatArgs(args)) equals args. */
export function formatArgs(args: string[]): string {
  return args
    .map((argument) =>
      SAFE_ARGUMENT.test(argument)
        ? argument
        : `'${argument.replaceAll("'", "'\\''")}'`,
    )
    .join(' ')
}
