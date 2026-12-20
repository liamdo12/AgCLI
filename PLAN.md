# Vertical Tab Terminal — Plan

Status: M0–M7 done. **§11 (Settings + Claude Code + Tab bar + Performance) planned 2026-12-14, approved 2026-12-14; P0 pushed; P1 pushed; P2 pushed; P3 pushed; P4 pushed; P5 pushed; P6 done and committed locally, waiting for the in-app benchmark and your OK to push. Start with §12 (handoff).** Plan approved 2026-12-11.
Research date: 2026-12-11. All APIs below were checked against real sources:
GPUI at tag `v0.3.0`, Zed `main` @ `1e20d4d9` (`crates/terminal`,
`crates/terminal_view`), and the `alacritty_terminal` 0.26.0 crate source.

---

## 1. Facts found during research (they drive the decisions)

| Fact | Evidence | Consequence |
|---|---|---|
| GPUI now lives in its own official repo `zed-industries/gpui`; `gpui` **0.3.0** and `gpui_platform` **0.3.0** were published to crates.io on 2026-12-09 (tag `v0.3.0` = commit `531fd5df2f7fb9c6f8406f885c5254dfa5755ba9`). Zed pins `72729192`, an ancestor of that tag. | `Cargo.toml` of both repos, crates.io API | Use the official crates.io release, pinned with `=0.3.0`, and record the tag commit in README. No fork, no git dependency. |
| The app starts with `gpui_platform::application()`, and on macOS it needs the `font-kit` feature. The `[patch.crates-io]` entries GPUI recommends apply only to Linux and Windows. | GPUI README @ v0.3.0 | No patches are needed on macOS. Copy them in later when Linux or Windows is added. |
| GPUI's `rust-toolchain.toml` is `1.100.0`, and it "tracks latest stable". | repo root | Pin `rust-toolchain.toml` to `1.100.0`. |
| `TitlebarOptions { appears_transparent, traffic_light_position }`, `WindowControlArea::Drag`, `titlebar_double_click()` | `platform.rs`, `window.rs` | We get a transparent title bar with native traffic lights and our own drag region without any AppKit code. |
| `EntityInputHandler` (`replace_and_mark_text_in_range`, `marked_text_range`, `bounds_for_range`, …) and `window.handle_input(...)` | `input.rs`, `examples/input.rs` | IME preedit works through GPUI's own NSTextInputClient bridge. |
| `cx.show_system_notification(SystemNotification{..})`, `cx.reduce_motion()`, `cx.set_menus`, `cx.prompt_for_paths`, `text_system().add_fonts`, `cx.on_window_should_close`, `cx.on_app_quit` | `app.rs`, `examples/system_notifications.rs`, `examples/set_menus.rs` | Notifications, Reduce Motion, menus, the folder picker and embedded fonts are all built in. |
| GPUI has **no** API for Dock bounce (`requestUserAttention`) or Secure Keyboard Entry. | grep, none found | We add a small `macos` module using `objc2-app-kit` 0.3.2 (the version GPUI itself uses) and Carbon's `EnableSecureEventInput` through FFI. |
| `alacritty_terminal` 0.26 does **not** handle OSC 7 (cwd) or OSC 133 (prompt marks). Its `EventLoop` reads the PTY and feeds the parser internally. | `src/term/mod.rs` has no handler | We run **our own PTY reader loop** that scans for OSC 7/133 and then feeds the same bytes to `alacritty_terminal`'s `Processor`. |
| Zed batches PTY events: it handles the first event immediately, then drains for up to 4 ms or 100 events, and coalesces `Wakeup`. Rendering shapes each run of same-style cells with `shape_line(..., force_width = cell_width)` and merges background rectangles. | `terminal.rs:1414`, `terminal_element.rs` | The same pattern is proven in production. We write our own version and do not copy Zed's code (it is GPL). |
| Zed reads the foreground process with `libc::tcgetpgrp(pty_fd)`. | `pty_info.rs:37` | Confirms the approach for status detection. |
| Machine: Apple Silicon, macOS 26.5.1, **full Xcode 26.3** (Metal compiler OK), **Rust not installed**. | `xcodebuild -version`, `which cargo` | Step 0 installs rustup (see Q1). |

---

## 2. Decisions (options → choice → why)

### D1. PTY: `alacritty_terminal::tty` vs `portable-pty`
- **A. `alacritty_terminal::tty`**: already a dependency, uses the same `WindowSize` type as the grid, handles ConPTY on Windows, and is maintained together with the parser. Its API is shaped around alacritty's `EventLoop`, but `Pty::file()` can be `try_clone`d for our own reader and writer threads.
- **B. `portable-pty` 0.9**: tidier reader/writer/child split and a `process_group_leader()` helper. It adds a dependency, was last released in Feb 2025, and needs size conversion code.
- **Choice: A.** It is one less moving part. The PTY sits behind a small internal `Pty` trait in `term`, so we can switch to B if the M0 spike finds a problem.

### D2. Grid rendering in GPUI
- **A. Custom `Element` that shapes each run of same-style cells** with `shape_line(force_width = cell_width)`, merges background rectangles per row, and paints the cursor, selection and IME preedit as overlays. GPUI's line-layout cache reuses rows that did not change between frames.
- **B. One `div`/`StyledText` per row**: easiest, but it pays layout costs for 4 panels × ~60 rows every frame and makes cell-precise mouse hit-testing hard.
- **C. Paint glyph by glyph** with cached glyph ids: fastest in theory, but we would handle font fallback, emoji and wide characters by hand.
- **Choice: A.** Wide characters (CJK, emoji) start a new run placed at their column, so `force_width` never squeezes them. Box-drawing and block characters are drawn as rectangles to avoid gaps between lines.
- **Keeping 4 panels fast:** only on-screen tabs build an element. We lock the `Term` once per paint and copy only the visible rows into a plain snapshot, then release the lock before shaping. Repainting happens only when that tab's dirty flag is set.

### D3. Threading: PTY → UI
- **A. One reader thread per tab** doing a blocking `read` (64 KiB buffer) → OSC scan → `processor.advance(&mut term, bytes)` while holding the `Term` `FairMutex` → set `dirty: AtomicBool`. Only the first transition from clean to dirty sends a wakeup over a `futures::channel::mpsc`. A **writer thread** per tab drains an input channel, so large pastes never block the UI. A GPUI task per tab receives wakeups and handles them like Zed does: the first one immediately, then a drain window of up to 4 ms or 100 events, ending in a single `cx.notify()`.
- **B. Use alacritty's `EventLoop` as-is**: not possible because it would swallow OSC 7/133 (see §1).
- **C. One shared polling thread for all PTYs** using `polling`: fewer threads, but more complex code for no gain at fewer than about 50 tabs.
- **Choice: A.** At most one notify per frame per tab, so output can't cause redraw storms. Synchronized updates (DEC 2026) are respected by calling `Processor::sync_timeout` in the reader loop.

### D4. Hidden tabs keep running without being painted
- Each tab's state (`Term`, PTY, threads, status) is a GPUI `Entity<TerminalSession>` owned by the workspace and keyed by `TabId`. A `TerminalView` exists only for tabs in `layout.shown`.
- Hidden tabs keep parsing output, so scrollback stays current. Their wakeups update status (Bell, exit) but nothing is painted. When a hidden tab is shown again it gets a fresh view over the same entity, which keeps the same scrollback, and is resized to its panel once.
- Hiding a tab never drops the entity. Only Close does that, and dropping it kills the child process.

### D5. State: `model` reducers vs GPUI entities
- **A. Pure reducer:** `fn apply(&mut Session, Command) -> Result<Vec<Effect>, ModelError>`. Effects such as `SpawnTab{id,cwd}`, `KillTab(id)`, `Relayout`, `Persist` and `FocusTerminal(id)` are run by the GPUI `Workspace` entity. Views only read `&Session`.
- **B. Each Group and Tab as its own GPUI entity**: idiomatic GPUI, but the invariants end up spread across views and can't be unit-tested without a window.
- **Choice: A.** It matches the spec's rule that layout and group logic lives in `model`, and every invariant can be property-tested.

### D6. Foreground process and status on macOS
- Running: `tcgetpgrp(master_fd) != shell_pid`, with the process name from `libproc::proc_pid::name(pgid)`. This is checked after each output batch and on a 1 s timer, which is one cheap syscall per tab. When shell integration is active, OSC 133 `C` (command started) and `D;code` (command finished) are the main signals and `tcgetpgrp` is the fallback.
- cwd: OSC 7 first. The fallback is `proc_pidinfo(PROC_PIDVNODEPATHINFO)` on the shell pid via `libproc` (to be confirmed in the M0 spike).
- Status rules are a **pure state machine** in `term::status` (`fn on(StatusInput) -> TabStatus`) with unit tests. The exact Done/Idle meaning waits on **Q2**.

### D7. zsh shell integration without touching dotfiles
- **Choice: the `ZDOTDIR` trampoline** (the same technique Ghostty, kitty and WezTerm use). At launch we write the embedded scripts to `~/Library/Application Support/VerticalTabTerminal/shell-integration/`. The shell is spawned with `ZDOTDIR` pointing at the zsh folder and the user's original value saved in `VTT_ORIG_ZDOTDIR`. Our `.zshenv` restores `ZDOTDIR` immediately and sources the user's `.zshenv`. Because `ZDOTDIR` is restored, zsh then reads the user's `.zprofile`, `.zshrc` and `.zlogin` as normal. If the shell is interactive, it also loads `vtt.zsh`, which adds `precmd`/`preexec` hooks that emit OSC 133 A/B/C/D and OSC 7.
- bash: a login bash reads `~/.bash_profile`, so `--rcfile` does not work. We use the `ENV` + `--posix` trick and restore afterwards. This is best effort and marked as such.
- fish: prepend our folder to `XDG_DATA_DIRS` so fish picks up `vendor_conf.d/vtt.fish`.
- Setting `"shell_integration": false` turns all of this off.

### D8. Session persistence and crash safety
- `session.json` carries `"version": 1`. Writes are debounced by 500 ms after each change and also happen on quit. Each write goes to a temp file in the same folder, is `fsync`ed, then `rename`d, and the folder is `fsync`ed. The previous file is kept as `session.json.bak`.
- On load: if parsing fails, we try `.bak`, then fall back to defaults. The bad file is renamed `session.corrupt-<unix-ts>.json` and a warning is logged. Data is checked with the `model` invariants (`Session::validate()`) and repaired: missing focus, more than 4 shown tabs, groups that aren't contiguous.
- Scrollback content is **not** persisted (privacy and size). Each restored tab starts a new shell in its saved cwd, or in `$HOME` if that folder no longer exists.
- A panic hook logs through `tracing` to `~/Library/Logs/VerticalTabTerminal/`.

### D9. macOS bundling, signing and universal binary
- `scripts/bundle-macos.sh`: `rustup target add` both targets → `cargo build --release` for each → `lipo -create` → `.app` layout with `Info.plist` (`CFBundleIdentifier`, `NSHighResolutionCapable`, `LSMinimumSystemVersion=13.0`, `CFBundleIconFile`) and a placeholder `.icns` built with `iconutil` from a generated PNG set.
- Signing: ad-hoc (`codesign -s -`) by default so system notifications work locally. If `VTT_SIGN_IDENTITY` is set, sign with Hardened Runtime and `--timestamp`. If `VTT_NOTARY_PROFILE` is set (a `notarytool store-credentials` keychain profile), run `xcrun notarytool submit --wait` and then `xcrun stapler staple`.
- GPUI compiles Metal shaders at build time with `xcrun metal`, which needs **full Xcode**. This is documented in README. The `runtime_shaders` feature is a fallback for machines that only have the Command Line Tools.
- Minimum OS: the Rust targets support macOS 13 (`MACOSX_DEPLOYMENT_TARGET=13.0` is set in the script and `.cargo/config.toml`). GPUI's own minimum will be checked in M0 (risk R6).

### D10. Keymap, settings and hot reload
- `assets/keymap.json` is embedded and parsed into `gpui::KeyBinding`s. An optional user `keymap.json` in Application Support overrides it. Menu items use the same `Action` types, so the menu shows the right shortcuts automatically.
- `settings.json` is watched with `notify` 9 (on the folder, so editors that save atomically are handled), debounced by 200 ms. Bad JSON keeps the last good settings and shows a warning in the status bar.

---

## 3. Risks, unknowns and de-risking (M0 spikes run first)

| # | Risk | Spike / mitigation |
|---|---|---|
| R1 | GPUI is pre-1.0 and its API changes | Pin `=0.3.0` exactly and commit `Cargo.lock`. Upgrade only deliberately, as its own commit. |
| R2 | IME preedit (Vietnamese Telex, Japanese) in a custom element | **Spike S2**: minimal `EntityInputHandler` over a fake grid. Check marked text, the candidate window position (`bounds_for_range` returns the cursor cell) and committing. |
| R3 | Retina and font metrics: cell width from `em_advance`, 13 px font with 20 px line height, baseline, snapping | **Spike S1**: paint a 200×60 grid in 4 panels at 1× and 2×, check box-drawing has no gaps, measure frame time while running `yes`. |
| R4 | PATH when launched from Finder | A login shell (`-l`) builds PATH itself. **Spike S4**: a minimal `.app` launched with `open` runs `echo $PATH` and we compare it with Terminal.app. |
| R5 | Our own reader loop vs alacritty internals (sync updates, child exit reaping) | **Spike S3**: spawn a login zsh with `tty::new`, read, scan OSC, advance the processor; on EOF reap with `waitpid`. Run `vim`, `htop`, the truecolor test, then `exit 3` and check we read code 3. |
| R6 | Does GPUI 0.3.0 run on macOS 13? | Check `LSMinimumSystemVersion` and the Metal feature set used by `gpui_platform_macos`. If it requires a newer OS, tell you before continuing. |
| R7 | System notifications need a bundled, signed app | In `cargo run` dev builds, fall back to Dock bounce only and log once. Test notifications from the `.app`. |
| R8 | Clipboard and bracketed paste, Option-as-Meta per side | GPUI `Keystroke` carries modifiers but may not tell left Option from right. Check in S2. If it can't, ship both/none first and add left/right through an `NSEvent` monitor. |
| R9 | Secure Keyboard Entry | `EnableSecureEventInput`/`DisableSecureEventInput` through Carbon FFI. Always pair them, and disable on quit. |
| R10 | Copying Zed code (GPL) | We only learn the patterns from it. All code is written fresh. |

