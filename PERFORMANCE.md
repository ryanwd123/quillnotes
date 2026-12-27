# Performance Review

> **For the agent:** When asked to "work on performance.md", follow the instructions below. Each session covers **one** focused performance investigation. Record the findings in **Performance Notes** and add any recommended improvements to **To Do**.

## Instructions

### 1. Orient
- Read this entire file first, especially the **Coverage** table and **Performance Notes**, so you know what has already been evaluated.
- Skim the codebase to see what has changed since the most recent entry. Run `git log` since the commit recorded in that entry.

### 2. Pick a target
- Choose **one** area that has not been evaluated yet. You may revisit an evaluated area only if the code has changed significantly since its entry, or if its entry says to re-check under certain conditions.
- Prefer areas a user would notice: idle CPU, UI responsiveness, startup, and large-data handling.
- State which area you picked and why before you start measuring.

Candidate areas (extend this list as the app grows):
- Idle CPU and wakeups on Windows (the goal is near-zero idle CPU)
- Frame/render time during scrolling, resizing, and large table views
- Startup time, from cold start to first interactive frame
- Data loading and parsing (file open, schema inference, type conversion)
- Query and filter execution on large datasets
- Memory: peak usage, steady-state usage, and leaks over long sessions
- Allocations and clones in hot paths
- Background work, threading, and contention
- Text layout and shaping costs
- Binary size and dependency weight

### 3. Measure a baseline
- Always use a **release** build. Record the commit hash, OS, CPU, and dataset size.
- Pick suitable tools. Some options:
  - `criterion` benchmarks in `benches/` for isolated functions
  - `hyperfine` for startup and CLI-style timings
  - Windows Performance Recorder/Analyzer (ETW) or `superluminal`/`samply` for CPU profiles and wakeups
  - Process Explorer for idle CPU and context switches
  - `dhat` or a counting allocator for allocations
- Run each measurement enough times to get stable numbers. Report the median and the spread.

### 4. Explore approaches
- Try at least 2–3 alternative approaches where that makes sense. Benchmark each one under the same conditions as the baseline.
- Do the experiments on a scratch branch or in benchmark code only. **Do not merge changes to app code.** Fixes go into **To Do** for me to approve.
- Commit reusable benchmark harnesses in `benches/` so future sessions can re-run them.

### 5. Record
- Add a new entry at the **top** of **Performance Notes** using the template below.
- Update the **Coverage** table.
- Add worthwhile improvements to **To Do**, with the expected impact and a link back to the note.
- If nothing worth improving turned up, record that too. A "this is already fast" result keeps future sessions from repeating the investigation.

### Housekeeping
- Keep entries concise: numbers over prose.
- When this file gets long, condense entries older than a few months into one-line summaries. Keep the Coverage table complete.

---

## Coverage

| Area | Last evaluated | Commit | Result | Re-check when |
|------|----------------|--------|--------|---------------|
| Memory: window resizing | 2026-11-22 | `3e79870` | Peak is WARP textures (freed ~2 s after resizing stops); ~10–20 MB stays in the NT process heap. Segment heap fixes the leftover. | The render target type or presentation path changes, or the segment heap is adopted (re-run the drag test) |

---

## Performance Notes

<!--
Entry template:

### YYYY-MM-DD — <Area>
**Commit:** `abc1234` · **Build:** release · **Machine:** <CPU / RAM / OS>
**Question:** What was being investigated and why.
**Method:** Tools, dataset, how it was measured.

| Approach | Metric | Result | vs. baseline |
|----------|--------|--------|--------------|
| Baseline | | | — |
| A: ... | | | |
| B: ... | | | |

**Findings:** Key takeaways.
**Recommendation:** What to do (or "no action needed").
**Re-check when:** Conditions that would make this worth revisiting.
-->

### 2026-11-22 — Memory: window resizing
**Commit:** `3e79870` (baseline exe also checked at `8b155af`) · **Build:** release · **Machine:** i7-13700K / 64 GB / Windows 11 Pro 22631, 3840×1600 at 96 DPI
**Question:** Chaos tests showed private memory rising to ~70 MB when the window is resized to many sizes and not coming back. Does a real drag-resize show it? What holds the memory: the render target, text layouts rebuilt per width, or heap fragmentation?
**Method:** A PowerShell harness launches the release exe with `sample.md` and throwaway settings, at 1000×780 px. Synthetic runs (3,000 steps) call `SetWindowPos` from outside, then send `WM_PAINT` synchronously, inside `WM_ENTERSIZEMOVE`/`WM_EXITSIZEMOVE`. Real-drag runs (1,000–1,500 steps, ~16–24 s) hold the bottom-right corner with `mouse_event` and move the cursor with `SetCursorPos` to random points. Private bytes are sampled during the run and every 250 ms for 5–10 s after the window returns to 1000×780. An instrumented build appends a breakdown on request: `HeapSummary` per process heap plus a `VirtualQuery` walk of committed private memory. Experiments were switched by an env var in a scratch worktree (not merged). Harness, instrumentation and diff: `side-session-notes/.../resize-memory/` (`resize.ps1`, `exp.rs`, `experiments.diff`). Single runs; repeated runs agreed within ~3 MB.

