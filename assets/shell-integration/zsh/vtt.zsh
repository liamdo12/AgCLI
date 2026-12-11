# Vertical Tab Terminal shell integration for zsh.
# Reports prompts and commands with OSC 133 (A = prompt, C = command started,
# D;code = command finished) and the working directory with OSC 7.

[[ -o interactive ]] || return 0
(( ${+functions[_vtt_precmd]} )) && return 0

_vtt_urlencode() {
  emulate -L zsh
  local LC_ALL=C str=$1 out= c i
  for (( i = 1; i <= ${#str}; i++ )); do
    c=${str[i]}
    case $c in
      [a-zA-Z0-9/._~-]) out+=$c ;;
      *) out+=$(printf '%%%02X' "'$c") ;;
    esac
  done
  print -rn -- "$out"
}

_vtt_precmd() {
  local ret=$?
  if [[ -n $_vtt_running ]]; then
    printf '\e]133;D;%d\a' "$ret"
  fi
  _vtt_running=
  printf '\e]7;file://%s%s\a' "${HOST}" "$(_vtt_urlencode "$PWD")"
  printf '\e]133;A\a'
}

_vtt_preexec() {
  printf '\e]133;C\a'
  _vtt_running=1
}

autoload -Uz add-zsh-hook
add-zsh-hook precmd _vtt_precmd
add-zsh-hook preexec _vtt_preexec
