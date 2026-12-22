# Elucid Engine shell integration bootstrap for zsh (.zshrc inside the
# managed ZDOTDIR): it sources the user's normal .zshrc first, then the
# app-managed helper. The helper path is written literally into this file;
# the shell never interpolates it from user input.
if [[ -f "${HOME}/.zshrc" ]]; then
  source "${HOME}/.zshrc"
fi
source "__ENGINE_SI_HELPER_PATH__"
