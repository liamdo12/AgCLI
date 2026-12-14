# Terminal render pipeline survey for a GPUI 0.3.0 + alacritty_terminal 0.26 terminal

Date: 2026-12-14. Scope: iTerm2, Alacritty, WezTerm, Ghostty, Zed (crates/terminal + terminal_view), plus source facts for gpui 0.3.0 and alacritty_terminal 0.26.0 / vte 0.15.0.

## Bottom line

1. Keep the overall design you already have: a reader thread that parses into the `Term`, and a UI thread that takes a short lock to copy a snapshot. Every surveyed terminal except WezTerm works this way, and so does Zed on top of the same crates. The pieces most likely to break your targets are elsewhere:
   - **Scrollback memory.** In alacritty_terminal, every row stores a full-width `Vec<Cell>` at 24 bytes per cell. 1M lines x 200 cols is about 4.8 GB per panel, so "1M-line scrollback with bounded memory" is not possible with stock alacritty storage. You need a two-tier history: a small hot ring inside `Term` plus a compact cold store of your own.
   - **Resize reflow and search.** Both run synchronously over the whole `Storage` while the `Term` lock is held. With a large hot ring, either one stalls the parser and anything else that wants the lock.
   - **macOS PTY reads.** The kernel tty returns about 1 KiB per read. If you parse and notify per read, throughput collapses. Ghostty's gather/bridge pipeline is the reference design for fixing this.
2. GPUI already gives you most of the render-side machinery: shaped lines are cached across frames, there is a persistent glyph atlas, primitives are batched and drawn with instancing, frames come from a CADisplayLink (macOS 14+), redraw requests are coalesced, and a key press draws immediately. What GPUI does not do is cache per-cell paint work. Each glyph is still a `paint_glyph` call (an atlas hash lookup) on every frame.
3. GPUI's default window options throttle **inactive** windows to about 30 fps and thermally-stressed windows to about 60 fps. If your 120 Hz target applies to unfocused windows or a hot machine, override these options.
4. DEC 2026 sync is built into vte 0.15's `Processor`: bytes are buffered (up to 2 MiB) and flushed on ESU or after a 150 ms timeout. While a sync is in progress, `Term` is not modified, so your snapshot naturally keeps showing the previous frame. With a custom reader loop, you must drive the timeout yourself.

---

## 1. Threading model and lock strategy

| Terminal | PTY read / parse | Render | Lock between them |
|---|---|---|---|
| Alacritty | One "PTY reader" thread per terminal (mio/polling). It reads into a 1 MiB buffer and parses into `Term`. | Main thread, triggered by a `Wakeup` event. It locks, collects renderable cells into a Vec, then drops the lock before issuing GL calls. | `FairMutex`. The parser uses `try_lock_unfair` and only blocks when its buffer is full. It releases after 64 KiB parsed (`MAX_LOCKED_READ`). The renderer uses the fair `lock()`, which wins against the parser re-locking. |
| Ghostty | A read thread runs a 2-stage pipeline: a gather stage and a parse stage, with 4 rotating 64 KiB buffers. Each batch is parsed under `renderer_state.mutex`. | Dedicated renderer thread per surface (xev loop). It locks, copies dirty state into `RenderState`, unlocks, then rebuilds GPU cells and draws. | Mutex plus a "demand" protocol. The renderer calls `lockDemand` and the parser calls `yieldToDemand` between batches. Handoff timeout is 1 ms. The snapshot section is microseconds long. |
| WezTerm | A reader thread (1 MiB buffer) feeds a socketpair (1 MiB). A parser thread parses that into termwiz `Action`s, batched with a 3 ms coalesce and a 128 KiB buffer. | GUI thread, capped by `max_fps` (default 60). | Actions are applied to the pane's terminal under its mutex, and the GUI locks the same model to render. (I did not verify whether actions are applied on the parser thread or on the main thread.) |
| Zed | alacritty `EventLoop` (same as Alacritty). On the GPUI side, an async task processes the first event immediately, then batches events for 4 ms (or up to 100 events) and folds repeated `Wakeup`s into one. | GPUI main thread. `Terminal::sync` locks (`lock_unfair`), drains events, and builds `Content` from the viewport cells. The element then lays it out every frame. | `FairMutex<Term>`. The UI side uses `lock_unfair` (`terminal.rs` around line 2497). |
| iTerm2 | A TaskNotifier thread reads the PTY. Parsing and screen mutation run on a "mutation" queue/thread (3.5+). | Main thread with Metal. It synchronizes a copy of the screen state each frame. | Mutable state lives on the mutation thread and the main thread syncs an immutable copy. (Medium-low confidence: based on crash traces and issue threads, not a design doc.) |

