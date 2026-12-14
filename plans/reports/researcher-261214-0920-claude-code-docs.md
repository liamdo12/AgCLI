# Claude Code docs: facts for a guest terminal integration

Date: 2026-12-14. Installed Claude Code: 2.1.345. The docs changelog's latest entry is **2.1.346 (December 11, 2026)** (https://code.claude.com/docs/en/changelog.md). Pages were fetched as raw markdown from `https://code.claude.com/docs/en/<page>.md`. Content was treated as data.

## Bottom line

8 of the 9 assumptions hold. One fails and three need correcting:
- **(8) fails as written.** A plugin can draw UI inside Claude Code, but only if it is a **mod** (JS/TS running inside Claude Code), not an ordinary plugin.
- **(3)** All 13 events exist. Two limits matter: **`SessionStart` cannot use `http` hooks** (it accepts only `command` and `mcp_tool`), and `Notification` fires late (about 6s or 60s).
- **(1)** Claude Code's docs give no wire format for OSC 7501. The byte format below comes from the external spec, and **which states and kinds Claude Code actually sends is not documented**.
- **(9)** Alt screen only applies when fullscreen is the active renderer. DEC 2026 is used by **both** renderers whenever the terminal answers the startup probe, so it is not a fullscreen-only feature.
- **No hook or status-line process can write to the tty.** Forwarders must use IPC, such as a socket or HTTP.

---

## 1. OSC 7501 Program Status Protocol