### M0 spike results (2026-12-11)

| Spike | Result | What changed in the plan |
|---|---|---|
| **R6** macOS 13 | **Pass** (static check). GPUI compiles shaders with `-mmacosx-version-min=12.0` and gates newer AppKit features behind runtime OS checks. | None. |
| **S3** PTY reader loop | **Pass** on the real login zsh (with the user's oh-my-zsh): OSC 133 `A`/`C`/`D;code` for every command, `false` gives `D;1`, OSC 7 follows `cd`, BEL arrives, truecolor cell parsed, `tcgetpgrp` flags only real commands (`sleep 1`) as running, `exit 3` reaped as 3, reader sees EOF after exit. | **D3:** alacritty's `tty::new` puts the master fd in `O_NONBLOCK` mode for its own poll loop. Our blocking reader/writer threads must clear `O_NONBLOCK` right after spawning. **D6:** OSC 7 can arrive twice per prompt (user frameworks emit it too), so cwd updates are de-duplicated. |
| **S1** grid paint (debug + release) | **Pass.** 4 panels of 92×21 cells, every row reshaped every frame with 12 colour runs per row: release build runs at the display's full 120 Hz. Panels cost about 0.13 ms each; a fixed cost of about 3 ms per frame lands on whichever panel paints first (not tied to focus or content). Total about 3.3 ms of the 8.3 ms budget. | **D2:** compute font metrics (`resolve_font`, `advance`) once per font change, not in every paint, which is the likely source of the fixed cost. |
| **S4** Finder PATH | **Pass.** From launchd's bare `PATH=/usr/bin:/bin:/usr/sbin:/sbin`, the login shell rebuilds the same 24 PATH entries as from a full environment. | None. The real `.app`-from-Finder check stays in M7. |
| **S2** IME + keys | **Moved into the M1 hand test** (Telex, Japanese, box-drawing gaps, Retina, traffic lights). | **R8 confirmed:** GPUI `Modifiers` has one `alt` flag, no left/right split. Plain Option-as-Meta uses `Keystroke.key` (base key) vs `key_char` (composed char). Left/right sides need an `NSEvent` flags-changed monitor reading the device-dependent masks, in `app/macos.rs`. |
| **Toolchain** | Xcode 26 no longer bundles the Metal compiler: `xcrun metal` fails with "missing Metal Toolchain". | **D9 / README:** install it with `xcodebuild -downloadComponent MetalToolchain`. Until then, dev builds use GPUI's `runtime_shaders` feature; release bundles must use precompiled shaders. |

GPUI 0.3.0 API notes from the spikes: `FocusHandle::focus(window, cx)` takes both arguments; custom elements get `IntoElement` through a blanket impl (do not implement it); `cx.open_window` returns a task (`.detach_and_log_err(cx)`).

Spikes live in `spikes/` (excluded from the workspace). Their results are added to this file, then the spikes are deleted at the end of M1.

---

## 4. Architecture

```
Cargo.toml                (workspace, resolver 2, edition 2024)
rust-toolchain.toml       (1.100.0 + clippy, rustfmt)
.cargo/config.toml        (MACOSX_DEPLOYMENT_TARGET=13.0)
crates/
  model/   pure Rust, no GPUI
    ids.rs        TabId, GroupId (u64 newtypes, serde)
    group.rs      Group, GroupColor (8)
    tab.rs        Tab, TabStatus
    layout.rs     Layout, SplitRatios, LayoutKind{One,Two,Three,Four}, fn panel_rects(area, &Layout) -> Vec<(TabId, Rect)>
    session.rs    Session, Session::validate/repair, Session::default()
    command.rs    enum Command { NewTab{group}, CloseTab, Activate(TabId) /*focus or replace-focused*/, ShowBeside(Option<TabId>),
                  HideFromScreen(TabId), FocusDir(Dir), MoveTab{tab, to: Position}, NewGroup{..}, RenameGroup, RecolorGroup,
                  ToggleCollapse, Ungroup, CloseGroup, MoveGroup, SetRatios, SetTabStatus, SetTabCwd, SetTabTitle, ... }
    reduce.rs     fn apply(&mut Session, Command) -> Result<Vec<Effect>, ModelError>
    effect.rs     enum Effect { SpawnTab{id,cwd}, KillTab(id), Relayout, Persist, FocusTerminal(id), Notify(..) }
    persist.rs    SessionFile {version, windows: Vec<Session>}, atomic_write(path, bytes), load_with_fallback(dir)
    tests/        invariant tests incl. proptest-style random command sequences
  term/    PTY + alacritty_terminal wrapper (no GPUI)
    pty.rs        trait Pty (read/write/resize/pid/master_fd), AlacrittyPty impl
    spawn.rs      ShellSpec (login shell resolve: $SHELL → getpwuid → /bin/zsh), env builder (TERM, COLORTERM, TERM_PROGRAM, LANG)
    osc.rs        OscScanner (vte::Parser + Perform capturing OSC 7 and 133 only) → Vec<ShellEvent>
    session.rs    TerminalCore: Arc<FairMutex<Term<Proxy>>>, reader + writer threads, dirty flag, wakeup sender, resize(cols,rows)
    snapshot.rs   GridSnapshot (visible rows, cursor, selection, mode flags) copied under the lock
    status.rs     StatusMachine (pure), ForegroundProbe (tcgetpgrp + libproc name/cwd)
    integration.rs install scripts to App Support, per-shell env injection
    input.rs      key → bytes (xterm encoding, app cursor mode, Option-as-Meta), bracketed paste, mouse reporting encoders
  theme/   tokens: colors (hex consts → gpui::Hsla via feature), sizes, radii, ANSI palette, contrast test
  ui/      GPUI views
    workspace.rs  Workspace entity: Session + HashMap<TabId, Entity<TerminalSession>> + effect runner + persistence debounce
    terminal_session.rs  GPUI entity wrapping term::TerminalCore + status, wakeup task
    terminal_view.rs     focus, EntityInputHandler (IME), key/mouse handling, selection, Cmd-click links
    terminal_element.rs  custom Element (D2)
    title_bar.rs, sidebar.rs, rail.rs, tab_area.rs, panel.rs, group_menu.rs, palette.rs, status_bar.rs, settings.rs
  app/     binary: main.rs (tracing, fonts, settings, window), actions.rs, menus.rs, keymap.rs, macos.rs (Dock bounce, secure input)
assets/fonts/ (JetBrains Mono, Inter, OFL licenses)  assets/shell-integration/{zsh,bash,fish}/  assets/keymap.json
scripts/bundle-macos.sh   packaging/Info.plist.in   packaging/icon.png
```

Key invariants in `model` (each one tested): `1 <= shown.len() <= 4`, `focused ∈ shown`, no duplicate ids, every group's tabs are contiguous in sidebar order, the session always has at least one tab, and every `tab.group` points to an existing group. Empty groups are removed automatically.

---

## 5. Pinned versions

| Crate | Version | Use |
|---|---|---|
| gpui | =0.3.0 (tag v0.3.0, commit 531fd5df2f7fb9c6f8406f885c5254dfa5755ba9) | UI |
| gpui_platform | =0.3.0, features `font-kit` | platform |
| alacritty_terminal | 0.26.0 (re-exports vte 0.15) | grid, parser, tty |
| serde / serde_json | 1.0.230 / 1.0.157 | persistence |
| directories | 6.0.0 | config folders |
| tracing / tracing-subscriber | 0.1.44 / 0.3.23 (`env-filter`) | logging |
| nucleo-matcher | 0.3.1 | palette |
| ~~libproc~~ | — | dropped in M6: its cwd lookup is not implemented on macOS; `libc` covers it |
| libc | 0.2.191 | tcgetpgrp, waitpid, getpwuid |
| objc2 / objc2-app-kit / objc2-foundation | 0.6.5 / 0.3.2 / 0.3.2 | Dock bounce, NSWorkspace (same versions GPUI uses) |
| notify | 9.0.0 | settings hot reload |
| futures | 0.3.34 | channels/select |
| anyhow | 1.0.105 | errors in app/ui |
| linkify | 0.12.0 | URL detection for Cmd-click |
| tempfile | 3.27.0 (dev) | persistence tests |
| Toolchain | Rust 1.100.0, Xcode 26.3 | |

Fonts: JetBrains Mono 2.304 and Inter 4.1 (both SIL OFL 1.1, licenses shipped in `assets/fonts/`).

---

## 6. Milestones

Every milestone ends with: a plain `cargo build` (test-only GPUI APIs compile under `--all-targets` and hide release-only errors, found in M5), `cargo clippy --all-targets -- -D warnings`, `cargo test`, launch on macOS, tick the boxes here, commit (conventional message), send you a summary plus things to try by hand, then **wait for your OK**.

### M0 — Toolchain and spikes (throwaway)
- [x] Install rustup with Rust 1.100.0 and both Apple targets (after **Q1**); `git init` the repo
- [x] Fonts: JetBrains Mono 2.304 and Inter 4.1 (OFL) downloaded from their official GitHub releases into `assets/fonts/`
- [x] S1 grid paint perf + metrics, S3 PTY reader loop + OSC + exit code, S4 Finder PATH, R6 (macOS 13)
- [x] S2 IME + Option keys: folded into the M1 hand test (Telex and Japanese in the real terminal view)
- [x] Metal Toolchain installed (`xcodebuild -downloadComponent MetalToolchain`, metal 32023.864); shaders are precompiled again
- [x] Record results in §3; change decisions if a spike fails (I'll stop and tell you)
- Files: `spikes/*` only. **Done when:** I show you the 4 spike results and you agree with any changes to the plan.

### M1 — Window + one terminal
- [x] Workspace skeleton (5 crates), `theme` tokens, embedded fonts
- [x] Window 1440×900, transparent title bar + traffic lights, 40 px title bar content with drag area and double-click to zoom
- [x] `term`: spawn, reader/writer threads, resize, login shell env; `TerminalSession` + `TerminalView` + element (colors, bold/italic/underline, cursor, wide chars, box-drawing)
- [x] Keyboard encoding, Cmd C/V with bracketed paste, selection, scrollback with trackpad scrolling, mouse reporting, IME preedit inline at the cursor
- [x] Debounced resize of grid + PTY on window resize
- [x] Exited shell keeps the tab with "Process exited with code N. Press Enter to restart." (Q3)
- [x] Hand test by you: vim, htop, tmux, less, git log, truecolor, Telex/Japanese IME, resize, scrollback, copy/paste, exit and restart all confirmed working (2026-12-11)
- Tests: env builder, key/mouse encoders, OSC scanner, theme contrast ≥ 4.5:1. **Added:** PTY integration tests (exit code, bell, OSC through the real reader, device-status replies, resize, typed input), palette, snapshot colours and wide characters, box-drawing geometry. 35 tests pass.
- Deferred, with a home: left/right-specific Option-as-Meta needs the AppKit modifier monitor (M7, with settings); holding a letter currently follows macOS press-and-hold (accent menu) instead of key repeat, revisit in M7.
- Theme finding: faint text `#8B9099` on the focused tab row `#262A31` is 4.49:1, so focused rows use the muted token for meta text (tested).
- **Done when:** `cargo run -p app` opens one panel with a login zsh. `vim`, `htop`, `less`, `git log`, `tmux` and the truecolor `printf` render correctly; Telex input composes inline; resizing the window reflows; trackpad scrolling works.

### M2 — Tabs + sidebar + persistence
- [x] `model`: Session/Tab/Layout, reducers, invariants, `persist.rs` (atomic write, `.bak`, corrupt fallback)
- [x] Sidebar (280 px): search button (palette placeholder), Ungrouped list, footer `+ New tab`; tab rows (32 px) with status icon, title, meta
- [x] New/close/switch tabs (⌘T/⌘W); first status icons from exit/bell only; keyboard navigation in the sidebar (↑/↓/Enter) with a focus ring
- [x] Save/restore session; each restored shell starts in its saved cwd (a folder that no longer exists falls back to home)
- [x] Status bar (28 px): group chip, title, cwd, "n of 4 tabs on screen", UTF-8, cols×rows (pulled forward from the layout spec)
- [x] Hand test by you: new/close/switch, hidden tabs keep running, exit status, bell, sidebar keyboard, quit and restore all confirmed (2026-12-11)
- Decisions made in M2 (tell me if you want them different):
  - ⌘W on a window's last tab closes the window; when it is the app's last window the session is kept, so relaunch restores it.
  - A new ungrouped tab opens in the focused tab's folder (grouped tabs use the group folder from M3).
  - The sidebar gets keyboard focus with ⌘⇧E (View ▸ Focus Sidebar); Esc returns to the terminal. The spec has no shortcut for this.
  - Every restored tab starts its shell at launch (hidden tabs keep running, as in the spec).
  - `VTT_DATA_DIR` overrides the data folder, so tests and experiments never touch the real session.
- Tests: reducers (new, close→refocus, last-tab rule), serde round-trip, atomic write, corrupt-file fallback. **Added:** invariant repair of damaged files, newer-version files, interrupted save, 5,000 random commands checked against every invariant, icon assets, tab titles. 62 tests pass in total.
- **Done when:** you can create 5 tabs, switch, close; quit and relaunch restores order, titles and cwd.

### M3 — Groups
- [x] Group create/rename/recolour/collapse/ungroup/close (with a confirmation if a tab is running); group header (chevron, chip, cwd, ⋯); collapsed badges (count, bell, error)
- [x] Group menu popover (rename field, 8 swatches, "New tabs open in" + native folder picker, new tab in group, collapse, ungroup, close). "Move group to new window" is shown disabled until M5.
- [x] Coloured 2 px tree line; ⌘T opens the new tab in the focused group's cwd; ⌘⇧[ collapses; → / ← expand and collapse
- [x] Drag and drop: reorder tabs, move a tab into or out of a group, reorder groups, drop on an ungrouped tab → "Create group"
- [x] Reusable single-line text field (selection, IME, paste) for the rename field, the palette and tab rename later
- [x] Click-level checks by computer use (2026-12-11): new group, recolour, collapse/expand, new tab in group, ungroup, close group, saved file matches. Found and fixed: the "Group options" tooltip covered the menu's name field.
- [x] Hand test by you (2026-12-11): rename by typing, drag and drop (tabs, groups, "Create group" offer), collapsed error/bell signals, close-group confirmation, folder picker, quit and restore all confirmed
- Decisions made in M3 (tell me if you want them different):
  - "New group" (footer or Shell menu) creates a group holding a new tab in the focused tab's folder, named "Group N" with the next unused colour, and opens its menu with the name selected.
  - Drag a tab over a row: the top half inserts above, the bottom half below (a blue line shows where). Dropping on a group header adds the tab to the end of the group; on "Ungrouped" it becomes the first ungrouped tab; below the list it goes last.
  - Dropping an ungrouped tab next to another ungrouped tab moves it and shows "Group these two tabs? [Create group]" under it, rather than interrupting the move.
  - Closing a group that holds every tab of the window opens a fresh tab in the group's folder instead of closing the window.
  - Clicking outside the group menu discards an unsaved rename; colour and folder changes apply immediately.
- Tests: all group reducers, contiguity after every move, the collapsed-group signal rollup. **Added:** a 5,000-step random mix of tab and group commands, which found a real bug (regrouping the last tab of a group left an empty group), fixed with a regression test. 78 tests pass in total.
- **Done when:** group operations and drag-and-drop work and survive a relaunch; a collapsed group shows the bell and error icons.

### M4 — Multi-tab view
- [x] Layouts 1–4 (full, 2 columns, 1+2 split, 2×2) from `model::layout::panel_rects`; 1 px gutters you can drag (ratios saved)
- [x] Show beside (hover button, ⌘-click, title-bar ⊞ with `n/4`, ⌘D), hide (✕, ⌘⇧W), replace-focused on click, 4-tab cap
- [x] Panel headers (32 px), focused outline in the group colour, click to focus, ⌘⌥ arrows to move focus, slot badges in the sidebar
- [x] Per-panel cols/rows recomputed and the PTY resized (debounced); hidden tabs are not painted
- [x] G1: headless UI tests (typing, IME text, drags, shortcuts) and `scripts/dev-bundle.sh` for repeatable click-level checks
- [x] Click-level checks by computer use (2026-12-11): 1 → 2 → 3 → 4 panel layouts, ⊞ disabled at 4/4, slot badges, focused outline, ✕ hides a panel, click focuses a panel, hover "show beside" button
- [x] Hand test by you (2026-12-11): gutters, vim/htop redraw, hidden `top` keeps running with scrollback, group-coloured outlines and badges, quit and restore all confirmed
- Decisions made in M4 (tell me if you want them different):
  - "Show beside" inserts the new panel right after the focused one, and picks the first hidden tab after the focused tab in sidebar order (wrapping).
  - Ungrouped tabs use blue for the focused outline and the filled slot badge.
  - The lone panel also has a 32px header with just the dot and title, as the spec says.
  - The title-bar sidebar toggle and ⚙ are drawn but inactive until M5 and M7 (G4).
- Tests: add-beside, replace-focused, hide, close-from-shown, cap at 4, focus movement by direction, ratio clamping, panel_rects geometry. **Added:** a 5,000-step random run of layout commands, and 10 headless UI tests driving the real window: ⌘D up to the cap, ⌘⇧W keeps the terminal, ⌘⌥ arrows, ⌘T/⌘W, ⌘-click, gutter drag, typing a group name (Enter saves, Esc cancels), dragging tabs onto a group and between rows, sidebar keyboard navigation, collapse shortcut with ←/→. 100 tests pass in total.
- **Done when:** you can never show a 5th tab; hiding a tab running `top` and showing it again shows the same scrollback and the process is still alive.

### M5 — Rail, palette, menus, multi-window
- [x] Collapsed rail (60 px) with a 150 ms animation (none when Reduce Motion is on), group tiles, status dots, tooltips; ⌘B and the title-bar toggle
- [x] Command palette (⌘K, also the sidebar and rail search buttons): nucleo fuzzy search over tabs/groups/commands, ↑/↓/Enter/Esc, Tab to filter by group; ⌥1–9 jumps to tabs; ⌘G move to group; Rename tab and "Show a tab beside…" modes
- [x] Native menu bar (App with Secure Keyboard Entry, Shell, Edit, View, Window, Help) wired to actions; `assets/keymap.json` with an optional user `keymap.json` override; ⌘+/⌘−/⌘0 font size
- [x] Cmd-click opens URLs (`linkify`) and existing file paths (relative to the tab's folder, `~`, `file:line:col`); ⌘-hover underlines them
- [x] "Move group to new window" (multi-window session, see **Q4**): running terminals move with their tabs; new windows cascade
- [x] Quit (⌘Q) asks only if a foreground process is running
- [x] Click-level checks by computer use (2026-12-11): menu bar names, rail (tiles, badge, dots, `>_`, `+`), palette from the rail and sidebar search, "Collapse all groups" from the palette, sidebar toggle both ways, "Move group to new window" (cascaded window, same running shell). Found and fixed: the rail tooltip stayed over the palette backdrop; a moved group's window opened exactly on top of the first one.
- [x] Hand test by you (2026-12-11): Cmd-click links, every menu and Secure Keyboard Entry, quit confirmation, ⌥1–9, font size, ⌘G and rename, multi-window restore all confirmed
- Decisions made in M5 (tell me if you want them different):
  - Clicking a group tile in the rail opens the group's first tab; tiles show the tab count, coloured red/amber when a tab has an error or bell.
  - "Settings" is left out of the palette until ⌘, works in M7 (G4).
  - ⌥1–9 need Option to reach the app: with Option-as-Meta turned on (M7 setting), the terminal gets Option keys instead.
  - Quit asks only for ⌘Q / the menu; closing a window with the red button does not ask (the spec only covers quit).
  - Help ▸ "All Commands…" opens the palette.
- Tests: palette ranking/filtering, keymap parsing, every menu item maps to a registered action. **Added:** every bundled binding resolves to a registered action, user keymap override and unbind, link detection (URLs, relative and `~` paths, `file:line:col`, non-ASCII lines), font size clamping, rename tab / collapse all / extract group reducers, and 8 headless UI tests (⌘K search and run, Tab group filter, ⌘G, rename from the palette, ⌘B, ⌥1–9 while the terminal has focus, ⌘= / ⌘− / ⌘0, moving a group to a new window keeps the same running terminal). 132 tests pass in total.
- **Done when:** everything in "Keyboard shortcuts" works from both the keyboard and the menu bar.

### M6 — Status detection, shell integration, notifications
- [x] zsh/bash/fish integration scripts + injection (D7); OSC 7 cwd + process-table fallback; OSC 133 status
- [x] Foreground probe (`tcgetpgrp`, process name); Running/Idle/Done/Error/Bell per **Q2**; `exit N` meta
- [x] Bell in a hidden tab → system notification (setting `bell_notifications`, default on) + Dock bounce once; clicking the notification opens the tab; Secure Keyboard Entry toggle (done in M5); pulsing dot (static when Reduce Motion is on)
- [x] A cleared bell shows the status it was covering again (Done/Error/Running), not Idle
- [x] Click-level check (2026-12-11): the dev app starts your own zsh (oh-my-zsh prompt) with integration injected; all four scripts installed in the data folder
- [ ] Hand test by you: not reported; continued to M7 at your request (2026-12-11)
- Plan changes made in M6 (reasons):
  - **D7, bash:** `ENV` + `--posix` does not work with macOS's bash 3.2 (it ignores `ENV`; verified in a PTY), so bash starts with `--rcfile` pointing at our script, which reads the user's login files itself.
  - **D6 / §5:** the `libproc` crate does not implement the cwd lookup on macOS, so `proc_pidinfo(PROC_PIDVNODEPATHINFO)` and `proc_name` are called through `libc`; `libproc` is no longer a dependency.
- Decisions made in M6 (tell me if you want them different):
  - Notifications are posted for bells in tabs that are not on screen (as the spec says), not for visible but unfocused panels.
  - macOS only allows notifications from an app bundle: under `cargo run` the Dock still bounces but no notification appears; use `scripts/dev-bundle.sh --open` or the bundled app.
  - Without shell integration (other shells, or `shell_integration` off), a finished command shows Idle, because its exit code is unknown; the shell's own exit still shows Done/Error.
- Tests: StatusMachine transitions, OSC 7 URL decoding (percent-encoding, host), integration script install, zsh integration smoke test (spawn `zsh -i` headless, assert 133 marks). **Added:** the same smoke test for macOS bash 3.2 (and fish when installed), per-shell injection arguments, process cwd/name lookup, notification tag round trip, bell restoring the covered status, and a headless UI test (Running then Idle via `tcgetpgrp`, hidden-tab bell cleared on focus, `exit 3` → Error 3). 145 tests pass in total.
- **Done when:** `sleep 5` shows Running then Done; `false` shows Error `exit 1`; `printf '\a'` in a hidden tab shows Bell and notifies; `cd /tmp` updates cwd.

### M7 — Settings, bundling, acceptance
- [x] `settings.json` with hot reload (font, size, line height, theme, shell, Option-as-Meta, bell notifications, shell integration, scrollback); created with every default on first launch; ⌘, / ⚙ / palette / App menu open it (see **Q5**); typos and bad values keep the last good settings and show in the status bar (click opens the file); scrollback changes apply to open tabs
- [x] `scripts/bundle-macos.sh` (universal, Info.plist from `packaging/Info.plist.in`, icon from `packaging/icon-1024.png`, optional codesign/notarytool), README (pinned GPUI, Xcode note, build steps)
- [x] G6: Option-as-Meta left / right / both, from the device-dependent modifier bits (CoreGraphics)
- [x] G7: held letters repeat (handled before the macOS accent menu sees them); IME composition is unaffected
- [x] G8: palette search ignores Vietnamese and Latin diacritics both ways
- [x] Log file `~/Library/Logs/VerticalTabTerminal/vtt.log` with a panic hook (D8)
- [x] End-to-end hot reload in the real app (2026-12-11): editing `settings.json` from outside changed the font live (grid 143×39 → 104×28); a typo kept the previous settings and showed in the status bar; removing it cleared the warning. Found and fixed: the warning was logged but not drawn, because the window view stayed cached; workspaces now re-render when settings change (the headless test platform redraws everything, so only the real app showed this).
- [x] Walk through every acceptance check in the spec and record the results here (§9)
- [ ] Hand test by you (see "Done when")
- Bundle run (2026-12-11): universal binary (x86_64 + arm64), Info.plist valid, ad-hoc signature valid, minimum macOS 13.0, icon included; signing and notarisation paths need your Developer ID to exercise
- Decisions made in M7 (tell me if you want them different):
  - Unknown keys in settings.json are errors (so typos show up) rather than being ignored.
  - ⌘+/⌘− change the size for this run only; ⌘0 goes back to the size in settings.json; editing the file applies on save.
  - Only the "dark" theme exists; other values are reported.
- **Done when:** the bundled `.app` launched from Finder has the same PATH as Terminal.app, and every acceptance check passes.
- Tests added in M7: settings defaults/partial files/typos/bad values/clamping, Option side selection, diacritic folding, and headless UI tests (bad settings keep the last good ones and report the problem; a held letter repeats into the shell). 152 tests pass in total.

---

## 7. Answered questions (2026-12-11)

- **Q1** Install rustup with Rust 1.100.0 and both Apple targets: **yes**.
- **Q2** Status follows the **last command** (OSC 133): Running while a command runs; Done (exit 0) or Error (`exit N`) until the next command starts; Idle means at a prompt with nothing run yet; Bell clears on focus.
- **Q3** When the shell exits, **keep the tab** with Done/`exit N` and "Press Enter to restart"; ⌘W closes it.
- **Q4** **Multi-window: yes.** `session.json` holds a list of windows; "Move group to new window" is built in M5.
- **Q5** ⌘, **opens `settings.json`** in the default editor; changes apply through hot reload.
- **Q6** Bundle identifier: **`dev.verticaltabterminal.app`**.
- **Q7** **`git init`** with local commits on `main`, no remote (you will add one later).

## 8. Known gaps and where they get fixed

Every gap found so far has an owner milestone; each one is ticked here when it is fixed.

| # | Gap | Found | Fix | Milestone |
|---|---|---|---|---|
| G1 ✅ fixed in M4 | Computer use only gets **click** access to this app (it counts as a terminal): it cannot type, drag, right-click or press shortcuts, so those checks needed you. | M3 | Headless UI tests with GPUI's test harness (simulated keystrokes, IME text and mouse drags) for group rename, drag and drop, show beside / hide, and every shortcut; each later milestone adds its own. Plus `scripts/dev-bundle.sh` to build and register a development `.app`, so click-level visual checks are repeatable. | M4, then every milestone |
| G2 ✅ fixed in M5 | "Move group to new window" is shown but disabled. | M3 | Multi-window: move a group's tabs (live terminals) into a new window; session file already stores a list of windows. | M5 |
| G3 ✅ fixed in M5 | Cmd-click on URLs and file paths does nothing. | M1 | URL detection (`linkify`) and path detection under the pointer; Cmd-hover underline. | M5 |
| G4 ✅ fixed in M5/M7 | Title-bar sidebar toggle and ⚙ settings buttons are drawn (M4) but not wired. The toggle works since M5; ⚙ is left. | M4 | Sidebar toggle with ⌘B and the rail (M5); ⚙ opens `settings.json` (M7). | M5, M7 |
| G5 ✅ fixed in M6 | Tabs never show **Running** (green dot, pulse); status comes only from exit codes and bells. | M2 | OSC 133 + `tcgetpgrp` status detection and shell integration. | M6 |
| G6 ✅ fixed in M7 | Option-as-Meta cannot tell left from right Option (GPUI has one `alt` flag). | M1 | `NSEvent` flags-changed monitor reading the device-dependent masks. | M7 |
| G7 ✅ fixed in M7 | Holding a letter shows the macOS accent menu instead of repeating the key. | M1 | Disable press-and-hold for the terminal view (`ApplePressAndHoldEnabled` for our bundle, or handle held keys directly). | M7 |
| G8 ✅ fixed in M7 | Palette search does not fold Vietnamese diacritics ("viet" does not find "Việt"; typing "việt" does). | M5 | Fold diacritics on both sides before matching (small mapping, no new dependency). | M7 |

Housekeeping (not product gaps): the git-ignored `build-cache/` folder left by the M0 spikes can be deleted by hand; a local hook blocks shell commands that mention it.

## 9. Acceptance checks (2026-12-11)

| Check | Result | Evidence |
|---|---|---|
| `cargo test` passes; `model` covers add-beside, replace-focused, hide, close, the 4-tab cap and group operations | ✅ | 152 tests; `model` has unit tests for each rule plus three 5,000-step random runs checking every invariant |
| Launching the bundled `.app` from Finder gives the same PATH as Terminal.app | ⏳ your check | Shells start as login shells; spike S4 showed a login shell started from launchd's bare PATH rebuilds the same 24 entries. Compare `echo $PATH` in the bundled app (opened from Finder) and in Terminal.app |
| The app opens with a single tab filling the tab area; a 5th tab can never be shown | ✅ | Seen on screen (computer use, M4); model cap tests and the ⌘D UI test |
| Hiding a panel never kills its process; re-showing it shows the same scrollback | ✅ | UI test (same terminal entity after hide, no view while hidden); your M4 hand test with `top` |
| vim, htop, tmux, less and `git log` render correctly, including mouse and truecolor | ✅ | Your M1 hand test |
| Vietnamese Telex input composes correctly in a panel | ✅ | Your M1 hand test |
| A collapsed group with a failing or belling tab still shows that signal in its header | ✅ | Model signal-rollup test; your M3 hand test |
| Quit and relaunch restores groups, colours, order, cwd and layout | ✅ | Persistence tests (round trip, backup, corrupt file); your M2–M5 hand tests, including two windows |

## 10. Changes after M7 (2026-12-11, at your request)

- [x] Close button on every tab: ✕ on each sidebar row (always on the focused tab, on hover for the others); closes that tab and its process like ⌘W.
- [x] The title bar shows the app name **AgCLI**; the macOS menu bar, Quit dialog, bundle name (`AgCLI.app`) and Info.plist names use it too. The bundle id (`dev.verticaltabterminal.app`), data folder and `TERM_PROGRAM` are unchanged, so saved tabs and settings carry over. The focused tab's title stays in its panel header and the status bar.
- [x] Right-click a tab (sidebar row or panel header) → **Rename tab** / **Close tab**. Rename edits the name in place (Enter saves, Esc or clicking elsewhere cancels, empty restores the program's title); with the rail showing it uses the palette's rename field.
- Tests: headless UI tests for the ✕ button, right-click → Rename (Enter saves, Esc cancels) and right-click → Close. Click-level check by computer use: "AgCLI" in the title bar and menu bar, ✕ shown on the focused and hovered rows, ✕ closes an unfocused tab.
- [x] Fixed: macOS asked for Downloads access on every launch. Cause: the scripts signed the app ad-hoc, so each rebuild had a new identity and earlier approvals no longer applied; the access itself comes from the user's zsh startup (`~/Downloads/google-cloud-sdk/bin` on PATH). Both scripts now sign with the Apple Development certificate when one exists (`scripts/signing.sh`), so the identity is bundle id + certificate and one approval persists.
- [x] Closing a tab asks first when it is running a program (⌘W, the sidebar ✕ and right-click → Close all go through the same check): "Close “tab”? It is running vim. Closing the tab stops it." with Close Tab / Cancel. Idle tabs close at once. Headless UI test covers ask, Cancel, Close Tab and the no-prompt idle case.


---

## 11. Settings + Claude Code + Tab bar + Performance (planned and approved 2026-12-14)

Scope: the second brief (Parts A–D). Research: the Claude Code docs for the installed **2.1.345**
(docs changelog is at 2.1.346), see `plans/reports/researcher-261214-0920-claude-code-docs.md`;
the iTerm2/Alacritty/WezTerm/Ghostty/Zed survey, see `plans/reports/researcher-261214-0920-terminal-render-survey.md`;
and the rendering spike below (§11.1). Milestones here are **P0–P12** so they don't clash with M0–M7.
Plan mode was not used: the brief requires a code spike before the plan is final, and plan mode forbids running one.

### 11.1 Rendering spike results (run first, 2026-12-14)

Throwaway code: `spikes/render-bench/` (headless, real `TerminalCore` → PTY → reader → parser → snapshot)
and branch `spike/frame-probe` (frame/stall probes inside the real app, 4 tabs streaming at once).
Machine: Apple M4 Pro, 48 GB, built-in ProMotion display at 120 Hz. iTerm2 was run on the same files for comparison.

| Measure | Result | Budget / comparison | Verdict |
|---|---|---|---|
| Parser alone (alacritty 0.26), dense / colour / unicode / scroll-region / sync-TUI | 182 / 238 / 196 / 207 / 286 MB/s | — | fast |
| Grid lock held per 64 KB parse chunk | p99 0.45 ms, max 1.0 ms | renderer must never wait long | OK, keep mutex |
| `cat` 100 MB through our PTY, 1 tab | **1.13 s** | iTerm2: **2.39 s** | 2.1× faster |
| `yes \| head -n 10000000` | **6.6 s** | iTerm2: **10.1 s** | faster |
| `cat` 100 MB in 4 tabs at once | 2.1 s (198 MB/s total) | — | OK |
| UI-side snapshot of 4 busy tabs (lock wait + copy) | p50 0.8 ms, p99 2.0 ms, max 2.9 ms | — | OK |
| Real app, 4 panels streaming (colour, sync-TUI, dense, unicode), window in front | **120 fps steady** (frame interval p50/p99 8.33/8.37 ms) | 60/120 Hz | ✅ |
| Terminal paint work per frame (all 4 panels: snapshot + layout + shaping + paint) | p50 1.06 ms, **p99 1.2 ms**, max 6.4 ms | frame p99 ≤ 8 ms | ✅ (panels were 70×18) |
| Main-thread stall (2 ms timer lateness = longest busy stretch) | p99 **1.9 ms**, steady-state max 7.4 ms; 25–45 ms once at launch and on window focus change | none > 16 ms | ⚠️ launch/focus spikes to fix in P0 |
| Idle, 4 tabs, window in front | **0 frames**, no work | near zero | ✅ |
| Scrollback 1,000,000 lines (alacritty storage) | **+2.5 GB RSS**; snapshot cost unchanged (0.12 ms) | bounded by cap | ❌ needs P8 |
| Resize with 1M lines of history | **1.0 s** blocking the calling thread (today: the UI thread) | never freeze | ❌ needs P0 (move off UI) + P8 |
| Window hidden behind others | macOS stops the display link: 0 frames, parsing continues (320% CPU across readers) | hidden tabs parse, never draw | ✅ correct |
| Inactive (unfocused) window | GPUI caps it at 30 fps (33 ms) | — | policy question Q2 |

Conclusions that shape the plan:
1. The pipeline shape we already have (reader thread parses into the grid; the UI thread takes a short lock and copies only the visible rows) meets the budgets, so we keep it. No double buffer is needed (measured lock wait p99 0.08–0.24 ms).
2. Frame cost is far under budget at small panel sizes. The open risk is per-glyph paint cost on a **maximised** window, where 4 panels hold about 4× more cells. Linear projection: about 5 ms p99, still under 8 ms. P0 measures it for real.
3. The real problems are **scrollback memory** and **reflow**: alacritty keeps 24-byte cells × full width for every history row. P8 fixes it with a two-tier history.
4. DEC 2026 is already handled by vte 0.15's `Processor` (buffers ≤ 2 MiB, 150 ms timeout), and alacritty answers DECRQM `?2026$p` with "supported (reset)", so Claude Code will turn synchronized output on with us.

### 11.2 Decisions (options → choice → why)

**E1. Settings model.**
- Options:
  - (a) Keep the flat struct in `ui`.
  - (b) A nested, versioned `Settings` in `model` with per-section structs, `schemars` schema, and a migration chain over `serde_json::Value`.
  - (c) A key/value store with descriptors only.
- **Choice: (b).** It's typed, testable without GPUI, and the schema comes for free.
- The file goes from the v1 flat layout (no `version`) to `version: 2`, with sections (`general`, `appearance`, `tabs`, `keyboard`, `notifications`, `claude`, `advanced`). `migrate(Value) -> Value` runs v1 → v2 → … ; each step has a fixture test.
- Writes merge our values into the original JSON `Value`, so unknown keys from a newer version and the key order survive (`serde_json` `preserve_order`).
- An invalid file: keep the last good settings, show a banner with the message plus line and column (from `serde_json::Error::line()/column()`), and **block auto-save** until the file parses or the user picks Reset.
- Our own writes are recognised by content hash, so the watcher doesn't treat them as user edits.

**E2. Settings UI.**
- Options:
  - (a) Hand-built pages.
  - (b) A static **descriptor table** (`SettingDescriptor { id, section, label, description, keywords, control }`) drives rows, search, the export/import labels ("Font size: 13 → 14") and reset.
  - (c) Generate the UI from the JSON schema.
- **Choice: (b).** One source of truth for labels, used by search and by the import diff. The schema is too weak for UI hints.
- Reusable GPUI components in `ui/src/settings_ui/controls.rs`: `Switch`, `Segmented`, `Dropdown`, `Stepper`, `Slider`, `ThumbnailPicker`, `KeyRecorder`, `SettingRow`, `Card`.
- Search reuses the accent-insensitive `fuzzy::fold`.
- Auto-save: a change updates the `Settings` global at once (all tabs re-render next frame), and the file is written after 300 ms of quiet by an atomic temp-file + rename on the background executor. The toast reads "Saved, applied to N open tabs".

**E3. Key recorder and conflicts.**
- The recorder captures the next keystroke (GPUI `on_key_down` with focus, capture phase) and shows it as ⌘⇧K.
- Our conflicts: the same keystroke in the same or a parent context in our keymap.
- Reserved keys:
  - Ours: ⌘Q, ⌘, , ⌘W.
  - Keys that must reach the shell: ⌃C, ⌃D, ⌃Z, ⌃\, plain letters.
  - Claude Code's reserved list: Ctrl+C/D/M/[/I/H, Caps Lock.
- Cross-app conflicts: a Claude binding whose key our *Terminal-context* keymap captures never reaches Claude. Warn on both sides, and offer "remove from AgCLI" or "pick another key".
- Claude `cmd+…` bindings only work if we report Super through the kitty protocol (B1), so we show that hint.

**E4. Detecting a claude tab and the status priority.**
- Sources, cheapest first:
  - (1) The foreground process (`tcgetpgrp` → `proc_pidpath` name, plus `KERN_PROCARGS2` argv for `node …/claude`). Polled with the existing 250 ms poll, only while a foreground job exists. This gives the **badge**.
  - (2) **OSC 7501** reports, for any app. These give the **status**.
  - (3) Hook events when the integration is connected. These give the **detail** (panel), and status when 7501 is absent.
- Status priority per tab:
  - blocked/needs-you > error > bell > working/running > done > idle.
  - Matches iTerm2's order, plus our bell.
  - Within one source, the newest event wins.
  - A 7501 record clears on process exit or OSC 133;A, as the spec says.
- We answer the `OSC 7501;?` query (`states=idle,working,done,blocked,error,clear`).
- We also reply to DA1, as alacritty already does, so the query/DA ordering trick works.

**E5. Integration transport.**
- Options:
  - (a) `http` hooks to a local port.
  - (b) **Command hooks running our small bundled binary `agcli-bridge`, which writes one datagram to a per-app Unix socket.**
  - (c) Write to the tty. Not possible: hooks have no tty.
- **Choice: (b).**
  - `SessionStart` cannot be an http hook anyway.
  - Org policy `allowedHttpHookUrls` and the Bash sandbox can block http.
  - No port to pick or clash over.
  - The socket file is owner-only (0600) in our data dir, so only the user's processes can write to it.
- Every PTY gets `VTT_SOCKET=<path>` and `VTT_TAB_ID=<tab id>`. Claude Code inherits them and passes them to its hooks.
- The bridge sends `{tab_id, event, payload}`. The app matches it by `VTT_TAB_ID` first, then by `session_id` (from the status line and the hooks) for sessions re-attached elsewhere.
- Status line: `agcli-bridge statusline --then '<previous command>'` forwards stdin JSON, then runs the previous command with the same stdin and prints its output byte for byte.

**E6. Editing Claude Code's files safely.**
- `claude_config` module:
  - Resolve the config dir (`CLAUDE_CONFIG_DIR`, else `~/.claude`).
  - Read the file as an order-preserving `Value`.
  - Build the edited `Value` touching only our key paths, then a unified diff (`similar`) of before/after for the preview.
- Write:
  - Back up the exact bytes to our data dir: `claude-backups/<timestamp>/<file>` (keep the last 20).
  - Write the temp file and rename it.
  - Re-read to confirm the change took effect. A user `ConfigChange` hook can block the reload.
- A **ledger** (`claude-ledger.json`) records, for each touched key path, the previous value (or "absent") and the value we wrote.
- **Remove / Undo:**
  - If the file still hashes to what we wrote, restore the backup bytes verbatim, so it's byte-identical.
  - Otherwise revert only the ledger paths whose current value still equals ours. Report any the user has changed since, and leave those alone.
- Indentation is detected from the file and kept.
- Project/managed settings:
  - Read the managed file (`/Library/Application Support/ClaudeCode/managed-settings.json` + `.d/`) and the claude tab's project `.claude/settings{,.local}.json`.
  - Show "Overridden by project/managed settings" on the affected rows. Never write those files.

**E7. Hooks must stay observe-only and harmless.**
- Command hooks with `"async": true`: they can't block and have no decision.
- The bridge:
  - exits 0 always and prints nothing;
  - gives up after 100 ms connect + 100 ms write;
  - exits at once if `VTT_SOCKET` is unset (claude running in another terminal) or the socket is gone (AgCLI quit).
- Measured target: < 5 ms per hook run. P9 has a test that runs every hook with AgCLI closed and checks exit 0, no output, < 50 ms.
- `SessionEnd` gets 1.5 s total from Claude Code; we use 0.2 s.

**E8. Transcripts.**
- A background thread per active session tails `transcript_path` from a saved offset (never re-reads).
- A `TranscriptAdapter` is chosen by the Claude Code `version` from the status line / hooks; the supported versions are listed.
- Each line is parsed into `Option<TurnItem>` defensively. A shape mismatch disables only that feature for the session and shows "Not available for this Claude Code version".
- Used only for thinking text and the context split (marked "estimated"). Totals come from the status line.
- Nothing leaves the machine. No network code exists in these modules, which the review checks.

**E9. Panel performance.**
- Events go into a per-session `ClaudeState` on a background task. The panel view reads a snapshot on a ≤ 10 Hz timer, and only when the state is dirty. Intermediate states are dropped.
- The timeline uses GPUI `list` (virtualized, variable height) and keeps the last N turns (default 50) in memory. Older turns reload from the transcript on scroll.
- The panel is its own cached view, so terminal frames never wait for it.

**E10. Tab bar: one model, two views.**
- Tabs/groups/order/focus/shown already live in `model::Session`.
- `tabs.position` picks `Sidebar` (existing) or the new `TabStrip` view. Switching only changes which view the workspace renders, so no state moves.
- `sidebar_collapsed` stays in the window session, so it comes back on switching back.
- Strip sizing: width = clamp(available / n, 76, 200). If n × 76 > available, it becomes a horizontal scroll area with ◀ ▶ buttons and wheel scrolling, and the focused tab is scrolled into view.
- **Hover preview:**
  - Workspace keeps a `HoverCard { tab, anchor, phase: Waiting|Open }`, with a delay timer.
  - While a card is open ("warm"), hovering another tab switches it at once.
  - It closes on click, scroll, key, menu/dialog open, or pointer leave.
  - The output lines come from `TerminalCore::preview_lines(6)`, which uses `try_lock`: on contention it reuses the last cached lines, so the parser is never blocked. It copies only the last 6 non-empty rows of the visible screen.
  - Rendered with `deferred(anchored(...))`, flipped or shifted to stay in the window, `occlude`d, and with no focus handle.

**E11. Config export/import.**
- One JSON file (`.vttconfig`) with integer `formatVersion` (see §11.5).
- The diff flattens both sides to `path → value` and labels each row from the descriptor table. Unknown paths go in "From a newer version, will be skipped".
- **Merge** = apply the differing values of the checked sections. **Replace** = the checked sections become defaults overlaid with the file.
- Conflicts:
  - An imported shortcut already bound to another action: the imported one wins and the other loses it, shown in the list.
  - A preset name that already exists: renamed "Name (imported)" in Merge, replaced in Replace.
- The whole file is validated (size ≤ 5 MB, schema, value ranges) before the preview. The apply builds the new state in memory and commits all files only when everything is valid.
- Back up first to `import-backups/<timestamp>/`. Undo restores those exact bytes.
- Secrets are scrubbed on export and import:
  - key names matching `token|secret|password|passwd|api[_-]?key|auth|credential|bearer|cookie`;
  - values matching known prefixes (`sk-`, `ghp_`, `xox`, `AKIA`, JWT `eyJ…`) or long high-entropy strings.
  - Environment variables are never read.

**E12. Rendering pipeline for long sessions.**
- Keep the reader-thread parse + short-lock visible-row snapshot (spike).
- Changes:
  - Cap one locked parse slice at 256 KB, so the lock hold stays ≤ ~1.5 ms under floods.
  - Move `resize` (reflow) to the reader thread, so the UI never reflows.
  - Each panel's `TerminalView` becomes a GPUI **cached view**, so an unchanged panel reuses last frame's output: idle panels cost nothing while a neighbour streams.
  - Keep GPUI's `LineLayoutCache`, which caches shaping by row content, so scrolled rows hit the cache.
- Glyph atlas, instanced quads and draw-call batching are GPUI's own: a shared per-font atlas, and sprites batched per texture. We don't write our own unless P0's maximised-window run misses the budget (fallback in §11.7).
- Frame pacing is GPUI's CADisplayLink: 120 Hz verified, one frame per vsync, only when notified.
- Backpressure: the reader blocks on `read` while the parser works, so the kernel PTY buffer (about 16 KB to 64 KB) throttles the child. No queue grows in memory.

### 11.3 Differences between the brief and the current Claude Code docs (2.1.345)

| Brief says | Docs say | How we handle it |
|---|---|---|
| `http` hooks for all events | `SessionStart` (and `Setup`) accept only `command`/`mcp_tool` hooks | Command hooks via `agcli-bridge` for all events (E5) |
| Hooks "short timeouts" | Default 600 s; async hooks have **no** enforced timeout | `async: true` + our own 200 ms limit inside the bridge; we also set `timeout: 5` |
| OSC 7501 "working / waiting / done" | Spec states: `idle, working, done, blocked(kind=permission\|question\|auth), error, clear`; Claude Code's exact usage is undocumented | Support the full spec; map blocked → "Needs you". P7 starts with a PTY capture of real claude output to confirm |
| Desktop notifications via OSC 9/777 | Under `preferredNotifChannel: auto`, an unknown terminal gets **no** notification from Claude Code | We notify from OSC 7501 `blocked`/`done` and BEL with no setup. Optionally, Integration setup can set `preferredNotifChannel: "iterm2"` (sends OSC 9) — see Q3 |
| Status line has 5 h/7 d limits | Only for claude.ai subscribers or gateways, after the first response, each window optional | Hide missing bars with "Not reported for this account" |
| `used_percentage` = context % | Since 2.1.336 it's measured against the **auto-compact** window | Label as "until auto-compact"; also show raw tokens / window size |
| Output style picker | `/output-style` writes **project-local** settings; style files load **at startup** | We write `outputStyle` to user settings and say "takes effect in new sessions"; show a project override if one exists |
| Theme sync applies live | The themes folder is watched only if it existed when claude started | If we create `themes/`, tell the user running sessions need one restart |
| Keybindings with ⌘ | `cmd` is only seen if the terminal reports Super (kitty protocol / modifyOtherKeys) | B1 implements kitty keyboard flags including Super |
| Claude Code mod for the panel | Only **mods** (v2.1.287+, unsandboxed, can be blocked by org policy) can draw UI | B5 stays brainstorm-only |
| Hooks run whenever claude runs | No settings-file hook or status line runs until **workspace trust** is accepted | Integration status shows "Waiting for workspace trust" if a claude tab has no events yet |
| Synchronized output "Claude Code checks for it" | It probes at startup (DECRQM assumed), and uses it in both renderers | alacritty answers DECRQM 2026; P0's replay test checks a real capture |

### 11.4 Modules, files and main types

New crates:
- `crates/bench`: the headless suite (from the spike) and results compare. Run with `cargo xbench` (an alias in `.cargo/config.toml`).
- `crates/bridge`: the `agcli-bridge` binary, tiny with no GPUI; it is copied into `AgCLI.app/Contents/MacOS/`.
- `crates/claude`: no GPUI.
  - `config.rs`: `ClaudePaths`, read/patch/diff/backup/ledger.
  - `settings_layers.rs`: the user/project/managed view.
  - `statusline.rs`: typed `StatusLine` with all-optional fields.
  - `hooks.rs`: `HookEvent`.
  - `transcript/`: `TranscriptAdapter` trait, `v2_1` adapter, tailer.
  - `theme_sync.rs`, `keybindings.rs`: Claude file model, validation, reserved keys.
  - `state.rs`: `ClaudeState`, a per-session reducer.

Changed and new modules:
- `model`:
  - `settings/{mod,schema,migrate,descriptors}.rs`: `Settings`, section structs, `SettingDescriptor`, `migrate`.
  - `vttconfig.rs`: `VttConfig`, `Section`, `ImportPlan`, `Change`, `Conflict`, `scrub_secrets`.
  - `presets.rs`: `GroupPreset`.
- `term`:
  - `core.rs`: slice-capped parse, resize on the reader thread, `preview_lines`, kitty keyboard config, recorder hook (`VTT_RECORD`).
  - `osc.rs`: OSC 7501, 9, 777 parsing; the 7501 query reply.
  - `program_status.rs`: 7501 records, priority.
  - `history/`: P8, `CompactHistory` (logical lines, style runs, zstd blocks, disk spill), `HistoryIndex`, `search.rs`.
  - `input.rs`: kitty keyboard encoding.
- `ui`:
  - `settings_ui/`: `mod.rs` (screen), `controls.rs`, one file per section.
  - `tab_strip.rs`, `hover_card.rs`, `count_badge.rs`.
  - `diagnostics.rs`: overlay with FPS, frame graph, parse MB/s, dirty rows, atlas use, memory per tab.
  - `claude_panel/`: `mod.rs`, `timeline.rs`, `sections.rs`.
  - `claude_settings.rs`, `import_export.rs`, `key_recorder.rs`, `notify.rs` (OSC 9/777 → notifications, click-to-tab).
  - `settings.rs` moves into `model`, and `ui` keeps the GPUI global wrapper.
- `app`: a `--bench <scenario>` mode, and the `.vttconfig` document type in `Info.plist.in` (`CFBundleDocumentTypes`, `UTExportedTypeDeclarations`).

### 11.5 `.vttconfig` format

```json
{
  "format": "vttconfig",
  "formatVersion": 1,
  "appVersion": "0.2.0",
  "exportedAt": "2026-12-14T09:20:00+07:00",
  "machine": "",
  "sections": {
    "settings":     { "general": { "onLaunch": "restore" }, "appearance": { "fontSize": 14 } },
    "keymap":       [ { "context": "Workspace", "bindings": { "cmd-t": "workspace::NewTab" } } ],
    "themes":       { "Nord": { "base": "dark", "colors": { "accent": "#88C0D0" } } },
    "groupPresets": [ { "name": "Backend", "color": "green", "folder": "~/Work/api" } ],
    "claudePanel":  { "position": "right", "sections": ["context", "timeline", "usage"] },
    "claudeFiles":  { "themes/agcli.json": { "base": "dark", "overrides": {} }, "keybindings.json": { "bindings": [] } },
    "layout":       { "groups": [], "tabs": [], "shown": [] }
  }
}
```
Rules:
- `formatVersion` is an integer and changes only for incompatible changes. A reader accepts files with `formatVersion ≤` its own. A newer one is refused with "This file was made by a newer AgCLI (format N). Update AgCLI to import it."
- Additive changes keep the version, and readers skip unknown keys (listed in the preview).
- `machine` is empty by default; the export dialog has an optional field for a label.
- Paths under the home folder are written as `~/…`.

### 11.6 New dependencies

| Crate | Version | Why |
|---|---|---|
| `schemars` | 1.2.3 | `settings.schema.json` |
| `similar` | 3.3.0 | diff previews (Claude files, import) |
| `zstd` | 0.14.5 | compressed history blocks (P8) |
| `base64` | 0.23.1 | OSC 7501 `title`/`msg` |
| `serde_json` feature `preserve_order` | (existing 1.0.157) | keep key order when editing JSON |

No network crates. Each one is checked with `cargo tree` for surprises when added.

### 11.7 Risks and de-risking

| Risk | De-risk |
|---|---|
| Per-glyph paint cost on a maximised window (4 big panels) | P0 runs the bench at maximised size first. Fallback: skip shaping for plain-ASCII runs by painting cached glyphs per cell, and cache `ShapedLine` per row hash across frames |
| Launch / focus-change main-thread spikes (25–45 ms) | P0 profiles them with signposts (likely font loading and the first shaping); preload fonts and shape on startup |
| alacritty has no hook for rows leaving history | P8 spike first: (a) the no-fork route, keeping alacritty history at 2H and moving its oldest H rows to our store with `update_history` (cost measured); (b) if too slow, vendor `alacritty_terminal` with a one-function hook (pinned, Apache-2.0) |
| OSC 7501 usage by Claude Code undocumented | P7 starts with a PTY capture of `claude` under a temp `CLAUDE_CONFIG_DIR`, answering `7501;?` |
| Transcript format changes | Version-gated adapter; unknown → hide; fixture tests of real transcript lines (anonymised) |
| Hook timeouts / errors visible to the user | async + bridge self-limit; P9 test with the app closed; `claude --debug` log check |
| Notification permission denied | `notify.rs` already checks; Settings shows "Allow in System Settings" |
| tmux passthrough | Support `ESC P tmux; … ESC \` unwrapping for OSC 9/777/8; document that 7501 under tmux goes through tmux, not us |
| GPUI frame scheduling (inactive windows 30 fps) | Product choice, Q2 |
| Hover card layering | `deferred` + `occlude`; tested with the palette and menus open (it must hide) |
| Writing to `~/.claude` | Every milestone that writes runs first against a temp `CLAUDE_CONFIG_DIR`; you see the diff for your real file before any write |

### 11.8 Performance budgets, benchmark suite and re-measuring

Budgets are the brief's C5 list, measured at 120 Hz and also reported at 60 Hz (by switching the display to 60 Hz):
- frame p99 ≤ 8 ms with 4 tabs streaming;
- no main-thread stall > 16 ms;
- key-to-PTY p99 < 10 ms; key-to-pixel p99 < 25 ms under load;
- `cat` 100 MB about as fast as iTerm2 (baseline 2.39 s) with the window responsive;
- 1M-line history within 10% of a fresh tab;
- memory bounded by the cap and flat after output stops over 1 h of replay;
- idle: 0 frames;
- hover card within 1 frame of its delay, with no dropped frames.

Suite (`cargo xbench`, plus `AgCLI --bench all` for the in-app part):
- **Headless:** vtebench-style throughput (dense, scrolling region, unicode, colour), `cat` 100 MB, `yes | head -n 10000000`, 4-tab contention, 1M-line snapshot / scroll-to-top / search, resize storm, memory per tab.
- **In-app** (signposts + probes in an always-compiled, off-by-default diagnostics layer):
  - 4-panel streaming at the window's size and at maximised size;
  - replay of recorded Claude Code sessions (classic + fullscreen, with sync output) at 1× and max speed into 1 and 4 tabs;
  - vertical ↔ horizontal switching during output;
  - resize storm;
  - synthetic key presses timed to PTY write (key-to-PTY) and to the first frame showing the echo (key-to-pixel);
  - hover card timing.
- Output is `bench/results/<date>.json` (p50/p95/p99, dropped frames, stalls, latency, memory, CPU), compared with the previous baseline. The run fails if a budget is missed or a metric regresses > 10%.
- The replay format (`.vttrec`) is a header (cols, rows, Claude Code version, renderer) plus `(delta_µs: u32, len: u32, bytes)` records, zstd-compressed. Fixtures are in `bench/fixtures/`.
- Every milestone's "done" includes a full suite run, with numbers in its summary.

### 11.9 Milestones (each ends with build, clippy, tests, `cargo xbench`, `--bench all`, a launch, ticked boxes, a commit and a summary; then I wait for your OK)

#### P0: Benchmark harness, pipeline hardening, diagnostics (done 2026-12-14)
- [x] `crates/bench`, run with `cargo xbench` / `cargo xbench app` / `cargo xbench all`; results go to `bench/results/<date>.json` and are compared with the previous run (more than 10% worse, beyond a noise floor, fails)
- [x] Always-built diagnostics layer: frame/stall probes, named work spans (which piece of main-thread work was slow), and the ⌥⌘D overlay (View › Performance Diagnostics) showing FPS, frame graph, stalls, RSS, parse MB/s and grid memory per tab. *Changed:* `os_signpost` is a C macro API that is impractical over FFI, so named spans written into the bench report replace it. Glyph-atlas usage is shown as "managed by GPUI" because GPUI doesn't expose it.
- [x] `--bench stream4|latency|replay|idle [--maximize]` app mode: scripted tabs on a throwaway data folder, synthetic key presses, JSON report, quit
- [x] `VTT_RECORD=<folder>` recorder in the reader thread; `.vttrec` format and `--play` player; a synthetic sync-output fixture is in use until your Claude Code recordings are added to `bench/fixtures/` (hand step)
- [x] Parse slices: each read (≤ 64 KB) is parsed under one lock (p99 0.46 ms, so no extra cap needed). Resize/reflow moved to a resizer thread: the UI call returns in 0.006 ms.
- [x] `TerminalView` is a cached view. A frame waits at most 3 ms for the grid, then redraws the last snapshot. Key encoding uses the last snapshot's modes, and bytes go to the PTY before any grid lock. Thread priorities: the key writer is user-interactive; the reader, resizer and waiter are user-initiated (this removed 12 ms snapshot spikes under load).
- [ ] Launch-time stall (25–45 ms once while the window first opens) is not investigated yet. It is outside every benchmark window (all run after a 3 s warm-up). Carried to P2, which reworks startup for the settings screen.
- Tests: recorder round-trip and bad files; percentile and frame grouping; budget/regression logic; bench key↔write matching; resize test updated for the async reflow. Totals: 164 passing.
- **Result (quiet machine, VM and Rider closed, 120 Hz, `bench/results/2026-12-14-102827.json`):**

| Budget | Result | Limit |
|---|---|---|
| frame work p99, 4 panels 1440×900 / maximised 2056×1290 / replay | 1.29 / 2.39 / 1.08 ms | ≤ 8 ms |
| worst main-thread stall (stream4 / maximised / typing / replay) | 8.9 / 12.1 / 8.6 / 9.3 ms | ≤ 16 ms |
| dropped frames (stream4 / maximised) | 0.1% / 0.3% | < 1% |
| key-to-PTY p99 / key-to-pixel p99, under load | 1.39 / 15.6 ms | < 10 / < 25 ms |
| idle | 0 frames | ~0 |
| `cat` 100 MB / `yes \| head -n 10M` | 0.78 / 5.9 s | iTerm2 2.39 / 10.1 s |
| 4 busy grids copied per frame, p99 | 1.08 ms | ≤ 4 ms |
| 1M-line history vs fresh tab | 1.03× | ≤ 1.10× |
| 1M-line memory / reflow | 4.8 GB / 0.29 s | pending P8 (256 MB / 0.25 s) |

  With the VM and Rider running, rare single stalls of 14–32 ms appeared (p99 still 2–3.6 ms). The profile showed GPUI waiting in `CAMetalLayer nextDrawable` and the OS not scheduling the main thread. Per your choice, budgets are judged on a quiet machine.
- Not measured: 60 Hz (needs the display switched by hand).

#### P1: Settings model (done 2026-12-14)
- [x] `model::settings`: one `Settings` struct with a section per page (`general`, `appearance`, `tabs`, `keyboard`, `notifications`, `claude`, `advanced`), `version: 2`, defaults, ranges (errors name the key, e.g. `appearance.fontSize`). Every setting from Parts A–B is in the model now; later milestones add their controls.
- [x] `migrate`: version 1 (flat, no `version`) → 2. `line_height` in points becomes `lineSpacing` (a multiple of the font size; your 13/20 becomes 1.55, still 20 pt), and `scrollback_lines` becomes the nearest preset. Unknown old keys are kept.
- [x] Descriptor table (label, description, search words, control) for every setting, with a test that each key has exactly one descriptor
- [x] `assets/settings.schema.json` from `schemars`, kept up to date by a test (`UPDATE_SCHEMA=1 cargo test -p model schema` regenerates it). *Changed:* a test instead of an xtask binary, because it can't be forgotten.
- [x] Safe file handling (`settings_watch`):
  - missing file → defaults written;
  - older version → `settings.json.v1.bak`, then the migrated file;
  - broken file → last good settings stay, the problem shows with line and column, and nothing is written until it parses again or you reset;
  - newer version → read-only;
  - unknown keys → kept and listed;
  - writes merge into the existing JSON (order and unknown keys survive) and are atomic;
  - our own writes, and late duplicate watcher events, don't count as edits.
- [x] `settings_watch::update` (apply at once to every window and tab, save after 300 ms) and `reset_all` for P2/P3. Applies `loginShell`, `term`, `confirmCloseRunning`, `bellHidden`, `shellIntegration`, `scrollback` and the font settings today.
- Fixed on the way:
  - Workspaces are found through a registry instead of walking windows. The window doing the change was skipped before.
  - PTY spawns are serialised. On macOS a concurrent fork could inherit `Command::spawn`'s exec-error pipe and hang the spawn forever; it showed up as stuck parallel tests.
  - The terminal view borrows the settings instead of cloning them every frame.
- Tests: 26 new (defaults, round-trip, ranges, presets, migration of your real v1 file shape, unknown keys kept, syntax/type/range errors with line numbers, merge order, atomic write, newer-version read-only, broken file untouched, schema up to date, descriptors complete; UI: broken file keeps last good and blocks saving, update applies and saves while keeping unknown keys, v1 migrated with a backup).
- **Result (`bench/results/2026-12-14-111954.json`):** every budget passes with no regressions.
  - frame p99 1.24 / 2.29 / 1.04 ms (4 panels / maximised / replay);
  - worst stall 2.5–9.1 ms; 0% dropped;
  - key-to-PTY 1.36 ms, key-to-pixel 15.6 ms;
  - `cat` 100 MB 0.80 s, `yes` 5.5 s, 4-grid snapshot p99 1.07 ms, 1M-line ratio 1.03.
- Benchmark fixes:
  - Quick headless metrics are the median of 3 runs.
  - The 1M-line comparison samples both tabs alternately.
  - App scenarios wait for their window to be in front (macOS 14+ won't hand focus to an app while you work in another), retry once, and count as failed if they never get there.
  - Each metric is compared with its latest saved value.
- An A/B run of P0 against P1 on the same machine showed no difference (`cat` 0.86/0.83 vs 0.83/0.82 s). The P0 baseline's 0.784 s was a lucky single run.
- **Done when (hand check):** launching AgCLI migrates your `settings.json` with a `settings.json.v1.bak` copy next to it; breaking the file shows "settings.json is not valid (line N, column M …)" in the status bar, and the file is not overwritten.

#### P2: Settings screen shell + General + Appearance (done 2026-12-14)
- [x] ⌘, / ⚙ / AgCLI › Settings… open Settings in place of the tab area. Esc and "Back to terminal" close it, and so does clicking a tab. The left column (240 px) has search, the seven sections, "Changes save automatically to settings.json" and "Open settings.json". The right column (max 760 px) has the title, description and cards. The search is accent-insensitive and matches labels, descriptions and keywords across pages.
- [x] Controls library (`settings_ui/controls.rs`): switch, segmented, stepper, slider (click or drag), dropdown (scrollable list), row, card, button. Rows come from the descriptor table, and a generic control is picked from each descriptor, so P3 mostly adds page layouts. Each change applies to every window and tab at once and is saved 300 ms later; the toast reads "Saved, applied to N open tabs". If the file is broken, the change isn't saved and the toast says why.
- [x] Problem banner on the Settings screen. A blocking problem offers "Open settings.json" and "Reset to defaults" (asks first; keeps tabs and groups; copies the broken file to `settings.json.broken.bak`).
- [x] General:
  - default shell (menu from `/etc/shells` plus "Default ($SHELL)");
  - login shell;
  - new tabs open in (Home / Group folder / Current folder);
  - on launch (Restore last session / Open one new tab);
  - ask before closing;
  - check for updates: GitHub Releases at most once a day via `/usr/bin/curl` (no network crate, nothing sent about the user). A newer version shows a status-bar link to the release page; it is off in bench mode and with `VTT_NO_UPDATE_CHECK`.
- [x] Appearance:
  - live preview (font, size, spacing, ligatures, cursor shape, theme colours);
  - theme cards Dark / Light / Match macOS plus user themes from `themes/*.json` (base + named colour overrides);
  - font menu (installed monospaced fonts, found on a background thread);
  - size 9–24; line spacing 1.0–2.0; ligatures; cursor shape (sets the grid's default; programs can still change it); blinking cursor (530 ms, focused panel only, pauses while typing, off under Reduce Motion).
- [x] Themes: colours are no longer constants. `theme::Palette` has Dark and Light palettes, the UI reads the active palette, and "Match macOS" follows the system appearance live. Light passes the same contrast tests as Dark (text ≥ 4.5:1 on every surface, ANSI ≥ 4.5:1 on the terminal background, terminal text ≥ 7:1).
- [x] Workspace fix: the window making a change is included in "applied to N tabs" (registry from P1).
- [ ] Launch-time stall (once, while the first window opens) is still not investigated. It is outside every benchmark. Carried to P3.
- Tests: 12 new (theme: both palettes' contrast, overrides by name, hex parsing; appearance: built-in/system/custom palettes, custom theme files; updates: version order, defensive reply parsing, daily throttle; UI: ⌘, opens, search filters, Esc closes; switch/stepper/segmented apply at once and are saved; theme cards switch the palette and the preview shows; unbuilt pages say so and "Back to terminal" works). Totals: 194 passing.
- Regression caught by the benchmark and fixed: snapshots read the shared palette once per cell (4-grid p99 1.07 → 1.75 ms). They now build a colour table once per frame (back to 1.16 ms).
- **Result (`bench/results/2026-12-14-134058.json`, VM and Rider closed):** every budget passes. Frame p99 is 1.25 / 2.29 / 1.04 ms, worst stall 2.6–9.8 ms, 0% dropped, key-to-PTY 1.39 ms, key-to-pixel 15.1 ms, idle 0 frames. Headless: `cat` 0.78 s, `yes` 5.4 s, 4-grid snapshot p99 1.16 ms.
- Bench fixes:
  - The bench turns cursor blink off, because idle must draw nothing.
  - The regression check now treats fewer idle frames as better, skips zero baselines, and leaves stall percentiles to the worst-stall budget.
  - A run with a bad window-focus hand-off was discarded: keys reached the shell 1.3 s late, and the same scenario run alone gave 1.15 ms.
- Checked by hand in the real app with computer use: General page, Appearance page with preview, switching to Light (whole window plus terminal ANSI colours), save toast, blinking cursor. Fixed from that check: the preview showed ligatures while they were off, and the Match macOS card showed only a sliver of its dark half.
- **Done when (hand check):** changing font size or theme in Settings changes every open tab at once and survives a restart.

#### P3: Remaining sections (done 2026-12-14)
- [x] **Tabs & groups**
  - "Tab bar" card: position pictures (Vertical / Horizontal), preview on/off, show output, delay. The rows say their effect arrives with P4/P5, and the choices are saved until then.
  - "Layout" card:
    - most tabs on screen from four thumbnails (applies at once: extra panels go off screen, keeping the focused one; the title bar and status bar show N/max);
    - where ⌘T puts new tabs (end of group / after the focused tab);
    - status icons on tabs;
    - sidebar width 220–400;
    - start collapsed (new windows open with the rail).
  - Group presets editor: colour swatch (click to cycle), name field, folder picker, remove, "+ Add preset". With presets saved, "New group" opens the palette with "Empty group" and the presets; a preset sets the group's name, colour and folder.
- [x] **Keyboard**
  - Option as Meta.
  - Secure Keyboard Entry, now a saved setting kept in step with the app menu item.
  - Shortcut list with every AgCLI shortcut, its keys (⌘⇧ symbols), Change and Reset:
    - Change records the next key press through a keystroke interceptor, so the key never runs its old action.
    - Reserved keys are refused with the reason: ⌘Q, ⌘, , ⌃C/⌃D/⌃Z/⌃\/⌃[/⌃M/⌃I/⌃H, and keys without ⌘/⌃/⌥.
    - Conflicts are refused with the other action's name: same context, or global vs. context.
    - Changes are written atomically to the user `keymap.json` and rebound at once.
- [x] **Notifications**: bell in a hidden tab, Dock bounce (now a switch), "long command finished" for hidden tabs (5–300 s, with exit code and duration in the title), attention icons on collapsed groups (sidebar and rail).
- [x] **Advanced**
  - Scrollback presets (apply to all open tabs). Memory cap: saved, enforced in P8, as the row says.
  - `TERM` (text field, Enter saves, new tabs).
  - Shell integration.
  - Performance diagnostics, one saved setting shared with ⌥⌘D.
  - Settings file: Open / Reveal in Finder / Reset all settings (asks first; tabs, groups and shortcuts are kept).
  - The "Back up and move settings" card says Export/Import arrive with P6.
- [x] Claude Code page: still "arrives later" (P9–P11).
- [x] Model:
  - `Command::NewTab { after }` places a tab right after another (same group only).
  - `Command::SetMaxShown` changes the limit and trims panels.
  - `Session::max_shown` is a setting, not saved with the session.
- [x] Launch-time stall, measured with a new `VTT_DIAGNOSTICS_AT_LAUNCH=1` switch:
  - Our start-up code takes 13–20 ms, about 11 ms of it macOS building the menu bar.
  - The rest of the 45–104 ms stall is GPUI/AppKit creating the window and drawing its first frame. Our first frames cost under 0.3 ms.
  - It happens once while the window appears and is outside every interactive budget. Not fixable on our side; closed.
- Fixed on the way:
  - UI tests saved `keymap.json` into the real data folder, because `data_dir()` ignored the test temp folder. In tests it now always returns a per-process temp folder. The one stray file (`[]`) was removed from your data folder; nothing else there was touched.
  - The nested scroll area around the shortcut list was removed.
- Tests: 12 new (model: placement after a tab, max-shown trimming and clamping; keymap: labels/display, reserved keys, rebind/conflict/reset, user file round trip; notify: headlines; UI: thumbnails trim the layout, presets offered for new groups, recording refuses plain and taken keys, doesn't run the shortcut, saves and works at once, Reset; diagnostics switch). Totals: 206 passing (3 full runs clean).
- **Result (`bench/results/2026-12-14-140240.json`):** every budget passes with no regressions. Frame p99 is 1.24 / 2.33 / 1.05 ms, worst stall 2.4–9.7 ms, dropped frames 0–0.1%, key-to-PTY 1.38 ms, key-to-pixel 15.6 ms. Idle couldn't get the window in front (macOS kept focus with the app in use). Run separately, still inactive, it drew 0 frames; an inactive window draws whenever something changes, at up to 30 fps, so this still shows nothing asked to be drawn.
- **Done when (hand check):** every row in every section works by hand, and rebinding ⌘T to another key works immediately.

#### P4: D1 + D2, count badges and hover previews (sidebar + rail) (done 2026-12-20)
- [x] **D1:**
  - Red pill (`#CF2F37`, white bold; contrast 5.0:1, tested) for the tab count on collapsed group headers and on rail group tiles.
  - On rail tiles, a bell or error now shows as a small dot instead of recolouring the count.
  - The pill has the accessibility role Label and the name "4 tabs" (GPUI 0.3's AccessKit support).
  - The 1–4 on-screen slot numbers are unchanged.
- [x] **D2 hover cards** (sidebar rows and rail tab tiles):
  - **Timing:** the delay comes from Settings (Instant / 0.5 s / 1 s). While a card is open, or within 300 ms of one closing, the next tab's card opens at once.
  - **Hiding:** on leaving the tab, a click (stays hidden until the pointer leaves), sidebar scroll, any key press, and while the palette or a menu is open.
  - **Placement:** to the right of the sidebar or rail at the pointer's row, kept inside the window.
  - **Contents (320 px):** status dot, title and coloured status (Running / Exited N / Needs attention / Exited 0 / Idle); group chip and folder; the last 6 non-empty visible lines in the tab's colours (mono 11 px, cut to width); program and running or idle time; and a hint (On screen / N tabs on screen / ⌘-click to show beside). "Show latest output" off leaves out the lines.
  - **Output lines:** `TerminalCore::try_preview` reads only the visible rows with `try_lock`, so the parser is never blocked; on contention the last lines are reused. No scrollback is copied.
  - **Focus and screen readers:** the card isn't focusable. Tab rows carry an accessibility label (title) and description (status, group, folder, program). The rail's text tooltip is replaced by the card when cards are on.
- [x] **Benchmark scenario `hover`:** four streaming panels while a card opens and closes every 200 ms. New budgets: frame p99 ≤ 8 ms, < 1% dropped, no stall > 16 ms, card drawn ≤ 8.4 ms (one 120 Hz frame) after it is requested.
- Fixed on the way: the intermittent failure seen in P2 was the theme-card test reading the process-wide palette while parallel tests reset it. It now checks the palette its setting selects.
- Tests: 11 new.
  - Hover timing: delay, instant switch, cold after a pause, leave cancels, click suppresses until leave, Instant delay.
  - Preview reader: last non-empty rows with colours, cut to width.
  - Badge contrast.
  - UI: red counts in the sidebar and rail; card after the delay, switches instantly, hidden by a key; cards off.
  - Totals: 217 passing.
- **Result (`bench/results/2026-12-20-103420.json`, VM running):**
  - hover scenario: frame p99 1.23 ms, 0% dropped, worst stall 5.3 ms, and all 50 cards drawn in the first frame after they were due (≤ 7 ms).
  - Every other budget passes, except stream4's dropped frames: 2.5% at 71 fps average, from the window losing focus mid-run (inactive windows draw at 30 fps; focus is checked only at the start and end). Run alone with the window in front: 120 fps, 0 of 2,400 frames dropped, worst stall 3.9 ms.
- Budget changed: "drawn within one frame" is now measured in frames (0 frames late), not as ≤ 8.4 ms. A request that lands while a frame is being drawn correctly shows in the next frame, which can be up to about 12 ms later. One such sample had failed the millisecond version.
- **Done when (hand check):** hovering tabs in the sidebar and rail behaves like Chrome's hover cards, and the bench shows no dropped frames while cards open.

#### P5: D3, horizontal tab strip (done 2026-12-20)
- [x] `TabStrip` under the title bar when Settings › Tabs & groups › Tab position is Horizontal:
  - for each group, a coloured chip (click: collapse/expand; right-click: the group menu, opened below the chip; collapsed: the red count from D1 plus a bell/error mark), then that group's tabs with a 2 px underline in the group colour;
  - a divider, the ungrouped tabs, then New tab (+) and Search (opens the palette).
- [x] Tabs:
  - status dot (follows "status icons"), title with ellipsis, slot number when more than one tab is on screen;
  - ✕ shown on hover and always on the focused tab (asks first if a program runs);
  - the focused tab's background is the terminal background, so it joins the panel below;
  - ⌘-click shows beside; right-click opens the tab menu.
- [x] Sizing: tabs share the width between 200 and 76 px (`tab_width`, unit-tested). Past that the strip scrolls with ‹ › arrows and the mouse wheel (vertical wheel → sideways), and the focused tab is scrolled into view when it changes.
- [x] Drag and drop in the strip:
  - reorder tabs (left/right half picks before/after);
  - drop a tab on a chip to add it to that group;
  - reorder groups by dragging chips;
  - drop at the end to make a tab ungrouped.
- [x] Hover cards open below strip tabs (`Anchor::Below`, flipped above near the bottom edge).
- [x] Live switching: the workspace just draws the strip instead of the sidebar, so tabs, groups, order, focus and the on-screen layout are untouched. The sidebar's collapsed/expanded state is kept and comes back on switching back. The sidebar button is hidden and ⌘B does nothing in horizontal mode. ⌘1–9, ⌥1–9, the palette and every tab command work the same in both layouts.
- [x] Benchmark scenario `switch`: four streaming panels while the tab bar flips layout every 500 ms. Budgets: frame p99 ≤ 8 ms, < 1% dropped, no stall > 16 ms.
- [x] The Settings notes for the hover settings (P4) and tab position (now "switches at once") were updated.
- Tests: 5 new.
  - Width math: full width, shared, just above the minimum, scrolls past it.
  - UI: switching keeps every tab, the focus and the layout, hides the sidebar and its button, and restores the rail.
  - UI: 25 tabs make the strip scroll, with the focused tab in view and at least 76 px wide.
  - UI: dropping a tab on a chip adds it to the group; clicking the chip collapses it and shows the red count.
  - Totals: 221 passing.
- **Result (`bench/results/2026-12-20-104942.json`, VM at 60% CPU):**
  - switch scenario: frame p99 1.33 ms, 0.4% dropped, worst stall 14.5 ms.
  - Every other budget passes, except one hover-scenario stall of 16.4 ms (one sample of 7,226; our longest work span 0.48 ms). Run alone: worst stall 10.7 ms, 1 frame dropped, all cards 0 frames late.
  - The card's millisecond times left the regression check, because they depend on where in the refresh a request lands; the frames-late budget covers the card.
- Checked by hand in the real app with computer use:
  - switching to Horizontal from Settings;
  - the strip with slot numbers, ✕, New tab and Search;
  - hover card below a strip tab;
  - focused tab and panels without a sidebar.

  ⌘D sent by the computer-use tool took focus away from the app. Clicking the title-bar Show beside button works, and ⌘D is covered by the UI tests.
- **Done when (hand check):** with 20+ tabs the strip shrinks, then scrolls, and switching modes during heavy output keeps everything and passes the bench.

#### P6: D4, export/import (done 2026-12-20, waiting for the in-app benchmark)
- [x] `model::vttconfig` (pure, the format of §11.5):
  - `export` covers the chosen sections, writes home paths as `~/…`, and scrubs secrets by key name (token/secret/password/apiKey/auth/credential/bearer/cookie…) and by value (`sk-`, `ghp_`, `xox`, `AKIA`, `AIza`, JWTs, PEM blocks, long high-entropy strings).
  - `parse` validates everything before the preview:
    - JSON, format, `formatVersion` (newer is refused with the planned message), and size ≤ 5 MB;
    - each section against the real types and ranges;
    - theme names can't contain paths.
  - `plan` lists per-section changes as "label: old → new" (labels from the descriptor table), with conflicts and newer-version keys.
  - `apply` builds the new state in memory (Merge / Replace) and fails without changing anything.
- [x] Export panel:
  - sections with description and size ("Nothing to export" when empty, e.g. Claude Code files until P11);
  - Settings, Shortcuts, Themes, Presets and Claude panel on by default; Claude files and Layout off;
  - optional machine label (empty by default);
  - the "never included" note;
  - a native save panel with `vtt-settings-<date>.vttconfig`;
  - a toast that says how many values were left out as possible secrets.
- [x] Import:
  - opened from Settings › Advanced › Import…, by dropping a `.vttconfig` on any window, or by double-clicking it in Finder (`CFBundleDocumentTypes` + an exported UTI in Info.plist; `on_open_urls` previews it in the front window);
  - header: file, date, app version, machine; "Choose another file";
  - Merge / Replace;
  - one row per section with a checkbox and summary ("5 changes", "+2 new", "Already the same", disabled when there's nothing to change), expandable into every change, plus conflict lines and newer-version keys;
  - a broken or hostile file shows its error and changes nothing.
- [x] Backup first (`import-backups/<time>/` with a manifest of which files existed), then write keymap → themes → settings, with a rollback from the backup on any write error. The toast says "Imported N sections from <file>", and Advanced offers "Undo last import", which restores those exact bytes, deletes files the import created and removes themes it added.
- [x] Layout imports open in a new window with fresh ids (`Session::with_new_ids`); nothing existing is closed.
- [x] Claude Code files: the section exists, but AgCLI manages no files in `~/.claude` until P11, so it shows "Nothing to export". P11 routes its imports through the preview/backup/undo flow of B4.
- Tests: 12 new.
  - Model: round trip identical; merge keeps other values and replace resets the section; conflicts (shortcut taken, preset renamed "(imported)"); unknown keys skipped and listed; newer format, broken, out-of-range, path-escaping and oversized files refused; secrets never exported; summaries; new session ids.
  - UI: export → reset → import (Replace) gives back the same settings, presets, shortcut and theme; Undo restores the clean files byte for byte; a broken file shows its error with no preview and no change.
  - Backup/restore removes created files and themes; civil dates.
  - Totals: 233 passing.
- Fixed on the way: backup and restore use the settings file's real path, not `<data>/settings.json`. They differed in tests and would differ with a custom settings path.
- Headless benchmarks: every enforced budget passes. The pending 1M-line reflow (alacritty's code, replaced in P8) ranged 0.26–0.46 s across runs with the VM busy.
- **Done when (hand check):** exporting, resetting all settings and importing gives back the same settings, shortcuts, themes and presets, and undo restores the state from before the import.

#### P7: B1, Claude detection and terminal-level support (built 2026-12-20; in-app benchmark pending)
- [x] First: a PTY capture of real `claude` to record which 7501 states, DECRQM and kitty queries it sends; written into this plan (2026-12-20). The startup probes ran under a temporary `CLAUDE_CONFIG_DIR`; the session states ran under your real `~/.claude`, at your choice, because a fresh folder can't sign in.
- Capture results (Claude Code 2.1.345, a PTY harness with `TERM_PROGRAM=VerticalTabTerminal` that answers queries the way a terminal would, throwaway `CLAUDE_CONFIG_DIR`):
  - **Startup, in this order, all within 4 ms:**
    - `CSI ?2004h` (bracketed paste), `CSI ?2031h` (colour-scheme change reports) and `CSI ?1004h` (focus events);
    - `OSC 11;?` (background colour);
    - `CSI c` (DA1), `CSI >0q` (XTVERSION), `CSI ?u` (kitty flags query) and `OSC 7501;?`, then a second DA1 as the sentinel;
    - `CSI <u` (pop kitty flags), `CSI >5u` (push kitty flags 1+4: disambiguate + report alternate keys) and `CSI >4;2m` (xterm modifyOtherKeys 2);
    - `CSI ?2026$p` (DECRQM synchronized output), `CSI 16t` (cell size in pixels), `CSI ?1016$p` (SGR pixel mouse) and a final DA1.
  - The pop/push/modifyOtherKeys group is sent again whenever the prompt takes input (seen after the first Enter in onboarding).
  - OSC 8 hyperlinks are used for links (the sign-in URL).
  - The binary also contains the strings `7501;state=clear`, "probe: no reply to OSC 7501 ; ?", "CSI ? u flags=", "DECRPM 2026 status=", "DECRPM 1016 status=", a tmux passthrough probe and a graphics probe. So it decides on 7501, kitty keys, sync output and pixel mouse from the replies it gets.
  - **What `alacritty_terminal` 0.26 answers in AgCLI today** (from its source and our `term::core` config):
    - DA1 (`CSI ?6c`): yes.
    - DECRQM 2026: yes.
    - OSC 11: yes, through our `ColorRequest` handler.
    - `CSI 14t`/`18t`: yes. **`CSI 16t`: no** (unhandled).
    - **XTVERSION: no.**
    - **`CSI ?u`: no**, because we build `Term` with `kitty_keyboard: false`. Push and pop are ignored too, so Claude Code sees no kitty support and Shift+Enter arrives as a plain CR.
    - **`OSC 7501;?`: no**, so Claude Code currently concludes we don't support 7501. This makes the query reply a must-have, not a nice-to-have.
    - **DECRQM 1016: reported as "not recognised".**
    - modifyOtherKeys: ignored.
  - Consequences for this milestone:
    - Answer `OSC 7501;?` from the OSC scanner before the sentinel DA1 is processed. The scanner runs before the parser on the same bytes, so ordering holds.
    - Turn on `kitty_keyboard` and encode keys under flags 1 and 4 (with Super), so Shift+Enter and ⌘ bindings reach Claude Code.
    - Answer XTVERSION with `AgCLI <version>` and `CSI 16t` with the real cell size (both cheap).
    - Leave DECRQM 1016 and modifyOtherKeys out: kitty flags cover keys, and Claude Code falls back to cell-based SGR mouse.
  - **Reports during a session** (your real `~/.claude`, `--model haiku`, a scratch folder; captured 2026-12-20). Claude Code only reports once the query reply has the spec's shape `OSC 7501;?:states=…:kinds=…`. A reply without the leading `?:` was treated as no support, and it showed its ✳ glyph in the title instead.
    - Start: `state=idle:app=claude-code`.
    - Prompt sent: `state=working:app=claude-code`, then `state=working:…:msg=<base64>` with a short summary ("Writing hello.txt").
    - Permission prompt: `state=blocked:app=claude-code:kind=permission:msg=<base64 "approve Bash: touch world.txt && ls -l world.txt">`.
    - Denied with Esc: `state=idle`. Turn finished: `state=done` (it stays until the next prompt sends `working`).
    - Every report goes to the root record (no `id`, no `progress`, no `title`). No OSC 9, OSC 777 or bare BEL was sent, which matches `preferredNotifChannel: auto` giving an unknown terminal nothing.
    - With 7501 supported, Claude Code drops the status glyph from its OSC 0 title ("Claude Code", then a generated session name).
  - **Decisions from the capture:**
    - "Needs you" = `blocked`. Its notification uses `msg` as the body, for example "approve Bash: …".
    - "Done" notifications fire on `working → done` for a tab that is off screen.
    - Display priority stays blocked > error > working > done > idle (E4). Bell sits between error and working.
    - `base64` is decoded by a 20-line function in `term::program_status`, so the planned `base64` crate (§11.6) is not added.
- [x] Foreground process + argv detection → Claude badge (sidebar rows)
- [x] OSC 7501 parser + records + query reply + status priority; OSC 9 / 777 / BEL → notifications when the tab is off screen; clicking a notification shows that tab
- [x] Kitty keyboard protocol (flags push/pop/query, Shift+Enter, Super), tmux `allow-passthrough` unwrapping (notifications, 7501 and queries; OSC 8 links inside tmux rely on tmux's own support)
  - `alacritty_terminal` 0.26 panics after 4096 pushes without a pop (it trims the title stack by mistake). The reader empties the keyboard stack before that, keeping the flags in use.
- [x] OSC 8 hyperlinks and Cmd-click on file paths (open in the default app, `file:line` → `$VISUAL`/`$EDITOR` if set). Terminal editors open in a new tab; GUI editors are started directly. OSC 8 allows `http`, `https`, `mailto` and `file` only.
- [x] Collapsed groups show "needs you" (sidebar, rail, strip). Errors and "needs you" are no longer covered by a bell (E4).
- Tests: 7501 parser against the spec's limits and bad input; priority table; kitty encoding table; OSC 8 spans; notifications only for hidden tabs
- **Done when:** with no integration set up, a claude tab shows working / needs you / done in the sidebar, and a hidden claude tab that needs you posts a notification that opens it.
- **Result (2026-12-20):**
  - Build, clippy and all 266 tests pass. Every enforced headless budget passes.
  - `reflow_1m_s` (not enforced until P8) varied from 0.31 to 0.65 s on a busy machine. A side-by-side run of the code before P7 varied the same way.
  - Checked in the dev app with a real `claude` (2.1.353): working, needs you and done in the sidebar; arrows, letters, Backspace and Shift+Enter; macOS accepted the notification when the hidden tab needed permission.
  - Opening the tab from a notification is covered by a headless test only. Clicking a real banner, ⌘ keys inside Claude, held letters, IME and ⌘-click on links still need a hand check.
  - Pending: `cargo xbench app`, with your OK.

#### P8: Scrollback at scale (C3)
- [ ] Spike: capturing rows that leave history (no fork vs vendoring), with numbers
- [ ] `CompactHistory`: logical lines + style runs, about 100 bytes per line; zstd blocks past the memory cap spill to a per-tab temp file (deleted on close)
- [ ] Scrolling past alacritty's window reads from the store; selection and copy across both tiers run off-thread
- [ ] Background incremental reflow (visible rows first); ⌘F search on a background thread, streaming and cancellable
- [ ] Large paste: chunked writes off the main thread, bracketed paste, a cancel bar for pastes > 1 MB
- Tests: store round-trip (styles, wide characters, wrapped lines); memory cap honoured; reflow correctness vs alacritty; search finds matches in both tiers; cancel works
- **Done when:** 1M lines use ≤ the cap (default 256 MB per tab, Q6), scrolling to the top, ⌘F and resizing never freeze, and the 1M-line budget holds.

#### P9: B2, integration setup
- [ ] `agcli-bridge` (hook + statusline modes), bundled in the app; per-app socket listener; event → tab matching
- [ ] Settings › Claude Code › Integration card: status (Not set up / Connected / Needs update / Waiting for workspace trust), Set up (diff preview → backup → write → verify), Remove (exact restore)
- [ ] First run against a temp `CLAUDE_CONFIG_DIR`; then show you the diff for your real file before writing it
- Tests: patch/ledger/remove property tests (random user edits in between); byte-identical restore; bridge with the app closed: exit 0, no output, < 50 ms; statusline chaining passes the output through unchanged
- **Done when:** Set up then Remove leaves your `settings.json` byte-identical to the backup, and quitting AgCLI mid-session causes no hook errors in claude.

#### P10: B3, Claude panel
- [ ] Panel (right / bottom / off, 360 px, ⇧⌘J, title-bar button, auto-open) with a header (model, effort, activity, session name, ⚙, ✕)
- [ ] Sections: Context (status-line totals, estimated split, /compact nudge), Thinking & tools (virtualized timeline, bounded turns, lazy older turns), Usage & limits, Tools, Skills & MCP, Subagents
- [ ] Settings: position, auto-open, section order/visibility (up/down + drag), thinking mode, inputs/results, context and usage warnings, notify, ctx badge, status bar item, privacy note
- [ ] Transcript tailer + adapter; ≤ 10 Hz redraws
- Tests: `ClaudeState` reducer from recorded hook/statusline fixtures; adapter rejects unknown shapes (shows "not available"); timeline virtualization (only visible items built); redraw limiter
- **Done when:** in a real session the panel's context %, cost and limits match `/context` and `/usage`, and the replay bench with the panel open still passes.

#### P11: B4, Claude Code appearance and keys
- [ ] Theme sync (palette → tokens, `themes/agcli-<theme>.json`, `theme: custom:…`, re-sync on our theme change if turned on)
- [ ] Spinner verbs (append/replace) + tips on/off; output style picker + "New style…" template; renderer (`tui`), mouse, scroll speed; `maxProseWidth`
- [ ] Keybindings editor for `keybindings.json` with the recorder, reserved keys and conflicts vs our shortcuts
- [ ] Every write goes through E6; project/managed overrides are shown, not overwritten
- Tests: generated theme validates against the token list; keybindings round-trip and validation; override detection
- **Done when:** the synced theme appears in `/theme`, and a keybinding edit works in a running claude session.

#### P12: B5 (brainstorm only)
- [ ] A written trade-off note on a Claude Code mod showing a compact panel (permissions, version ≥ 2.1.287, org blocking, maintenance). No code without your go-ahead.

### 11.10 Answered questions (2026-12-14)

1. **Updates:** the code is pushed to `github.com/liamdo12/AgCLI` (public), and releases are published as **GitHub Releases** there. "Check for updates automatically" (P2) asks the public Releases API (`/repos/liamdo12/AgCLI/releases/latest`, no token, at most once a day) and compares versions. If a newer version exists, it shows a notice with a link to the release page and never downloads anything by itself. `scripts/release.sh` builds the universal bundle, zips it and creates the release with `gh`. Until a Developer ID certificate exists, release builds are signed with the development certificate, and the release notes say so (macOS Gatekeeper will warn on other Macs).
2. **Unfocused windows:** keep GPUI's 30 fps. Budgets are measured on the focused window.
3. **Notifications:** yes. Integration setup also offers `preferredNotifChannel: "iterm2"` in the diff (undoable).
4. **Replay recordings:** yes, recorded locally and kept out of git. **In-app benchmarks need a visible window in front** (macOS stops drawing hidden windows), so they can't run on another desktop without taking it over. Before every in-app benchmark run I say so first and say how long it takes (about 1–3 min). Headless benchmarks need no screen.
5. **Machine label:** empty by default.
6. **Memory cap:** 256 MB per tab.
7. **Vendoring `alacritty_terminal`:** allowed if P8's spike needs it.

---

## 12. Handoff: where the work stands (updated 2026-12-20)

Read this first if you are picking the project up. Details for each milestone are in §11.9.

### Status

| Milestone | State | Commit |
|---|---|---|
| M0–M7 (first build) | Done, pushed | `94cfe63` and earlier |
| P0 benchmark harness, diagnostics, non-blocking render path | Done, pushed | `4685351` |
| P1 settings model (versioned, migration, safe file handling) | Done, pushed | `6ef38ef`, `e4652d2` |
| P2 Settings screen, General + Appearance, light theme | Done, pushed | `421dede`, `e0ad9c8` |
| P3 Tabs & groups, Keyboard, Notifications, Advanced pages | Done, pushed | `88fec1f`, `e99fb76` |
| P4 red count badges and tab hover cards | Done, pushed | `da469dd`, `3026dcc` |
| P5 horizontal tab strip | Done, pushed | `d11311d`, `8ba206f` |
| P6 `.vttconfig` export/import | Done and committed locally, **not pushed** | `b21cabd` |
| P7 Claude detection, OSC 7501, kitty keys, links | Built and committed locally, **not pushed**; in-app benchmark pending | see `git log` |
| P8–P11 (Claude Code: scrollback at scale, integration, panel, appearance and keys) | Not started | — |
| P12 (Claude Code mod) | Brainstorm only; needs the user's go-ahead before any code | — |

- Build, clippy (`-D warnings`) and all 266 tests pass with P7.
- The headless benchmarks pass every enforced budget.
- The two scrollback budgets are "pending P8" by design: 1M lines use about 4.8 GB, and the reflow takes 0.26–0.46 s.

### Next steps, in order

1. **Finish P6 and P7.** Run `cargo xbench app`, which takes over the front window for about 3.5 minutes. Before running it:
   - tell the user and get their OK;
   - ask them to close their VM and Rider and not touch the keyboard or mouse.

   If every budget passes, record the result in P6 and P7, commit, and `git push origin main`. The user approves pushing each milestone after it passes; don't push without that.
2. **P7 hand checks** listed in its result (§11.9).
3. **P8–P11**, as listed in §11.9. Before any milestone that writes to `~/.claude` (P9, P11):
   - test against a temporary `CLAUDE_CONFIG_DIR` first;
   - show the user the diff for their real file;
   - get their approval before writing it.
4. **P12:** a brainstorm note only.

### How to work in this repo (the user's rules)

- **One milestone at a time.** At the end of each:
  - build, clippy `-D warnings`, and `cargo test --workspace`;
  - `cargo xbench headless`, then `cargo xbench app` with the user's OK (see above);
  - a launch or visual check;
  - tick PLAN.md and commit locally with a conventional message ending in the attribution line;
  - give the user a short summary and wait for their OK to push.

  After pushing, continue straight to the next milestone.
- **A milestone isn't done if a benchmark misses its budget.** Stall budgets are judged on a quiet machine. With the VM or Rider running, rare 14–32 ms stalls come from macOS and GPUI (`CAMetalLayer nextDrawable`), not our code.
  - If one appears, check the `spans` in `~/Library/Caches/AgCLI/bench-fixtures/report-<scenario>.json`. Our work stays under about 1 ms.
  - Re-run that scenario alone: `vertical-tab-terminal --bench <name> --fixtures <dir> --out <file> --seconds 20`.
- **Window focus.** macOS 14+ won't give a launched app focus while the user is active elsewhere. The bench waits for focus, retries once, and counts a scenario that never got focus as failed. A window that loses focus mid-run shows about 70 fps and dropped frames; re-run that scenario alone.
- **Plan changes.** If an API or doc doesn't match the plan, stop, update PLAN.md with the reason, and tell the user before continuing.

### Pitfalls found the hard way

- **Blocked shell words.** Hooks block shell commands that mention `target` or `dist`. Use `cargo run` or `cargo xbench`, `cargo metadata` to find the target folder, and `scripts/dev-bundle.sh --open` for a signed dev app on a throwaway data folder.
- **Stopping a test app.** Never `pkill` by the app's binary name: it could kill the user's own AgCLI, and auto mode refuses it. Quit through the app menu with computer use, or kill the exact PID found by its throwaway `VTT_DATA_DIR`.
- **Computer use.**
  - The dev bundle (`dev.verticaltabterminal.app`) gets the full tier.
  - ⌘D sent by the tool makes the app lose focus; click the title-bar button instead.
  - Pass `click_method` `app_post` or `sky_click`. The tool's `auto` click closed our window in every try, most likely by pressing the native close button through accessibility.
  - A crash dialog from another app (for example Warp's zsh) can steal focus; leave it alone.
- **Tests and the real data folder.** Unit tests must never touch it. `store::data_dir()` returns a per-process temporary folder under `#[cfg(test)]`; keep it that way. One test once wrote `keymap.json` into the user's folder, and it was removed.
- **The process-wide palette.** `theme::palette()` is shared by the whole process, so tests must not assert on it: parallel tests change it. Assert on the palette a setting selects instead.
- **Process spawns.** PTY spawns are serialised (`term::spawn_lock()`). Any other `Command::spawn` should hold the lock too, or a concurrent fork can inherit std's exec pipe on macOS and hang.
- **Scripted edits.** `cargo fmt` rewraps long lines, so later exact-match edits fail silently unless the script asserts that the old text is present.
- **The user's settings file** is `~/Library/Application Support/VerticalTabTerminal/settings.json`. It stays at version 1 until they launch a P1+ build, which migrates it and keeps a `.v1.bak` copy.

### Where things live

| Area | Files |
|---|---|
| Settings model, migration, descriptors, schema | `crates/model/src/settings/`, `assets/settings.schema.json` |
| Export/import format | `crates/model/src/vttconfig.rs`; UI in `crates/ui/src/import_export.rs` and `crates/ui/src/settings_ui/transfer.rs` |
| Settings screen | `crates/ui/src/settings_ui/` (`mod.rs`, `controls.rs`, `pages.rs`, `editors.rs`, `transfer.rs`) |
| Settings file watching and saving | `crates/ui/src/settings_watch.rs`, `crates/ui/src/settings.rs` |
| Themes | `crates/theme/src/lib.rs` (palettes), `crates/ui/src/appearance.rs` |
| Tab bar | `crates/ui/src/sidebar.rs`, `rail.rs`, `tab_strip.rs`, `hover_card.rs`, `count_badge.rs` |
| Shortcuts | `crates/ui/src/keymap.rs`, `assets/keymap.json` |
| Terminal core (PTY, threads, preview, recording) | `crates/term/src/core.rs`, `preview.rs`, `record.rs`, `snapshot.rs` |
| Benchmarks and budgets | `crates/bench/` (`cargo xbench`), `crates/ui/src/bench.rs` (`--bench`), `crates/ui/src/diagnostics.rs`; results in `bench/results/` |
| Research | `plans/reports/researcher-261214-0920-claude-code-docs.md`, `plans/reports/researcher-261214-0920-terminal-render-survey.md` |