**Recommendation.** Keep reader-thread parsing plus a short-lock snapshot. Add these changes:
- Parse in batches of at most about 64 KiB per lock hold, as both Alacritty and Ghostty do. Take the UI-side lock with the fair `lock()` (or a lease) so the parser cannot starve the snapshot.
- Do not send one wakeup per read. Use a per-tab `AtomicBool dirty`, and have the reader post to the main thread only when the flag goes from false to true. The UI clears it in the snapshot step. GPUI's `cx.notify()` already coalesces work into one frame per vsync.
- Keep the snapshot O(viewport). Never hold the lock while doing layout or shaping.

## 2. Read chunk size, coalescing and backpressure

| Terminal | Read size | Coalescing | Backpressure |
|---|---|---|---|
| Alacritty | 1 MiB buffer per read loop. Releases the lock after 64 KiB parsed. | One `Wakeup` per loop iteration, unless every processed byte was inside a sync. Rendering is paced by the frame timer. | Implicit. While the parser is busy the PTY is not read, the kernel tty queue fills, and the child blocks. |
| Ghostty | 64 KiB batches gathered from reads of about 1 KiB each (the macOS tty limit). If 1 KiB or more has been gathered, it treats the stream as saturated and bridges gaps with up to 16 spin retries plus a poll, with a 3 ms total budget per batch. Smaller trickles are delivered immediately. | Renderer wakeups are coalesced through an `xev.Async`. | The gather stage can only run 4 batches ahead of the parser before it blocks, which bounds memory. Flow control comes from the kernel queue. |
| WezTerm | 1 MiB reads, 128 KiB parse buffer. | Waits up to 3 ms for more data so a TUI frame arrives as one unit, unless the buffer is full. | The socketpair buffer is bounded. |
| Zed | Same as Alacritty. | 4 ms batching on the UI side. | Same as Alacritty. |

**Recommendation.**
- Copy Ghostty's gather/bridge idea. On macOS, a naive read-then-parse-then-notify loop runs in lockstep with the writer at about 1 KiB per wakeup.
- Deliver anything under 1 KiB immediately to protect the key-to-echo latency target.
- Parse synchronously on the reader thread, or on a parse thread with N bounded buffers. Never put an unbounded `Vec<u8>` queue between the reader and the UI. This automatically makes `yes` / `cat huge` apply backpressure to the child.
- For the 4-panel case, each tab's reader is independent. The only shared resource is the main thread, and it touches each tab once per frame.

## 3. Damage tracking and dirty rows

| Terminal | Mechanism |
|---|---|
| alacritty_terminal 0.26 | `Term::damage()` returns `TermDamage::Full` or a `Partial` iterator of `LineDamageBounds` (line, left, right). Call `reset_damage()` after reading. **Any scroll (`scroll_up_relative`/`scroll_down_relative`) or display-offset change marks the terminal fully damaged.** Under continuous output, damage is therefore Full on nearly every frame. |
| Alacritty app | Combines Term damage with its own `DamageTracker` and calls `swap_buffers_with_damage` (EGL). On macOS this mostly ends up as full redraws. |
| Ghostty | Per-row and per-page dirty flags in PageList. The renderer rebuilds GPU cell buffers only for dirty rows. |
| WezTerm | Per-line sequence numbers. LRU caches for line state, line quads, line-to-shape and shaped runs (each defaults to 1024 entries). |
| Zed | No damage use. It copies the whole viewport into `Content` on every sync and re-runs layout every frame, relying on GPUI's line layout cache. |

