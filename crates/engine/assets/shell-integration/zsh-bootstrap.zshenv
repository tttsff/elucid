# Elucid Engine shell integration bootstrap for zsh (.zshenv inside the
# managed ZDOTDIR): it sources the user's normal .zshenv first.
if [[ -f "${HOME}/.zshenv" ]]; then
  source "${HOME}/.zshenv"
fi
