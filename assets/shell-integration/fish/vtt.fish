# Vertical Tab Terminal shell integration for fish.
# Loaded from vendor_conf.d because the terminal added this folder to
# XDG_DATA_DIRS; take it out again so child programs do not inherit it.
if set -q VTT_FISH_XDG_DIR
    set -l index (contains -i -- $VTT_FISH_XDG_DIR $XDG_DATA_DIRS)
    and set -e XDG_DATA_DIRS[$index]
    set -e VTT_FISH_XDG_DIR
end

status is-interactive; or exit 0

function __vtt_preexec --on-event fish_preexec
    printf '\e]133;C\a'
end

function __vtt_postexec --on-event fish_postexec
    printf '\e]133;D;%d\a' $status
end

function __vtt_prompt --on-event fish_prompt
    printf '\e]7;file://%s%s\a' (hostname) (string escape --style=url -- $PWD)
    printf '\e]133;A\a'
end