Where the memory is (synthetic random sizes, current build; start 17.5–18 MB):

| Point | Private | Process heap commit / in use | Non-heap private ≥ 1 MB regions |
|-------|---------|------------------------------|---------------------------------|
| Start | 18.3 MB | 6.3 / 5.3 MB | 9.5 MB |
| End of 3,000 random sizes | 109.5 MB | 25.3 / 7.1 MB | 93.5 MB |
| 5 s after stopping | 38.6 MB | 25.3 / 6.3 MB | 22.1 MB |

Settle trace after the run: 109.5 → 82.0 (0.8 s) → 38.6 MB (2.0 s), then flat. The big drop is the non-heap regions.

Resize pattern, current build (synthetic, 3,000 steps):

| Pattern | Peak private | Settled after 5 s |
|---------|--------------|-------------------|
| Repaint only, same size | 20.1 MB | 18.9 MB |
| Alternate 700×500 ↔ 1600×1200 | 40.1 MB | 21.3 MB |
| Random height, fixed width (layouts unchanged) | 53.2 MB | 26.5 MB |
| Random width, fixed height | 63.0 MB | 33.4 MB |
| Random width and height | 107–110 MB | 35–39 MB |

Approaches (synthetic random sizes unless noted; baseline settled 35–39 MB):

| Approach | Peak private | Settled after 5 s | vs. baseline (settled) |
|----------|--------------|-------------------|------------------------|
| Baseline (NT heap) | 109.5 MB | 38.6 MB | — |
| A: `ID2D1Device::ClearResources(0)` at `WM_EXITSIZEMOVE` | 113.6 MB | 41.6 MB | none |
| B: `ClearResources(0)` after every `rt.Resize` | 107.3 MB | 34.4 MB | none (noise) |
| C: `HeapCompact` on every process heap at `WM_EXITSIZEMOVE` | 108.6 MB | 36.2 MB | none (heap commit unchanged) |
| D: `SetMaximumTextureMemory(8 MB)` on the D2D device | 111.5 MB | 38.7 MB | none |
| E: skip `rt.Resize` until `WM_EXITSIZEMOVE` (layout still per `WM_SIZE`) | 21.4 MB during, 43 MB right after exit | 22.7 MB | −16 MB, but see the visual issue below |
| F: grow the target in 256 px steps while sizing, exact size at exit | 43.3 MB during | 24.9 MB | −14 MB, but see the visual issue below |
| G: segment heap (`<heapType>SegmentHeap</heapType>` in the manifest) | 93.2 MB | 21.1 MB | **−17.5 MB**; heap commit 7.8 MB, not 25 MB |
| G + E | 19.6 MB during | 20.2 MB | −18 MB |

Real mouse drag (1,000 moves; start ~17–18 MB):

| Build | Peak private | Settled after 5 s |
|-------|--------------|-------------------|
| Current (NT heap), 3 runs, incl. one of 1,500 moves | 53–76 MB | 27.0–30.2 MB |
| Segment heap (G), 2 runs | 53.0–53.1 MB | 19.4–20.9 MB |

Segment heap startup (exe pairs that differ only in the manifest, 3 × 15 runs alternating): medians 52.1 / 51.9 / 66.6 ms vs. 54.7 / 50.2 / 65.7 ms, which is no measurable difference. Private memory at startup was 0.2–0.5 MB lower.

Segment heap CPU cost. Same exe pair, on a 1.1 MB note (`sample.md` × 200) in a 1000×780 window. Each run measures the open, 1,000 full repaints (synchronous `WM_PAINT`), 2,000 keystrokes (`WM_CHAR` + `WM_PAINT` each) and 500 random resizes with a paint each. CPU is `QueryProcessCycleTime` summed over all threads, including WARP's workers. `GetProcessTimes` is not usable here: it charges in 15.6 ms ticks and reported 16 ms for 2,000 keystrokes. Results are pooled medians of 14 runs per build (two batches of 7, alternating, order reversed in the second); ms are approximate at the 3.4 GHz TSC rate.

| Workload | NT heap | Segment heap | Difference |
|----------|---------|--------------|------------|
| Open + first paint | 201 M cycles | 201 M cycles | 0% |
| Full repaint | 7.57 M cycles (~2.2 ms) | 7.85 M cycles (~2.3 ms) | +3.7% (batch medians +4.3%, +3.6%) |
| Keystroke + paint | 3.86 M cycles (~1.1 ms) | 3.92 M cycles (~1.2 ms) | +1.6%; very noisy in both builds (5.7–20.8 G cycles per batch run) |
| Resize step + paint | 30.0 M cycles (~8.8 ms) | 32.8 M cycles (~9.7 ms) | +9.4% (batch medians +7.7%, +4.0%) |
| Private memory after the run | 59–66 MB | 51–57 MB | about −8 MB |

That is a few percent more CPU on paints and resizes, under 0.1 ms per paint and about 1 ms per resize step. Both are far inside a 16 ms frame.

