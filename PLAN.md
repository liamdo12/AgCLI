# Vertical Tab Terminal — Plan

Status: **M7 implemented, waiting for your hand test and OK** (M0–M6 done). All gaps in §8 are closed. Plan approved 2026-12-11.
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