**Recommendation.** Do not build around alacritty's damage API, because it degrades to Full exactly in the stress case you care about. Use content-keyed caching instead:
- Hash each row's (text + style runs) during the snapshot.
- Reuse the shaped line when the hash matches, wherever the row has moved. GPUI's `LineLayoutCache` already keys on text + runs, not position (section 4), so scrolled rows hit the cache for free.
- Use `Term::damage()` only as a cheap "anything changed?" gate, so you can skip notify and snapshot entirely for idle panels.

## 4. Glyph atlas, shaping cache and what GPUI already provides

| Terminal | Shaping cache | Atlas | Batching |
|---|---|---|---|
| Alacritty | No shaping (no ligatures). `GlyphCache` HashMap keyed by glyph key. | 1024x1024 atlas pages, with more added on demand. | Instanced draw batches. |
| Ghostty | Per-row shaping cache (run-level). | Grayscale and color atlases. | One instanced cell buffer per frame. Only dirty rows are rebuilt. |
| WezTerm | `shape_cache_size` 1024 plus line caches. | Glyph image cache (256). | Quads per line, cached. |
| Zed | Relies on GPUI. | GPUI sprite atlas. | Background cells are merged into `BackgroundRegion` rects and then into `LayoutRect`s (split per line). Adjacent same-style cells become one `BatchedTextRun`, shaped with `shape_line(..., force_width = Some(cell_width))`. Box-drawing and block characters get `BlockElementLayoutRect`s. |

**What GPUI 0.3.0 provides (verified in source):**
- **Line layout cache.** `LineLayoutCache` (`gpui-0.3.0/src/text_system/line_layout.rs` around lines 669-960) keeps a two-frame cache: `previous_frame` and `current_frame` maps keyed by `CacheKey {text, font_size, runs, wrap_width, max_lines, force_width}`.
  - `layout_line` checks the current frame first, then moves a hit from the previous frame into the current one, and otherwise calls `PlatformTextSystem::layout_line` (CoreText on macOS).
  - `finish_frame` swaps the two maps and keeps layouts still held through an `Arc` elsewhere (`keep_held_layouts`).
  - Consequence: a line not drawn in the previous frame is evicted, unless you keep the `Arc<LineLayout>` yourself. Holding your own `Arc` is a cheap way to get a longer-lived per-row cache.
  - The whole cache is cleared when the font generation changes.
- **Entry points.** `WindowTextSystem::shape_line(text, font_size, &[TextRun], force_width)` returns a `ShapedLine` that has `paint`. `layout_line` returns `Arc<LineLayout>` (`text_system.rs` lines 784 and 964).
- **Glyph atlas.** `Window::paint_glyph` (`window.rs` around line 5672) quantizes x into `SUBPIXEL_VARIANTS_X = 4` (y = 1) and goes through `PlatformAtlas::get_or_insert_with(AtlasKey, ...)`. The atlas persists across frames (`gpui_platform_apple/src/metal_atlas.rs`). It costs one hash lookup plus one scene push per glyph per frame.
- **Scene batching.** `Scene::batches()` yields `PrimitiveBatch::{Quads, MonochromeSprites{texture_id}, ...}`. The Metal renderer (`gpui_platform_apple/src/metal_renderer.rs`) draws instanced batches from a pooled instance buffer (max 256 MiB).
- **View caching.** `AnyView::cached(style)` and `Entity::cached` (`view.rs` lines 46 and 258) reuse the previous frame's prepaint/paint output for views that were not notified.

**Recommendation.**
- Make each panel its own `Entity` rendered with `.cached(...)`. An idle panel then costs nearly nothing, and only the panels producing output pay for layout and paint.
- Inside a panel, use Zed's approach: merged background rects plus style-batched runs with `force_width = cell_width`.
- Hold the `Arc<LineLayout>` per row hash, keyed by your row hash.
- Budget: 4 panels x about 60 rows x 200 cols is about 48k glyphs per frame through `paint_glyph`. This is the most likely place to blow 8 ms p99. Benchmark it early. If it is too slow, the fallback is a custom cell-grid primitive, which GPUI does not expose publicly. I have not verified whether `paint_surface` or a custom shader path is usable on macOS in 0.3.0.