Startup check after adopting it (`aecfa5f`): `scripts/measure.ps1` showed medians 64–73 ms against 52–54 ms, with equal minimums (~51 ms). That gap is the script, not the app. `WaitForInputIdle` returns at a slightly different point, and `Start-Sleep -Milliseconds 2` really sleeps ~15.6 ms, so runs land a tick or two late. A tight-polled check for a visible window (30 runs each, alternating, both orders) gives 45.1 / 46.0 ms (current) vs. 45.5 / 46.4 ms (segment heap): no difference.

**Findings:**
- A real drag-resize does show it: ~53–76 MB private while dragging, from 17 MB. Most of it is **not held**: it drops to 27–30 MB about 2 s after the drag stops.
- The "software" render target runs on WARP (`D3D10Warp.dll` is loaded). Each `rt.Resize` allocates new back buffers outside the heap, and the old ones are freed by a background timer ~1–2 s later. While resizing continues, they pile up. Even two alternating sizes reach 40 MB. D2D's `ClearResources` and `SetMaximumTextureMemory` don't touch this memory. Recreating the target instead of `Resize` didn't help either (earlier session). The D3D device is created inside D2D, so we can't `Trim` it.
- Text layouts are minor. Height-only resizing, which rebuilds no layouts, still reaches 53 MB. With E, layouts are rebuilt on every `WM_SIZE` and memory stays at ~21 MB.
- What stays (~10–20 MB) is **NT heap retention**, not a leak: the process heap stays at 18–25 MB committed with only 4–7 MB in use. `HeapCompact` doesn't decommit it. The segment heap does: settled memory falls to 19–21 MB, ~2–3 MB over startup.
- E and F are not shippable as they are. The D2D HWND render target stretches its buffer to the client area, so E shows a blurry, upscaled frame while dragging and F a shrunk, offset one. Screenshots (`shot-defer-0.png`, `shot-bucket-0.png`, `shot-none-0.png`) are in the notes folder.
- Long chaos runs (160–175 MB) never idle, so the ~2 s WARP release never runs. They overstate what a user would see. A chaos run under the segment heap was not measured.

**Recommendation:** Opt into the segment heap. It's a one-line manifest change with no measured startup cost and ~4–9% more CPU per paint or resize step (≤ 1 ms). It removes the memory that stays after resizing (and likely after other bursts of churn). Accept the transient peak: it returns by itself within ~2 s. Removing the peak would need our own presentation path, a WARP D3D11 device plus a flip-model swap chain with `DXGI_SCALING_NONE`. That path would allow buffers bucketed by size without stretching, and `IDXGIDevice3::Trim`. It is a much larger change with startup risk, and is not worth it unless the peak matters.
**Re-check when:** the render target type or presentation path changes, the segment heap is adopted (re-run the real-drag test and `scripts/measure.ps1`), or chaos-run memory needs explaining again.

---

## To Do

<!--
Format: - [ ] <Improvement> — expected impact: <e.g. ~40% faster file open> — see note YYYY-MM-DD <Area>
When done: - [x] ... (done YYYY-MM-DD, commit abc1234)
Keep completed items as history; don't delete them.
-->

- [x] Opt into the segment heap: add `<heapType xmlns="http://schemas.microsoft.com/SMI/2020/WindowsSettings">SegmentHeap</heapType>` to `windowsSettings` in `assets/quillnotes.exe.manifest`. Then re-run `scripts/measure.ps1` and a long chaos run — expected impact: memory left after heavy resizing ~38 → ~21 MB (real drag 27–30 → 19–21 MB), ~8 MB less after editing a 1.1 MB note; no measurable startup change; cost ~4% CPU per repaint and ~4–9% per resize step (< 0.1 ms / ~1 ms) — see note 2026-11-22 Memory: window resizing (done 2026-11-22, commit `aecfa5f`: settled after 3,000 random sizes 36.7 → 20.6 MB; startup 45.1 vs. 45.5 ms median over 30 tight-polled runs; the test binary also gets the manifest, so chaos runs now use the segment heap too)
- [ ] Make `scripts/measure.ps1` poll for a visible window without `Start-Sleep` (or with a 1 ms timer), so startup isn't quantized to 15.6 ms ticks — expected impact: none at runtime; fixes a measurement artifact that made the segment heap look +15 ms slower — see note 2026-11-22 Memory: window resizing
- [ ] Add the resize-memory harness (`resize.ps1` from the 2026-11-22 notes folder, trimmed to synthetic and drag modes) as `scripts/resize-memory.ps1` so this can be re-measured — expected impact: none at runtime; makes regressions visible — see note 2026-11-22 Memory: window resizing
- [ ] (Only if the ~50–75 MB transient peak while dragging matters) Present through our own WARP D3D11 device and flip-model swap chain (`DXGI_SCALING_NONE`), with buffers bucketed by size and `Trim` at `WM_EXITSIZEMOVE` — expected impact: drag peak ~53–76 → ~20–25 MB; risk: startup time and code size, measure first — see note 2026-11-22 Memory: window resizing