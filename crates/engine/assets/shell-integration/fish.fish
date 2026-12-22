# Elucid Engine shell integration for fish, appended via --init-command.
# Event handlers are additive, so the user's own fish_prompt function and
# its side effects keep running untouched.
if set -q __ENGINE_SI_LOADED
    return
end
set -g __ENGINE_SI_LOADED 1

# Percent-encode the characters that would otherwise end the OSC 7
# file:// path at a fragment or query boundary (or break escaping):
# space, '#', '?' and '%'. '%' must be escaped first.
function __engine_si_uri_encode
    string replace -a -- '%' '%25' -- $argv[1] |
        string replace -a -- ' ' '%20' |
        string replace -a -- '#' '%23' |
        string replace -a -- '?' '%3F'
end

function __engine_si_cwd
    printf '\033]7;file://%s%s\007' (hostname) \
        (__engine_si_uri_encode (pwd))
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