## 5. Frame pacing on macOS

| Terminal | Mechanism |
|---|---|
| Alacritty | Draws on wakeup. A `FrameTimer` computes the next swap from the monitor refresh rate (`refresh_rate_millihertz`). |
| Ghostty | The renderer thread owns a CVDisplayLink when vsync is on (`hasVsync()`; draws are otherwise only forced through `draw_now`). It is re-targeted on display change (`setMacOSDisplayID`). |
| WezTerm | `max_fps` (default 60) and `animation_fps`. |
| iTerm2 | Adaptive cadence controller: about 60 fps when active, slower under heavy throughput or in the background. (Lower confidence.) |
| GPUI 0.3.0 | On macOS 14+, a per-view `CADisplayLink` (`gpui_platform_macos/src/display_link.rs`, `window.rs` `FrameSource::View`). On older systems, an immortal shared `CVDisplayLink` per display. The link is paused when idle and resumed by the window's frame waker. |

**GPUI scheduling facts (verified):**
- `cx.notify()` adds the entity to `dirty_views` and sets `invalidator.dirty`. It wakes the platform only on the clean-to-dirty transition. Many notifies between ticks produce one frame on the next display-link tick.
- `draw_after_input` (macOS `window.rs` around line 3784) draws immediately after a key press when nothing has been presented since the last tick. This helps key-to-photon latency.
- `FramePacer::should_defer` applies minimum intervals. `WindowOptions` has three relevant defaults (`platform.rs` around lines 2869-2881 and 3034):
  - `inactive_frame_interval` = 33.3 ms
  - `low_power_frame_interval` = 33.3 ms
  - `thermal_frame_interval` = 16.7 ms
  
  Mandatory presentations bypass these limits.
- A "high-rate input" tracker keeps presenting briefly after fast input so the display does not clock down.

**Recommendation.**
- Rely on GPUI's link. Do not add your own CVDisplayLink.
- Set `inactive_frame_interval: None` if unfocused windows must also hit 120 Hz. Decide a product policy for low-power and thermal modes.
- ProMotion: I found no code that sets `preferredFrameRateRange`, so the link runs at the system default. Verify on hardware that it ticks at 120 Hz (log tick deltas) before committing to the 8 ms budget.

## 6. Synchronized output (DEC 2026)

| Terminal | Handling | Timeout |
|---|---|---|
| alacritty_terminal 0.26 / vte 0.15 | Built into `vte::ansi::Processor<T: Timeout>` (`vte-0.15.0/src/ansi.rs` around lines 36-48 and 249-490). On BSU it buffers raw bytes and scans for BSU/ESU. Nested BSU refreshes the timeout. On ESU it parses the buffer in one pass. It force-flushes when the buffer would exceed 2 MiB (`SYNC_BUFFER_SIZE`). `Term` handles mode 2026 as a no-op (`term/mod.rs` around line 1992). | 150 ms (`SYNC_UPDATE_TIMEOUT`). The caller must poll `processor.sync_timeout().sync_timeout()` (an `Instant`) and call `stop_sync(&mut term)` when it expires. alacritty's `EventLoop` does this by using the deadline as its poll timeout (`event_loop.rs` around lines 228-248). It also suppresses the `Wakeup` when every byte processed was inside a sync (`sync_bytes_count`). |
| Ghostty | Parses normally, sets the `synchronized_output` mode, and the renderer skips `updateFrame` while it is set. | 1000 ms (`sync_reset_ms` in `termio/Thread.zig`). |
| WezTerm | The parser thread holds actions while a sync is open and flushes them on reset or soft reset. | **None found.** A missing ESU holds output indefinitely. |
| Zed | Uses alacritty's EventLoop, so the 150 ms vte behaviour. | 150 ms |