**What Claude Code documents** (https://code.claude.com/docs/en/terminal-config.md#see-session-status-in-your-terminal):
- If the terminal implements OSC 7501, it can show whether each interactive session is "working, waiting on you, or done". There is nothing to turn on.
- Requires v2.1.295+. Reporting while attached to a background session requires v2.1.326+.
- **Inside tmux, Claude Code queries tmux for support instead of your terminal, and `allow-passthrough` has no effect on this.**
- `CLAUDE_CODE_DISABLE_TERMINAL_TITLE=1` turns off both support detection and reporting (https://code.claude.com/docs/en/env-vars.md).
- In a terminal that reports support, Claude Code leaves out the status glyph it normally puts at the start of the tab title.
- Changelog:
  - 2.1.295: "Added Program Status Protocol (OSC 7501) support".
  - 2.1.326: background commands, monitors and MCP tasks are listed, and a session waiting on them shows as working instead of done.
  - 2.1.326: the folder-trust prompt now reports as waiting.
  - 2.1.333: moved "the terminal progress bar ... and the tab title's busy mark into built-in plugins you can turn off in `/plugin`". It is unclear whether OSC 7501 is affected.

**Wire format** comes from the external spec, Program Status Protocol rev 0.4, 2026-10-10 (https://superlogical.com/rex/docs/build/program-status). It is cross-checked against iTerm2 (https://iterm2.com/documentation-escape-codes.html, https://iterm2.com/documentation-session-status.html) and Otty (https://docs.otty.sh/vt/osc/osc-7501).

| Item | Value |
|---|---|
| Introducer | `ESC ]` = `0x1B 0x5D`, then the ASCII text `7501;` |
| Terminator (ST) | `ESC \` = `0x1B 0x5C`, or BEL = `0x07` |
| Report | `ESC ] 7501 ; key=value[:key=value]... ST`. Pairs are separated by `:` |
| Keys | Match `[a-z]+`, at most 16 bytes. Values match `[A-Za-z0-9_.,+/=-]*` |
| `state` (required) | `idle` \| `working` \| `done` \| `blocked` \| `error` \| `clear`. An unknown value means the whole report is ignored |
| `kind` | Only with `blocked`: `permission` \| `question` \| `auth` |
| `progress` | Integer 0-100. Only with `working` or `blocked`. Absent means indeterminate |
| `app` | `[A-Za-z0-9_.+-]{1,32}`. The spec uses `claude-code` as an example value |
| `id` | Slash path, at most 128 bytes total, 32 bytes per segment, 8 levels deep. Absent means the root record |
| `title` / `msg` | Base64 UTF-8. `title` is at most 256 bytes encoded (192 decoded). `msg` is at most 2732 bytes encoded (2048 decoded). Decoded text must contain no control characters |
| Sequence cap | 4096 bytes. A report that breaks any limit is discarded whole |
| Query | `ESC ] 7501 ; ? ST`. Reply: `ESC ] 7501 ; ? [: states=...] [: kinds=...] ST`. Send `CSI c` (DA1) right after the query; if the DA reply arrives first, the protocol is unsupported |
| Record semantics | Each report replaces its record in full. Terminals keep 64 to 256 records and evict the least recently updated |
| Lifetime | `working` and `blocked` are dropped on process exit or OSC 133;A. `done` and `error` persist until the terminal decides. Switching to or from the alt screen does not affect records. RIS clears everything; DECSTR does not |
| Display priority | Not defined by the spec. iTerm2 uses blocked > error > done > working > idle. Otty uses blocked > error > working > done > idle |

Example: `printf '\e]7501;state=working:progress=40\a'` (iTerm2).

## 2. Notification escape sequences (OSC 9 / 99 / 777 / BEL)

- A hook can return the JSON field **`terminalSequence`**, and Claude Code writes it to the terminal (https://code.claude.com/docs/en/hooks.md#emit-terminal-notifications).
  - Allowed: **OSC 0/1/2** (titles), **OSC 9** (iTerm2, ConEmu, Windows Terminal, WezTerm, including `9;4` progress), **OSC 99** (Kitty), **OSC 777** (urxvt, Ghostty, Warp), and bare BEL.
  - Sequences may end with BEL or ST.
  - Anything else (CSI, OSC 8, OSC 52, OSC 1337, palette sequences) causes the whole field to be ignored.
  - It is emitted only in interactive sessions with the UI open. It does not work from async hooks.
- OSC 777 byte example from the docs: `printf '\033]777;notify;%s;%s\007' "$title" "$body"`.
- OSC 9 (iTerm2 spec): `ESC ] 9 ; <message> ST`. Progress: `ESC ] 9 ; 4 ; <st> ; <pr> ST`, where st 0=clear, 1=normal (requires pr), 2=error, 3=indeterminate, 4=paused. `ESC ] 9 ; 4 ST` stops the bar (https://iterm2.com/documentation-escape-codes.html).
- Built-in notifications are controlled by the **`preferredNotifChannel`** setting (https://code.claude.com/docs/en/settings-reference.md#preferrednotifchannel):
  - Values: `auto` (default), `terminal_bell`, `iterm2`, `iterm2_with_bell`, `kitty`, `ghostty`, `notifications_disabled`.
  - `auto` sends a desktop notification when Claude Code detects iTerm2, Ghostty or Kitty, rings the bell in Terminal.app only when its audible bell is off, and does nothing elsewhere.
  - An **unknown terminal like ours gets nothing under `auto`**.
- tmux needs `set -g allow-passthrough on` (https://code.claude.com/docs/en/terminal-config.md#configure-tmux).

## 3. Hooks

Sources: https://code.claude.com/docs/en/hooks.md and https://code.claude.com/docs/en/hooks-guide.md.

**Where hooks are configured.** In `hooks` inside `~/.claude/settings.json`, `.claude/settings.json`, `.claude/settings.local.json`, managed settings, a plugin's `hooks/hooks.json`, skill frontmatter, or subagent frontmatter.
- Entries **merge** across levels. An identical handler defined in several settings files runs once.
- The file watcher picks up edits.
- `/hooks` opens a read-only browser of configured hooks.

**Shape:**
```json
{ "hooks": { "<Event>": [ { "matcher": "<regex|name|*>", "hooks": [ { "type": "command", "command": "...", "args": [], "timeout": 600 } ] } ] } }
```

**All events (36).**
- `SessionStart`, `Setup`, `InstructionsLoaded`
- `UserPromptSubmit`, `UserPromptExpansion`, `PreSkillShellCommand`, `MessageDisplay`
- `PreToolUse`, `PermissionRequest`, `PermissionDenied`, `PostToolUse`, `PostToolUseFailure`, `PostToolBatch`
- `Notification`, `SubagentStart`, `SubagentStop`, `TaskCreated`, `TaskCompleted`
- `Stop`, `StopFailure`, `Interrupt`, `TeammateIdle`
- `ConfigChange`, `CwdChanged`, `DirectoryAdded`, `FileChanged`, `WorktreeCreate`, `WorktreeRemove`
- `PreCompact`, `PostCompact`, `PreModelSwitch`, `PostModelSwitch`
- `Elicitation`, `ElicitationResult`, `SessionEnd`

**Handler types (5):** `command`, `http`, `mcp_tool`, `prompt`, `agent`. Agent hooks are marked experimental.

**Which types each event accepts** (https://code.claude.com/docs/en/hooks.md#prompt-based-hooks):
- **All five:** PermissionDenied, PostToolBatch, PostToolUse, PostToolUseFailure, PreToolUse, Stop, SubagentStop, TaskCompleted, TaskCreated, TeammateIdle, UserPromptExpansion, UserPromptSubmit.
- **PermissionRequest:** all but `agent`.
- **command, http and mcp_tool only:** ConfigChange, CwdChanged, DirectoryAdded, Elicitation, ElicitationResult, FileChanged, InstructionsLoaded, Interrupt, MessageDisplay, Notification, PostCompact, PostModelSwitch, PreCompact, PreModelSwitch, PreSkillShellCommand, SessionEnd, StopFailure, SubagentStart, WorktreeCreate, WorktreeRemove.
- **Setup:** `command` only.
- **SessionStart:** `command` and `mcp_tool` only, so **no http**.

**Common handler fields:**
- `type`
- `if`: a permission-rule filter, evaluated only on tool events
- `timeout`: seconds
- `statusMessage`: spinner text
- `once`: honored only in skill frontmatter

**Command hook fields:**
- `command`
- `args`: when present, exec form with no shell
- `async`, `asyncRewake`
- `shell`: `bash` or `powershell`
- `onFailure`: `continue` or `block`, v2.1.295+

**HTTP hook fields:**
- `url`, `headers`
- `allowedEnvVars`: required before `$VAR` in headers is interpolated
- `onFailure`
- The request is a POST with the event JSON as body and `Content-Type: application/json`.
- Managed or any settings can restrict hooks with `allowedHttpHookUrls` (wildcard patterns, arrays merge) and `httpHookAllowedEnvVars`.
- With the Bash sandbox on, add the URL's host to `sandbox.network.allowedDomains`.

**Common input fields:**
- `session_id`, `prompt_id`, `transcript_path`, `cwd`
- `scratchpad_dir` (v2.1.257+)
- `permission_mode`: `default|plan|acceptEdits|auto|dontAsk|bypassPermissions`
- `effort.level`, `hook_event_name`
- `agent_id` and `agent_type` inside subagents

Hook processes get `CLAUDECODE=1`, `CLAUDE_CODE_SESSION_ID`, `CLAUDE_PROJECT_DIR` and `CLAUDE_EFFORT` (https://code.claude.com/docs/en/env-vars.md).

**Matchers for the events we care about:**
- `SessionStart`: `startup|resume|clear|compact|fork`
- `PreCompact` and `PostCompact`: `manual|auto`
- `SessionEnd` reason: `clear|resume|logout|prompt_input_exit|other`
- `Notification` types:
  - `permission_prompt`: fires after about **6s** idle
  - `idle_prompt`: fires about **60s** after a response
  - `auth_success`, `auth_storage_failure`
  - `elicitation_dialog`, `elicitation_url_dialog`, `elicitation_complete`, `elicitation_response`
  - `agent_needs_input`, `agent_completed`
  - `quota_auto_resume_fired`, `quota_auto_resume_stale`, `quota_auto_resume_disabled`
  - `plugin_notification`
- For an immediate permission signal, use `PermissionRequest`.

**Timeout defaults** (https://code.claude.com/docs/en/hooks.md#timeouts):

| Case | Default |
|---|---|
| `command`, `http`, `mcp_tool` | 600 s |
| `prompt` | 30 s |
| `agent` | 60 s |
| UserPromptSubmit, Interrupt, PreModelSwitch, PostModelSwitch | 30 s |
| MessageDisplay | 10 s |
| SessionEnd | A shared **1.5 s** budget. It rises to the highest per-hook `timeout`, up to 60 s. Override with `CLAUDE_CODE_SESSIONEND_HOOKS_TIMEOUT_MS` |

- At timeout the hook is cancelled, its output is discarded, and it renders **no decision**. PreModelSwitch is the exception: a timeout blocks the switch.
- Async hooks have no timeout enforced.
- Matching hooks run **in parallel**.

**Exit codes.**
- `0`: success. A JSON object on stdout is applied; plain text is added as context only on UserPromptSubmit, UserPromptExpansion, SessionStart and PostModelSwitch.
- `2`: blocking error on events that can block. stderr becomes the reason.
- Anything else: **non-blocking error, and the action proceeds**.

**"No decision" = exit 0 with no stdout**, or an HTTP **2xx with an empty body**. Staying silent never approves a call.

**Failure and unreachable behavior** (https://code.claude.com/docs/en/hooks.md#http-response-handling):
- For HTTP hooks, a connection failure, a non-2xx status, or a 2xx with a non-JSON body are all **non-blocking errors**, and the action continues unless `onFailure: "block"` is set.
- What the user sees:
  - On PreToolUse, a `<Event>:<Tool> hook failed` notice appears in the transcript with the stderr under it.
  - **"On some events, such as `Notification`, you see no notice when a command hook fails"** (https://code.claude.com/docs/en/hooks-guide.md).
  - On SessionStart, SubagentStart, SessionEnd, CwdChanged, FileChanged, PostCompact and PostModelSwitch, exit 2 "shows stderr to user only".
  - Failures are always visible in the debug log at `~/.claude/debug/<session-id>.txt` (written with `--debug`).
- `onFailure` has no effect on Stop, SubagentStop, TaskCompleted, TeammateIdle or async hooks.

**Async hooks.**
- `"async": true` works on command hooks only. It cannot block.
- Its `additionalContext` and `systemMessage` are delivered on the next turn and are not shown to the user.
- Completion notices appear only in verbose mode.
- **Recommended mode for observe-only hooks.**

**No tty.** "command hooks run in their own session without a controlling terminal ... can't open `/dev/tty`". Use `terminalSequence` or IPC instead.

**Workspace trust.** Interactive sessions hold back hooks from **every** settings file, user file included, until the workspace trust dialog is accepted (https://code.claude.com/docs/en/hooks.md#workspace-trust).

**Turning hooks off.** `disableAllHooks: true` takes the value left after precedence is applied. It cannot disable managed hooks. It also stops user mods and a custom status line.

**ConfigChange fires when our app edits settings.json.**
- Matcher sources: `user_settings`, `project_settings`, `local_settings`, `policy_settings`, `skills`.
- A hook that exits 2 there **blocks the reload**, except for `policy_settings`.

**Output cap.** `additionalContext`, `systemMessage` and stdout are each capped at 10,000 chars.

**JSON universal fields:** `continue`, `stopReason`, `suppressOutput` (no effect), `systemMessage`, `terminalSequence`.

## 4. Status line

Source: https://code.claude.com/docs/en/statusline.md.

**Config:**
```json
{ "statusLine": { "type": "command", "command": "~/.claude/statusline.sh", "padding": 0, "refreshInterval": 5, "hideVimModeIndicator": false } }
```
- `refreshInterval` is in seconds, minimum 1.
- Any settings scope can set it.
- Under `allowManagedHooksOnly`, or `disableAllHooks` set outside managed settings, only a managed `statusLine` runs (https://code.claude.com/docs/en/settings-reference.md#statusline).

**When it runs.**
- At session start and resume.
- On each new assistant message, when `/compact` finishes, on a permission-mode change, on a vim toggle, and when `command` changes (that one runs immediately).
- On each `refreshInterval` tick.
- When a rate-limit window reaches its `resets_at`, and when the prompt cache's `expires_at` arrives.
- **Debounced 300 ms.** If a new update fires while the script is running, **the in-flight script is cancelled**.
- **No documented hard timeout.** A slow script just blocks updates.

**Output rules.**
- Output is shown only after **exit 0**. A non-zero exit or empty output leaves the line **blank**, with no error shown.
- stderr is logged only with `--debug`.
- Multi-line output, ANSI colors and OSC 8 links are allowed.
- `COLUMNS` and `LINES` are provided. Leave 4 columns of margin.
- The script is not connected to the terminal.
- It runs only after workspace trust is accepted.
- It hides during permission prompts and help.

**Stdin JSON fields** (verbatim names):
- **Identity:**
  - `session_id`, `session_name` (optional), `prompt_id` (optional)
  - `transcript_path`, `version`, `cwd`
- **Model and workspace:**
  - `model.id`, `model.display_name`
  - `workspace.current_dir`, `workspace.project_dir`, `workspace.added_dirs[]`
  - `workspace.git_worktree` (optional)
  - `workspace.repo.{host,owner,name}` (optional)
- **Cost:**
  - `cost.total_cost_usd`: estimated client-side, resets on `/clear`
  - `cost.total_duration_ms`, `cost.total_api_duration_ms`
  - `cost.total_lines_added`, `cost.total_lines_removed`
- **Context window:**
  - `context_window.total_input_tokens`, `context_window.total_output_tokens`
  - `context_window.context_window_size`
  - `context_window.used_percentage`, `context_window.remaining_percentage`: may be null early. Since v2.1.336 the percentage is measured against the **auto-compact window**, not the full window.
  - `context_window.current_usage.{input_tokens,output_tokens,cache_creation_input_tokens,cache_read_input_tokens}`: may be null
  - `exceeds_200k_tokens`
- **Rate limits** (optional; claude.ai Pro/Max/Ultra or gateway, and only after the first API response; each window may be absent):
  - `rate_limits.five_hour.{used_percentage,resets_at}`
  - `rate_limits.seven_day.{used_percentage,resets_at}`: `resets_at` is epoch seconds
  - `rate_limits.spend_limit.{used_percentage,resets_at,used_usd,limit_usd,period}`
- **Prompt cache** (optional):
  - `prompt_cache.{warm,caching_observed,ttl,expires_at,requests,misses,expected_rebuilds,hit_ratio,cache_write_tokens,miss_recache_tokens,last_miss_at,last_miss_cause,miss_causes,recache_tokens_if_cold}`
- **Other:**
  - `fast_mode`, `effort.level` (optional), `thinking.enabled`
  - `output_style.name`, `vim.mode` (optional), `agent.name` (optional)
  - `pr.{number,url,review_state,kind}` (optional)
  - `worktree.{name,path,branch,original_cwd,original_branch}` (optional)

## 5. Settings: files, precedence, interface keys

Sources: https://code.claude.com/docs/en/settings.md, https://code.claude.com/docs/en/managed-settings.md, https://code.claude.com/docs/en/settings-reference.md.

**Files.**
- User: `~/.claude/settings.json`.
- Shared project: `.claude/settings.json`.
- Project local: `.claude/settings.local.json`.
- Managed:
  - macOS file: `/Library/Application Support/ClaudeCode/managed-settings.json` plus `managed-settings.d/*.json`.
  - macOS MDM: the `com.anthropic.claudecode` preferences domain.
  - Server-managed settings.
- Claude Code also writes `~/.claude.json` for itself: account, MCP, per-project trust and "global config" keys. **Some keys are honored only there**, for example `copyFullResponse` and `copyOnSelect`.

**Precedence, highest first:** managed > command line (`--settings`) > project local > shared project > user.
- **List keys merge** across files, with exceptions: `fallbackModel`, `modelPicker`, `availableModels`.
- Environment variables are not a level in this stack; they are decided per key.
- A few security keys keep the stricter value from a lower level.
- Inside managed settings, the order is remote > MDM/plist > file. By default the first source that has a policy wins.

**Live reload.** Settings files are watched and most keys apply without a restart. `model` and `effortLevel` are read only at start. A file created mid-session loads if its folder already existed (https://code.claude.com/docs/en/settings.md#when-edits-take-effect).

**`CLAUDE_CONFIG_DIR`** overrides `~/.claude`: settings, history, plugins (https://code.claude.com/docs/en/env-vars.md).
- It can be set in the shell, user settings or managed settings, as an absolute path.
- It is ignored in project and local `env`.
- Our app must resolve every path, themes and keybindings included, against it.

**Interface keys** (all scope "Any file" unless noted):
- **`spinnerVerbs`**: `{ "mode": "append" | "replace", "verbs": [string] }`. `replace` with an empty array keeps the built-in verbs.
- **`spinnerTipsEnabled`**: boolean, default `true`.
- **`spinnerTipsOverride`**: `{ tips: [string | {id,text,cooldownSessions,priority}], tipsFile, label, excludeDefault }`.
  - Project and local files may only supply plain-string tips.
  - Up to 200 tips.
- **`maxProseWidth`**: integer columns, minimum 40, v2.1.282+. Default unset.
- **`theme`**: `auto|dark|light|dark-daltonized|light-daltonized|dark-ansi|light-ansi|custom:<slug>|custom:<plugin>:<slug>`. Default `dark`.
- **`tui`**: `"default" | "fullscreen"`. When unset, Claude Code picks automatically.
- **`outputStyle`**: a style name, case-sensitive in settings.
- **`preferredNotifChannel`**: see section 2.
- **`autoScrollEnabled`**: boolean, default `true`, fullscreen only.
- **`wheelScrollAccelerationEnabled`**: boolean, default `true`, v2.1.174+.
- **`copyOnSelect`**: global config, lives in `~/.claude.json`.
- **`editorMode`**: `"vim"` or normal.

## 6. Custom themes

Source: https://code.claude.com/docs/en/terminal-config.md#create-a-custom-theme.

**Location and selection.**
- Each theme is a file at `~/.claude/themes/<slug>.json`. The slug is the filename without `.json`.
- Selecting one stores **`"theme": "custom:<slug>"`**.
- Plugins ship themes as `themes/<slug>.json`, selected as `custom:<plugin>:<slug>`. Plugin themes are read-only, so editing one saves a copy to the user's themes directory (https://code.claude.com/docs/en/plugins/components.md).

**Schema:** all three fields are optional.
```json
{ "name": "Display label (default: slug)", "base": "dark|light|dark-daltonized|light-daltonized|dark-ansi|light-ansi (default dark)", "overrides": { "<token>": "<color>" } }
```
- Colors may be `#rrggbb`, `#rgb`, `rgb(r,g,b)`, `ansi256(n)` or `ansi:<name>`, for example `ansi:cyanBright`.
- Unknown tokens and invalid values are silently ignored.

**Tokens:**
- **Text:** `claude`, `text`, `inverseText`, `inactive`, `subtle`, `suggestion`, `permission`, `remember`.
- **Status:** `success`, `error`, `warning`, `merged`.
- **Input and modes:** `promptBorder`, `planMode`, `autoAccept`, `bashBorder`, `ide`, `fastMode`, `effortUltra`.
- **Diff:** `diffAdded`, `diffRemoved`, `diffAddedDimmed`, `diffRemovedDimmed`, `diffAddedWord`, `diffRemovedWord`.
- **Backgrounds:** `userMessageBackground`, `userMessageBackgroundHover`, `bashMessageBackgroundColor`, `memoryBackgroundColor`, `selectionBg`, `composerSidebarBackground`. The hover, selection and sidebar tokens are used only in fullscreen.
- **Usage meter and labels:** `rate_limit_fill`, `rate_limit_empty`, `briefLabelYou`, `briefLabelClaude`.
- **Shimmer pairs:** `claudeShimmer`, `warningShimmer`, `permissionShimmer`, `promptBorderShimmer`, `inactiveShimmer`, `fastModeShimmer`.
- **Subagent colors:** `<color>_FOR_SUBAGENTS_ONLY` for red, blue, green, yellow, purple, orange, pink, cyan.
- **Rainbow:** `rainbow_<color>` and `rainbow_<color>_shimmer` for red, orange, yellow, green, blue, indigo, violet.
- The `/theme` editor shows a few more onboarding tokens that this list leaves out.

**Live reload.** Claude Code watches `~/.claude/themes/` and reloads on add or change. **If the folder did not exist at startup, the user must restart once.**

## 7. Keybindings

Source: https://code.claude.com/docs/en/keybindings.md.

**File and reload.**
- `~/.claude/keybindings.json`. `/keybindings` creates or opens it.
- **"Changes ... are automatically detected and applied without restarting."**

**Schema:**
```json
{ "$schema": "https://www.schemastore.org/claude-code-keybindings.json", "$docs": "https://code.claude.com/docs/en/keybindings",
  "bindings": [ { "context": "Chat", "bindings": { "ctrl+e": "chat:externalEditor", "ctrl+s": null } } ] }
```
- `null` unbinds a key.
- Actions use the form `namespace:action`. `command:<name>` runs a slash command.

**Contexts:** Global, Chat, Autocomplete, Settings, Confirmation, Tabs, PermissionPrompt, Help, Transcript, HistorySearch, Task, ThemePicker, Attachments, Footer, MessageSelector, DiffDialog, DiffPanel, ModelPicker, EffortSlider, Select, Plugin, AbovePrompt, AbovePromptInput, AbovePromptSelect, Pane, PaneField, Agents, Scroll.

**Key syntax.**
- Modifiers:
  - `ctrl`/`control`
  - `shift`
  - `alt`/`opt`/`option`/`meta`
  - `cmd`/`command`/`super`/`win`: **detected only when the terminal reports Super**, via the kitty keyboard protocol or modifyOtherKeys
- Chords are space-separated, with 3 s between keys.
- Special keys: `escape`, `enter`, `tab`, `space`, the arrows, `pageup`/`pagedown`, `home`/`end`, `backspace`/`delete`, `wheelup`/`wheeldown`.
- Key names are case-insensitive. Write `shift+k` for Shift and a letter.

**Reserved (cannot be rebound):** Ctrl+C, Ctrl+D, Ctrl+M (= Enter), Ctrl+[ (= Esc), Ctrl+I (= Tab), Ctrl+H (backspace byte), Caps Lock.

**Validation.** Problems produce warnings in the debug log only, with no UI error. Covered cases: invalid JSON, a bad modifier (the binding is ignored), a space next to `+`, an unknown context, an unknown action (skipped, default kept), reserved-key conflicts, and duplicates.

**Shift+Enter** works with no setup in Ghostty, Kitty, iTerm2, WezTerm, Warp and Windows Terminal 1.25+. In any terminal using the kitty keyboard protocol it works from v2.1.269. Otherwise use Ctrl+J or `\` then Enter (https://code.claude.com/docs/en/terminal-config.md).

## 8. Output styles

Source: https://code.claude.com/docs/en/output-styles.md.

**Built-in styles:** `default`, `Proactive`, `Concise`, `Explanatory`, `Learning`.

**Choosing a style.**
- `/output-style` and `/config` save the choice to **`.claude/settings.local.json`**.
- Setting `outputStyle` in `~/.claude/settings.json` makes it the default everywhere.
- A setting change applies from the next message, since v2.1.251.

**Custom styles.**
- A custom style is a Markdown file with YAML frontmatter. The file name is the style name.
- Locations:
  - `~/.claude/output-styles/`
  - `.claude/output-styles/`, nested up to the repo root; the closest one wins
  - The managed settings directory's `.claude/output-styles`
  - A plugin's `output-styles/`, shown as `<plugin>:<name>`
- Frontmatter fields: `name`, `description`, `keep-coding-instructions` (default false), and `force-for-plugin` (plugins only).
- A bad YAML block still loads the style under its file name.
- **Style files are read at startup.** A new or edited file needs a restart.

## 9. Fullscreen renderer, synchronized output, mouse

Sources: https://code.claude.com/docs/en/fullscreen.md, https://code.claude.com/docs/en/env-vars.md.

**What fullscreen is.**
- It draws on the **alternate screen buffer** and renders only visible messages.
- It is a research preview.
- Switch with `/tui fullscreen|default`. The choice is stored in `tui`.

**Which renderer you start in** (first match wins):
1. `CLAUDE_CODE_DISABLE_ALTERNATE_SCREEN=1` or `CLAUDE_CODE_NO_FLICKER=0`: classic.
2. `CLAUDE_CODE_NO_FLICKER=1`: fullscreen.
3. A previous failed fullscreen start on this machine: classic.
4. tmux -CC, or SSH to a Windows host: classic.
5. A saved `tui` setting: whatever it names.
6. Feature-flag cases. Users who first ran Claude Code on or after 2026-05-06 default to fullscreen.
7. Otherwise: classic.

Background sessions attached through agent view or `claude attach` always use fullscreen. Screen-reader mode always uses classic.

**Synchronized output (DEC 2026).**
- "Claude Code probes the terminal for synchronized-output support at startup and uses it when the terminal reports it."
- `CLAUDE_CODE_FORCE_SYNC_OUTPUT=1` forces "DEC private mode 2026" **without changing the renderer**. It has no effect under tmux.
- The docs do not name the probe sequence. Standard DEC 2026 bytes, per the spec the docs link to (https://gist.github.com/christianparpart/d8a62cc1ab659194337d73e399004036):
  - BSU = `ESC [ ? 2026 h`
  - ESU = `ESC [ ? 2026 l`
  - Query = DECRQM `ESC [ ? 2026 $ p`
  - Reply = `ESC [ ? 2026 ; Ps $ y`, where Ps is 1 or 2 if supported
- **Our terminal must answer DECRQM 2026, or Claude Code will not use it.**

**Mouse.**
- Fullscreen captures mouse events: click, drag-select, wheel, Cmd-click on links.
- Env vars:
  - `CLAUDE_CODE_DISABLE_MOUSE=1`: no mouse capture at all
  - `CLAUDE_CODE_DISABLE_MOUSE_CLICKS=1`: wheel only, v2.1.195+
  - `CLAUDE_CODE_SCROLL_SPEED`: up to 20, fractions allowed. `/scroll-speed` persists it to `~/.claude/settings.json`.
- Native selection modifier: Option in iTerm2, Fn in Terminal.app, Shift in most others.
- Copy uses `pbcopy` locally, OSC 52 over SSH, and the tmux buffer inside tmux.
- `Cmd+c` copies on kitty-protocol terminals.

**Other env vars:**
- `CLAUDE_CODE_ALT_SCREEN_FULL_REPAINT=1`: repaint every cell on every frame.
- `FORCE_HYPERLINK=1`: force OSC 8 links.
- `CLAUDE_CODE_ACCESSIBILITY=1`.

**Other terminal signals.** Claude Code emits OSC 133 shell-integration markers at turn boundaries (https://code.claude.com/docs/en/accessibility.md).

## 10. Sessions and transcripts

Source: https://code.claude.com/docs/en/sessions.md.

- Transcript path: `~/.claude/projects/<project>/<session-id>.jsonl`.
  - `<project>` is the cwd with non-alphanumeric characters replaced by `-`.
  - Names longer than 200 chars are truncated and get a hash appended.
  - Overridable with `CLAUDE_CONFIG_DIR` or `CLAUDE_CODE_PROJECT_DIR_NAME`.
- **The entry format is internal and changes between versions.** Use `transcript_path` from hooks or the status line, `/export`, or `claude -p --output-format json` instead.
- The transcript is written asynchronously and can lag. Use `last_assistant_message` on Stop and SubagentStop instead.
- Retention: `cleanupPeriodDays`, default 30.
- `/clear` creates a new `session_id`. `CLAUDE_CODE_SESSION_ID` is updated on `/clear`.

## 11. Plugins and mods (UI inside Claude Code)

Sources: https://code.claude.com/docs/en/plugins/mods/overview.md, https://code.claude.com/docs/en/plugins/mods/interface.md, https://code.claude.com/docs/en/plugins/mods/reference.md.

**What a mod is.**
- A **mod** is a plugin whose `hooks/hooks.json` lists `"modules": ["./register.js"]`.
- The module exports `register(on, options)` and can be written in JS or TS.
- It runs **inside** Claude Code, unsandboxed, with the user's permissions.

**What a mod can do.**
- **Draw an interface:** a `Pane` (sidebar in fullscreen, or a framed region above the prompt), the `AbovePrompt` band, toasts, transcript rows (`Placed`), a status line, buttons and text fields.
- **Redraw Claude Code's own parts:** `Spinner`, `ToolUse`, `UserMessage` and others.
- **Render-site availability:**
  - `BesidePrompt` and `Underlay` appear in fullscreen only, v2.1.331+.
  - `Backdrop` is drawn on Desktop and mobile only.

**Versions and switches.**
- Mods are available from v2.1.287 in the CLI and are on by default.
- They are turned off by `--safe-mode`, `disableAllHooks`, or admin policy.
- Orgs may load a built-in guard, `cc-plugin-sec-default`, which restricts user-installed mods.

**API.** Type declarations: https://github.com/anthropics/claude-code/blob/main/mods/types/claude-code.d.ts.

**Install.** `claude plugin install <name>@<marketplace>`, then run `/reload-plugins` in an open session.

---

## Differences vs our assumptions

| # | Assumption | Verdict | Detail and source |
|---|---|---|---|
| 1 | OSC 7501 exists and reports working/waiting/done | **TRUE, with caveats** | Documented since v2.1.295 (terminal-config.md). The docs give no wire format and do not say which `state` and `kind` values Claude Code sends. "Waiting" presumably maps to `blocked`, but that is unconfirmed. Inside tmux, Claude Code queries tmux, not us. `CLAUDE_CODE_DISABLE_TERMINAL_TITLE=1` disables it. Detection depends on our reply to `OSC 7501;?`. Spec: rev 0.4, superlogical.com. |
| 2 | HTTP hooks exist | **TRUE** | `type: "http"`: POST with JSON body, 600 s default timeout, failures are non-blocking (hooks.md#http-hook-fields). **Not allowed on `SessionStart` or `Setup`.** Can be restricted by `allowedHttpHookUrls`. |
| 3 | The 13 listed events exist | **TRUE, with two limits** | All 13 exist (hooks.md). `SessionStart` accepts only command and mcp_tool, so session start needs a command hook (curl or a socket). `Notification` `permission_prompt` fires only after about 6 s idle and `idle_prompt` about 60 s after a response; use `PermissionRequest` and `Stop` for timely state. Also useful: `StopFailure`, `Interrupt`, `PostToolBatch`, `PermissionDenied`, `CwdChanged`, `PostModelSwitch`, `ConfigChange`. |
| 4 | Status line JSON has session_id, transcript_path, model, context usage, cost, 5h/7d limits | **TRUE** | statusline.md#available-data. `rate_limits` appears only for claude.ai subscribers or a gateway, after the first API response. Each window may be absent and is dropped after `resets_at`. Since v2.1.336, `used_percentage` is measured against the **auto-compact window**. The cost figure is a client-side estimate. |
| 5 | spinnerVerbs, spinnerTipsEnabled, maxProseWidth exist | **TRUE** | settings-reference.md. `spinnerVerbs` is the object `{mode, verbs}`, not an array. `maxProseWidth` needs v2.1.282+ and a minimum of 40. `spinnerTipsOverride` also exists. |
| 6 | Custom themes at `~/.claude/themes/<name>.json` | **TRUE** | Fields `name`, `base`, `overrides`; selected as `custom:<slug>` (terminal-config.md). Watched live, except that a missing folder at startup needs one restart. The path moves with `CLAUDE_CONFIG_DIR`. |
| 7 | `~/.claude/keybindings.json` exists and reloads live | **TRUE** | keybindings.md: "applied without restarting". Errors show only in the debug log. The `cmd` modifier needs kitty protocol or modifyOtherKeys from our terminal. |
| 8 | A plugin/mod can render UI inside Claude Code | **PARTLY. Only mods can** | Ordinary plugins (skills, hooks, MCP, themes, output styles) cannot draw UI. Mods can draw panes, the band above the prompt, toasts and a status line, and can restyle built-in parts. Mods are unsandboxed in-process code, v2.1.287+, and may be blocked by org policy or the security guard. |
| 9 | DEC 2026 synchronized output and the alternate screen in fullscreen mode | **TRUE, but imprecise** | The alt screen is used only by the fullscreen renderer. Fullscreen is the default for many users but not all: classic is chosen by the env vars, a failed start, or tmux -CC. **DEC 2026 is used in both renderers** when the terminal answers the startup probe; `CLAUDE_CODE_FORCE_SYNC_OUTPUT=1` forces it, and it has no effect under tmux (fullscreen.md, env-vars.md). |

**Other findings that affect the design:**
- Hooks and status-line scripts get **no tty**. Forwarders must use IPC (unix socket or HTTP), never `/dev/tty`.
- Workspace trust gates **all** settings-file hooks and the status line, including user-level ones, in interactive sessions.
- Editing settings.json fires `ConfigChange`, and a user's hook can **block the reload**. Our undo or preview should verify that a change took effect, for example with a probe or `/status`.
- `/output-style` writes **project-local** settings, not user settings. Output-style files are read only at startup.
- `copyOnSelect` and `copyFullResponse` live in `~/.claude.json`, not in settings.json.
- Under `preferredNotifChannel: auto`, an unknown terminal gets **no** notification. Our app should either rely on OSC 7501 or Notification hooks, or set the channel explicitly.

## Unresolved questions

1. Exactly which OSC 7501 fields Claude Code sends: does "waiting" mean `blocked` plus a `kind`, does it send `progress`, `app=claude-code`, `id`, `msg`, and does it send `idle` on interrupt? To check, capture the pty output of v2.1.345 in a terminal that replies to `OSC 7501;?`.
2. Whether turning off the 2.1.333 "tab title busy mark" built-in plugin also turns off OSC 7501 reports.
3. The exact synchronized-output probe Claude Code sends (DECRQM 2026 is assumed), and whether it also checks `TERM_PROGRAM`. The changelog mentions name-based assumptions for GNOME Terminal and Konsole.
4. Whether a status-line script has any hard timeout. Only cancel-on-new-update is documented.
5. The full list of keybinding actions per context. Only partly extracted here; see keybindings.md sections 92-517.

Status: DONE_WITH_CONCERNS
Summary: Every requested topic is covered with field names, paths, env vars and byte formats, cited to the official docs; the OSC 7501 and DEC 2026 bytes come from external specs (superlogical, iTerm2, Otty, the DEC 2026 gist). Of the 9 assumptions, 7 hold, 1 holds in part (#8: mods only) and 1 holds but is imprecise (#9: DEC 2026 is used outside fullscreen too). #1 and #3 carry the caveats listed in the table.
Concerns: Claude Code's docs don't say which OSC 7501 states and kinds it sends, which needs an empirical pty capture. SessionStart cannot use http hooks. Hooks and status lines have no tty.
