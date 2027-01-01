# Elucid Engine shell integration for bash. App-managed asset: it never
# edits user rc files and only chains onto existing prompt hooks.
if [[ -n "${__ENGINE_SI_LOADED:-}" ]]; then
  return 0
fi
__ENGINE_SI_LOADED=1

__engine_si_osc() {
  printf '\033]%s\007' "$1"
}

# Percent-encode the characters that would otherwise end the OSC 7
# file:// path at a fragment or query boundary (or break escaping):
# space, '#', '?' and '%'.
__engine_si_uri_encode() {
  local value=$1 encoded= char index
  for (( index = 0; index < ${#value}; index++ )); do
    char=${value:index:1}
    case $char in
      ' ') encoded+='%20' ;;
      '#') encoded+='%23' ;;
      '?') encoded+='%3F' ;;
      '%') encoded+='%25' ;;
      *) encoded+=$char ;;
    esac
  done
  printf '%s' "$encoded"
}

__engine_si_cwd() {
  printf '\033]7;file://%s%s\007' "${HOSTNAME:-localhost}" \
    "$(__engine_si_uri_encode "$PWD")"
}

__engine_si_prompt() {
  local __engine_si_status=$?
  # Disarm the old-bash DEBUG fallback while the prompt hooks run.
  __engine_si_armed=0
  __engine_si_osc "133;D;$__engine_si_status"
  __engine_si_cwd
  __engine_si_osc '133;A'
}

# Chain instead of replacing: an existing PROMPT_COMMAND keeps running after
# the integration markers.
if [[ -n "${PROMPT_COMMAND:-}" ]]; then
  PROMPT_COMMAND="__engine_si_prompt;${PROMPT_COMMAND}"
else
  PROMPT_COMMAND='__engine_si_prompt'
fi

# PS0 runs after the prompt and right before the command executes, so it
# closes the prompt (B) and marks the command start (C). Bash older than 4.4
# (including macOS /bin/bash 3.2) has no PS0, so use a DEBUG trap instead.
if [[ ${BASH_VERSINFO[0]:-0} -gt 4 || ( ${BASH_VERSINFO[0]:-0} -eq 4 && ${BASH_VERSINFO[1]:-0} -ge 4 ) ]]; then
  PS0=$'\033]133;B\007\033]133;C\007'
else
  __engine_si_armed=0
  __engine_si_arm() {
    __engine_si_armed=1
  }
  __engine_si_debug() {
    [[ $__engine_si_armed == 1 ]] || return 0
    case $BASH_COMMAND in
      __engine_si_*) return 0 ;;
    esac
    __engine_si_armed=0
    __engine_si_osc '133;B'
    __engine_si_osc '133;C'
  }
  trap '__engine_si_debug' DEBUG
  PROMPT_COMMAND="${PROMPT_COMMAND};__engine_si_arm"
fi
