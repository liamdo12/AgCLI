# Vertical Tab Terminal shell integration for bash (best effort).
# bash was started with `--rcfile` pointing here, so it skipped ~/.bashrc and the
# login files. Read the user's own files first, then add the hooks.
# (`ENV` with `--posix` does not work: macOS's bash 3.2 ignores ENV.)

if [[ -n "$VTT_BASH_LOGIN" ]]; then
  unset VTT_BASH_LOGIN
  [[ -r /etc/profile ]] && source /etc/profile
  for _vtt_file in ~/.bash_profile ~/.bash_login ~/.profile; do
    if [[ -r "$_vtt_file" ]]; then
      source "$_vtt_file"
      break
    fi
  done
  unset _vtt_file
elif [[ -r ~/.bashrc ]]; then
  source ~/.bashrc
fi

if [[ $- == *i* ]] && [[ -z "$_vtt_loaded" ]]; then
  _vtt_loaded=1

  _vtt_urlencode() {
    local LC_ALL=C str="$1" out="" c i
    for (( i = 0; i < ${#str}; i++ )); do
      c="${str:i:1}"
      case "$c" in
        [a-zA-Z0-9/._~-]) out+="$c" ;;
        *) out+=$(printf '%%%02X' "'$c") ;;
      esac
    done
    printf '%s' "$out"
  }

  _vtt_save_status() { _vtt_ret=$?; }

  _vtt_precmd() {
    if [[ -n "$_vtt_running" ]]; then
      printf '\e]133;D;%d\a' "$_vtt_ret"
    fi
    _vtt_running=
    printf '\e]7;file://%s%s\a' "$HOSTNAME" "$(_vtt_urlencode "$PWD")"
    printf '\e]133;A\a'
    _vtt_at_prompt=1
  }

  # The DEBUG trap runs before every command; only the first one after a prompt
  # is the user's command.
  _vtt_preexec() {
    [[ -n "$COMP_LINE" ]] && return
    if [[ -n "$_vtt_at_prompt" ]]; then
      _vtt_at_prompt=
      _vtt_running=1
      printf '\e]133;C\a'
    fi
  }

  PROMPT_COMMAND="_vtt_save_status${PROMPT_COMMAND:+;$PROMPT_COMMAND};_vtt_precmd"
  trap '_vtt_preexec' DEBUG
fi