**Recommendation.** Use vte's built-in sync. If you use alacritty's `EventLoop`, it already works. If you run your own reader loop (likely, given the gather pipeline), do three things:
- (a) Use the `sync_timeout()` deadline as the poll/read timeout.
- (b) Call `stop_sync` under the lock when the deadline passes.
- (c) Skip the dirty notification when `sync_bytes_count() >= processed`.

Because sync bytes never reach `Term`, the snapshot is automatically tear-free. Nothing is needed on the render side.

## 7. Scrollback storage and memory

| Terminal | Structure | Cap | Compression / disk |
|---|---|---|---|
| alacritty_terminal 0.26 | `Storage<Row<Cell>>`, a ring buffer (a `Vec` with a rotating `zero` index, `grid/storage.rs`). `Row` is a `Vec<Cell>` of full column width with an `occ` high-water mark. `Cell` is at most 24 bytes (char, fg, bg, flags, `Option<Arc<CellExtra>>`). Up to 1000 spare rows are kept as cache (`MAX_CACHE_SIZE`). | `Config::scrolling_history` (default 10,000). When full, the oldest row is recycled with `reset` (`Grid::scroll_up` then `Storage::rotate`). There is no eviction callback. | None. |
| Ghostty | `PageList`: a linked list of fixed-size, memory-mapped pages (from a pool) holding cells, styles and graphemes. | `scrollback-limit-bytes`, default 50 MB on main (renamed from `scrollback-limit` in 1.4), plus `scrollback-limit-lines`, default unlimited. | **Idle-time page compression** (`scrollback-compression = true`). Pages are compressed and their resident memory released after 250 ms of inactivity, and decompressed when accessed. Ghostty says text compresses to about 10-30%. No disk spill. |
| WezTerm | `VecDeque<Line>`. Scrollback lines can use a clustered compact cell storage. | `scrollback_lines` = 3500. | Compact representation, no disk. |
| iTerm2 | `LineBuffer` of `LineBlock`s storing *unwrapped* logical lines plus metadata. Supports unlimited scrollback. | User setting. | (I did not verify compression or disk spill.) |
| Zed | alacritty Storage. | Default 10k, maximum 100k (`MAX_SCROLL_HISTORY_LINES`). | None. |

**Memory math for your target.** With alacritty, rows x cols x 24 B gives 1M x 80 = 1.9 GB and 1M x 200 = 4.8 GB per panel. Reflow and search over that are also O(N) under the lock.

**Recommendation (ranked).**
1. **Two-tier history:**
   - **Hot tier:** alacritty, capped at about 10k-20k lines. That is about 50-100 MB at 200 cols, which keeps reflow and search bounded.
   - **Cold tier:** your own append-only store of logical (unwrapped) lines as UTF-8 plus run-length style spans, in blocks of about 64 KiB, compressed when sealed (lz4 or zstd), with a block index (line offset to block). This brings 1M lines down to tens of MB, and the cold tier can be read without the `Term` lock.
   - **Capturing evicted rows:** vendor alacritty_terminal and add a small eviction hook where a history row is recycled at the cap (in `Grid::scroll_up` before `raw.rotate`). That is the cleanest way to receive each evicted row.
   - **Without forking:** parse in small steps (for example 4 KiB, which adds at most 4096 lines). After each step, when `history_size > H`, copy the oldest excess rows to cold storage and call `grid_mut().update_history(H)` then `update_history(H + slack)`. This works but is hacky, and I have not prototyped it.
2. Raise alacritty's cap and accept the memory. This fails the "bounded memory" target at 1M lines.
3. Switch the VT core to libghostty-vt, which already has PageList and compression. This has high adoption risk: Zig toolchain, C API maturity, and a rewrite of the integration.

The scrollbar and viewport must then address a virtual line space of cold + hot lines. Rendering a cold-region viewport means decoding blocks off-thread and caching the decoded rows.

## 8. Reflow on resize

