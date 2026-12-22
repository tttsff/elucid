# Elucid Engine shell integration for zsh. precmd/preexec are chained onto
# any functions the user's rc files already defined, never replaced.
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
  for (( index = 1; index <= ${#value}; index++ )); do
    char=$value[$index,$index]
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
  printf '\033]7;file://%s%s\007' "${HOSTNAME}" \
    "$(__engine_si_uri_encode "$PWD")"
}

__engine_si_precmd() {
  local __engine_si_status=$?
  __engine_si_osc "133;D;$__engine_si_status"
  __engine_si_cwd
  __engine_si_osc '133;A'
  __engine_si_osc '133;B'
}

__engine_si_preexec() {
  __engine_si_osc '133;C'
}

if (( $+functions[precmd] )); then
  functions[__engine_si_user_precmd]=$functions[precmd]
  precmd() {
    __engine_si_precmd "$@"
    __engine_si_user_precmd "$@"
  }
else
  precmd() {
    __engine_si_precmd "$@"
  }
fi

if (( $+functions[preexec] )); then
  functions[__engine_si_user_preexec]=$functions[preexec]
  preexec() {
    __engine_si_preexec "$@"
    __engine_si_user_preexec "$@"
  }
else
  preexec() {
    __engine_si_preexec "$@"
  }
fi
