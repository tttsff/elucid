# Elucid Engine shell integration bootstrap for bash (`--rcfile`): it sources
# the user's normal interactive startup first, then the app-managed helper.
# The helper path is written literally into this file; the shell never
# interpolates it from user input.
if [[ -f "${HOME}/.bashrc" ]]; then
  source "${HOME}/.bashrc"
fi
source "__ENGINE_SI_HELPER_PATH__"