| Terminal | Approach |
|---|---|
| alacritty_terminal | `Grid::resize(reflow, lines, cols)` (`grid/resize.rs`). `grow_columns` and `shrink_columns` walk every row and join or split rows using the `WRAPLINE` flag. Synchronous, O(history x cols), done under the lock by whoever calls `Term::resize`. |
| Ghostty | PageList resize with reflow. Resize messages are coalesced for 25 ms (`termio/Thread.zig` `Coalesce.min_ms`) and run on the IO thread. |
| iTerm2 | Lines are stored unwrapped, so reflow is just re-indexing wrapped line counts (lazy per block). |
| WezTerm / Zed | WezTerm rewraps its lines. Zed calls `Term::resize` from the UI (`terminal.rs` around line 1740). |

**Recommendation.**
- Never call `Term::resize` on the main thread. Send the resize to the reader thread, coalesce it for about 25 ms during live window drags, and keep painting the stale snapshot clipped or padded until the reflowed snapshot arrives. This preserves the "no main-thread stall over 16 ms" rule.
- With a capped hot tier, alacritty reflow cost is bounded. Measure it at 20k x 200.
- Store the cold tier as unwrapped logical lines (the iTerm2 model). It then needs no reflow; you only recompute line wrap counts lazily, per block, in the background.

## 9. Scrollback search off-thread

| Terminal | Approach |
|---|---|
| alacritty_terminal | `RegexSearch` plus `Term::search_next(regex, origin, dir, side, max_lines: Option<usize>)`, along with `regex_search_left/right` (`term/search.rs`). `max_lines` allows bounded, chunked searching. |
| Alacritty app | Incremental search while typing is limited to 1000 lines (`MAX_SEARCH_WHILE_TYPING`) and debounced 500 ms. It runs on the main thread under the lock. |
| Zed | `find_matches` runs on the background executor, but holds `term.lock()` for the entire search (`terminal.rs` around line 2976), which blocks PTY parsing for the duration. |
| Ghostty / iTerm2 | Ghostty: search runs on its own thread. iTerm2: search engine on a background queue over a LineBuffer copy. (Both are lower-confidence summaries.) |

**Recommendation.**
- Search the cold tier on a background task with no `Term` lock, block by block, decompressing as it goes.
- Search the hot tier in chunks using `search_next` with `max_lines` of about 1-2k, re-acquiring the lock per chunk so each hold stays under about 1 ms.
- Stream results to the UI incrementally and cancel on query change.
- Do not copy Zed's whole-search lock hold.

---

## Concrete API facts (local sources under `~/.cargo/registry/src/index.crates.io-*/`)

### alacritty_terminal 0.26.0
- `src/sync.rs`: `FairMutex` has `lock()` (fair, through the `next` mutex), `lease()`, `lock_unfair()` and `try_lock_unfair()`. It is built on parking_lot.
- `src/event_loop.rs`: `READ_BUFFER_SIZE = 0x10_0000` (1 MiB), `MAX_LOCKED_READ = u16::MAX`. The loop uses `try_lock_unfair` and falls back to a blocking lock when the buffer is full. The sync timeout is used as the poll timeout. A `Wakeup` is sent only if `sync_bytes_count() < processed`.
- `src/term/mod.rs`:
  - `Term::damage() -> TermDamage{Full | Partial(iter of LineDamageBounds)}`, `reset_damage()`. Scrolls and display-offset changes mark full damage.
  - `renderable_content()` returns `RenderableContent {display_iter, selection, cursor, display_offset, colors, mode}`.
  - `grid()` and `grid_mut()`.
  - `resize(size)` reflows.
  - `Config::scrolling_history` defaults to 10,000.
- `src/grid/storage.rs`: ring buffer with a `zero` index and `MAX_CACHE_SIZE = 1000`.
- `src/grid/row.rs`: `Row::new(columns)` allocates the full width. `occ` tracks occupied cells.
- `src/grid/mod.rs`: `update_history(n)` shrinks the oldest rows when history exceeds n. `scroll_up` recycles rows at the cap. There is no eviction callback.
- `src/term/cell.rs`: `Cell {c, fg, bg, flags, extra: Option<Arc<CellExtra>>}`, at most 24 B (enforced by a test).
- `src/term/search.rs`: `RegexSearch::new`, `search_next(..., max_lines)`, `regex_search_left/right`.

