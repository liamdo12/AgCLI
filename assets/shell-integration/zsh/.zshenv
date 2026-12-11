# Vertical Tab Terminal: this file is only reached because the terminal pointed
# ZDOTDIR here. Put the user's ZDOTDIR back so zsh reads their own startup files,
# then load the shell integration for interactive shells. Nothing of the user's is
# edited.
if [[ -n "${VTT_ORIG_ZDOTDIR+x}" ]]; then
  export ZDOTDIR="$VTT_ORIG_ZDOTDIR"
else
  unset ZDOTDIR
fi
unset VTT_ORIG_ZDOTDIR

if [[ -r "${ZDOTDIR:-$HOME}/.zshenv" ]]; then
  source "${ZDOTDIR:-$HOME}/.zshenv"
fi

if [[ -o interactive && -r "$VTT_INTEGRATION_DIR/zsh/vtt.zsh" ]]; then
  source "$VTT_INTEGRATION_DIR/zsh/vtt.zsh"
fi
unset VTT_INTEGRATION_DIR
