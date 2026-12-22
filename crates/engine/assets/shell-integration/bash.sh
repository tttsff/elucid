# Elucid Engine shell integration for bash. App-managed asset: it never
# edits user rc files and only chains onto existing prompt hooks.
if [[ -n "${__ENGINE_SI_LOADED:-}" ]]; then
  return 0
fi
__ENGINE_SI_LOADED=1

__engine_si_osc() {
  printf '\033]%s\007' "$1"
}

__engine_si_cwd() {
  printf '\033]7;file://%s%s\007' "${HOSTNAME:-localhost}" "$PWD"
}

__engine_si_prompt() {
  local __engine_si_status=$?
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
# closes the prompt (B) and marks the command start (C).
PS0=$'\033]133;B\007\033]133;C\007'
