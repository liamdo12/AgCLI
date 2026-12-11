# Vertical Tab Terminal

A native macOS terminal written in Rust with tabs only in a vertical sidebar, Chrome-style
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

Set `RUST_LOG=debug` for more logging.

To try a development `.app` (ad-hoc signed and registered with LaunchServices) on a
throwaway session, run `scripts/dev-bundle.sh --open`; remove it with
`scripts/dev-bundle.sh --clean`. Setting `VTT_DATA_DIR` points any run at another data
folder, so the real session is never touched.

## Layout

```
crates/app     binary: window, menus, key bindings
crates/model   pure session model and reducers (no GPUI)
crates/term    PTY, alacritty_terminal grid, OSC 7/133 scanning, input encoding
crates/ui      GPUI views: workspace, title bar, terminal view and grid element
crates/theme   design tokens
assets/fonts   JetBrains Mono and Inter (SIL Open Font License 1.1)
```

## License

Code: Apache-2.0. Fonts: SIL Open Font License 1.1 (see `assets/fonts/*/OFL.txt`).
