# AgCLI

AgCLI (built from the "Vertical Tab Terminal" plan) is a native macOS terminal written in Rust with tabs only in a vertical sidebar, Chrome-style
tab groups, and up to four tabs tiled on screen. See [PLAN.md](PLAN.md) for the design,
milestones and progress.

## Pinned versions

- **GPUI** `=0.3.0` from crates.io: the official release of
  [zed-industries/gpui](https://github.com/zed-industries/gpui), tag `v0.3.0`,
  commit `531fd5df2f7fb9c6f8406f885c5254dfa5755ba9`. GPUI is pre-1.0, so upgrades are
  deliberate and committed with `Cargo.lock`.
- **alacritty_terminal** `=0.26.0` for the terminal grid and parser.
- **Rust** `1.100.0` (pinned in `rust-toolchain.toml`).

## Requirements

- macOS 13 or later (Apple Silicon or Intel).
- **Full Xcode**, not only the Command Line Tools: GPUI compiles its Metal shaders at build
  time. With Xcode 26 or later, also install the Metal Toolchain once:
  `xcodebuild -downloadComponent MetalToolchain`.
- [rustup](https://rustup.rs). The toolchain and both Apple targets install automatically
  from `rust-toolchain.toml`.

## Build and run

```sh
cargo run -p app            # debug build
cargo run -p app --release  # release build
cargo test                  # unit and PTY integration tests
cargo clippy --all-targets -- -D warnings
```

Set `RUST_LOG=debug` for more logging. Logs also go to
`~/Library/Logs/VerticalTabTerminal/vtt.log`, including panics.

To try a development `.app` (ad-hoc signed and registered with LaunchServices) on a
throwaway session, run `scripts/dev-bundle.sh --open`; remove it with
`scripts/dev-bundle.sh --clean`. Setting `VTT_DATA_DIR` points any run at another data
folder, so the real session is never touched.

## Bundle a universal app

```sh
scripts/bundle-macos.sh
```

This builds Apple Silicon and Intel binaries, joins them with `lipo`, and writes
`dist/AgCLI.app` (Info.plist from `packaging/Info.plist.in`: bundle id
`dev.verticaltabterminal.app`, macOS 13.0 or later, Retina; icon from
`packaging/icon-1024.png`, drawn by `scripts/make-icon.py`). Signing (shared with
`scripts/dev-bundle.sh` through `scripts/signing.sh`):

- `VTT_SIGN_IDENTITY="Developer ID Application: …"` signs with the Hardened Runtime.
- `VTT_NOTARY_PROFILE=<profile>` also notarises and staples, using a keychain profile
  made with `xcrun notarytool store-credentials`.
- Otherwise your Apple Development certificate is used if you have one (Xcode creates
  it), else ad-hoc.

Why it matters: macOS remembers folder permissions (Downloads, Desktop, Documents) per
code signature. An ad-hoc signature changes with every rebuild, so macOS asks again each
time; a certificate keeps the app's identity, so one approval lasts. The request comes
from your shell's startup files touching those folders (for example a tool installed in
`~/Downloads` and added to `PATH`), which every terminal app has to be allowed once.

macOS shows bell notifications only for apps run from a bundle.

## Performance benchmarks

```sh
cargo xbench          # headless: parser, PTY throughput, 4-tab snapshot cost, 1M-line history
cargo xbench app      # in-app scenarios; each opens an AgCLI window in front for ~20 s
cargo xbench all      # both
```

Budgets live in `crates/bench/src/budgets.rs` (see PLAN.md §11.8). Results are saved to
`bench/results/<date>.json`; a run fails if a budget is missed or a metric is more than 10%
worse than the previous saved run. Fixture files (about 330 MB) are generated once in
`~/Library/Caches/AgCLI/bench-fixtures`.

- **⌥⌘D** (View › Performance Diagnostics) shows FPS, frame times, main-thread stalls, memory
  and parse speed per tab.
- `VTT_RECORD=<folder>` makes every new tab record its output with timings as a `.vttrec` file.
  Put recordings in `bench/fixtures/` to use them for the replay benchmark. They contain
  whatever was on screen, so keep personal sessions out of git.

## Releases

Releases are published as [GitHub Releases](https://github.com/liamdo12/AgCLI/releases).
To make one, bump `version` in `Cargo.toml`, commit and push `main`, then run:

```sh
scripts/release.sh            # builds the universal app, zips it, creates the v<version> release
scripts/release.sh --dry-run  # builds and zips only
```

It refuses to run with uncommitted changes, off `main`, before `main` is pushed, or when the
tag already exists. Signing follows `bundle-macos.sh`; without a Developer ID the release
notes tell users how to open an app that is not notarised.

## Files and settings

Everything lives in `~/Library/Application Support/VerticalTabTerminal/`:

- `settings.json`: every setting, with its default, written on first launch.
  - **Settings screen:** ⌘, (or ⚙ in the title bar, or AgCLI › Settings…) opens it in
    place of the terminals. Search by name or keyword. Every change applies at once to
    all open tabs and is saved within a second. Esc or "Back to terminal" closes it.
  - **File format:** a section per Settings page:
    `{ "version": 2, "general": {…}, "appearance": {…}, "tabs": {…}, "keyboard": {…},
    "notifications": {…}, "claude": {…}, "advanced": {…} }`. Every key, its type and its
    allowed values are in `assets/settings.schema.json`. Editing the file by hand applies
    on save too.
  - **Mistakes:** a mistake keeps the previous settings and shows the problem with its line
    number in the status bar and on the Settings screen, where "Reset to defaults" copies
    the broken file to `settings.json.broken.bak` first. The app never writes over a broken
    file, and keeps keys it doesn't know.
  - **Upgrades:** files from the first version are upgraded once, with the original saved as
    `settings.json.v1.bak`.
- `themes/<name>.json` (optional): your own themes, listed on the Appearance page as
  `custom:<name>`. A theme starts from `"base": "dark"` or `"light"` and overrides colours
  by name, for example
  `{ "base": "dark", "colors": { "accent": "#88C0D0", "terminal.background": "#2E3440" } }`.
  The names are `bg.app`, `bg.chrome`, `bg.sidebar`, `bg.input`, `bg.popover`,
  `selection.*`, `border.*`, `text.primary|secondary|muted|faint`, `status.*`, `accent`,
  `terminal.foreground|background|cursor|selection` and `terminal.ansi.0`–`15`.
- `.vttconfig` files: Settings › Advanced › "Back up and move settings".
  - **Export** writes the sections you pick (settings, shortcuts, themes, presets, Claude panel settings, and optionally the window's tabs) to one JSON file. Home paths are written as `~/…`, and anything that looks like a key or token is left out.
  - **Import** comes from the same card, by dropping a file on the window, or by double-clicking it in Finder (bundled app). It validates the whole file first, then shows every change (Merge or Replace, conflicts, keys from newer versions) before anything changes.
  - `import-backups/` keeps a copy of your files from before each import; "Undo last import" restores them exactly.
- `update-check.json`: when "Check for updates automatically" is on, AgCLI asks GitHub for
  the latest release at most once a day. The request goes to api.github.com through
  macOS's `curl` and sends nothing about you. A newer release shows a link in the status
  bar; nothing is downloaded.
- `keymap.json` (optional): your shortcut changes, written by Settings › Keyboard (Change
  records the next key press; Reset undoes it) or by hand. It uses the same format as
  `assets/keymap.json`: entries replace the default for that keystroke and context, and
  `null` removes one. Keys that programs need (⌃C, ⌃D, ⌃Z…), ⌘Q, ⌘, and keys without ⌘, ⌃
  or ⌥ can't be used, and a key already used by another action is refused.
- `session.json`: windows, groups, tabs, layout. Written atomically; the previous version
  is kept as `session.json.bak`.
- `shell-integration/`: scripts for zsh, bash and fish that report prompts, exit codes
  and the current folder. They are injected when a tab starts (zsh through `ZDOTDIR`,
  bash through `--rcfile`, fish through `XDG_DATA_DIRS`); your own dotfiles are read as
  usual and never edited. Set `"advanced": { "shellIntegration": false }` to turn this off.

## Layout

```
crates/app     binary: startup, fonts, logging
crates/model   pure session model and reducers (no GPUI)
crates/term    PTY, alacritty_terminal grid, OSC 7/133 scanning, input encoding,
               status detection, shell integration, links
crates/ui      GPUI views: workspace, sidebar, rail, panels, palette, menus, settings
crates/theme   design tokens
assets/        fonts (SIL Open Font License 1.1), icons, keymap, shell integration
packaging/     Info.plist template and app icon
scripts/       dev-bundle.sh, bundle-macos.sh, release.sh, signing.sh, make-icon.py
```

## License

Code: Apache-2.0. Fonts: SIL Open Font License 1.1 (see `assets/fonts/*/OFL.txt`).