### vte 0.15.0 (`src/ansi.rs`)
- `Processor<T: Timeout = StdSyncHandler>` with `advance(&mut handler, bytes)`, `stop_sync(&mut handler)`, `sync_bytes_count()` and `sync_timeout() -> &T`.
- `Timeout` is a trait (`set_timeout`, `clear_timeout`, `pending_timeout`). `StdSyncHandler::sync_timeout() -> Option<Instant>`.
- Constants: `SYNC_UPDATE_TIMEOUT = 150 ms`, `SYNC_BUFFER_SIZE = 2 MiB`.

### gpui 0.3.0 (crates.io; repository field `zed-industries/gpui`; the platform code is split into `gpui_platform_macos` / `gpui_platform_apple` 0.3.0)
- `src/text_system/line_layout.rs`: two-frame `LineLayoutCache`, keyed by text + runs + size + force_width, as described in section 4.
- `src/text_system.rs`: `WindowTextSystem::shape_line`, `shape_text` and `layout_line`. `SUBPIXEL_VARIANTS_X = 4`, `SUBPIXEL_VARIANTS_Y = 1`.
- `src/window.rs`:
  - `WindowInvalidator`, which coalesces dirty state.
  - The `on_request_frame` handler with `FramePacer`.
  - `paint_quad` (around line 5493), `paint_glyph` (around 5672), `request_animation_frame` (3389), `on_next_frame` (3369), `refresh` (3031).
- `src/platform.rs`: `WindowOptions::{inactive,low_power,thermal}_frame_interval`, defaulting to 33.3, 33.3 and 16.7 ms. `PlatformAtlas::get_or_insert_with`.
- `src/view.rs`: `.cached(style)` for view-level paint reuse.
- `src/scene.rs`: `PrimitiveBatch`.
- `gpui_platform_macos/src/display_link.rs` and `window.rs`: CADisplayLink on macOS 14+ (CVDisplayLink registry on older systems), `schedule_frame` and `frame_waker` resume a paused link, and `draw_after_input`.
- `gpui_platform_apple/src/metal_renderer.rs`: instanced batches, `MAX_INSTANCE_BUFFER_SIZE = 256 MiB`. `metal_atlas.rs` holds the sprite atlas.

### Zed (zed-industries/zed main, fetched 2026-12-14)
- `crates/terminal/src/terminal.rs`: 4 ms event batching (around line 1416), `sync()` (around 2497), `find_matches` (around 2976), `MAX_SCROLL_HISTORY_LINES = 100_000`. `make_content` is in `crates/terminal/src/alacritty.rs`.
- `crates/terminal_view/src/terminal_element.rs`: `layout_grid`, `BatchedTextRun`, `merge_background_regions`, `LayoutRect`, `BlockElementLayoutRect`.

## Source credibility

- **Primary source code (high):** alacritty_terminal, vte and gpui from the local cargo registry. Zed, Ghostty, WezTerm and Alacritty from raw.githubusercontent on `main`/`master` today; these can drift.
- **Medium-low:** iTerm2 claims come from crash traces, issue threads and memory, not from reading its source.
- **Memory only:** Alacritty instanced batch details and the internals of the WezTerm clustered line representation.

## Unresolved questions / limitations

1. Whether the macOS CADisplayLink in GPUI actually ticks at 120 Hz on ProMotion without a `preferredFrameRateRange` hint. This must be measured on device.
2. The per-glyph `paint_glyph` cost at about 48k glyphs per frame across 4 panels. Not benchmarked. It is the biggest risk to frame p99 <= 8 ms.
3. Whether GPUI 0.3.0 exposes a public, supported custom GPU primitive (instanced cell grid) as a fallback. Not verified.
4. Alacritty reflow time at 20k-100k lines. Not measured.
5. The eviction-capture approach for the cold tier (vendored hook vs. the `update_history` drain trick). Not prototyped.
6. iTerm2 internals (sync timeout, LineBlock compression) and the exact thread on which WezTerm applies actions. Not verified from source.
7. Not covered: IME/marked-text latency, ligature policy, color emoji atlas pressure, and Kitty graphics. These matter for the atlas and memory budget but were out of scope.
