# Elucid Engine shell integration for fish, appended via --init-command.
# Event handlers are additive, so the user's own fish_prompt function and
# its side effects keep running untouched.
if set -q __ENGINE_SI_LOADED
    return
end
set -g __ENGINE_SI_LOADED 1

function __engine_si_cwd
    printf '\033]7;file://%s%s\007' (hostname) (pwd)
end

function __engine_si_prompt --on-event fish_prompt
    set -l __engine_si_status $status
    printf '\033]133;D;%d\007' $__engine_si_status
    __engine_si_cwd
    printf '\033]133;A\007'
    printf '\033]133;B\007'
end

function __engine_si_preexec --on-event fish_preexec
    printf '\033]133;C\007'
end
