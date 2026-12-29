# Comparing Viu on Rune and GPUI CE

Run from the repository root on Linux. Install the [app build prerequisites](../README.md#development-prerequisites), `uv`, `Xvfb`, `xvfb-run` and `xauth`. The first run downloads the Python dependencies declared in the runner. Both apps need a graphics driver that works with X11.

```sh
# Three paired launches, alternating which viewer goes first
./benchmarks/run

# Short smoke test
./benchmarks/run --runs 1 --images 4 --idle 1 --motion 1 --output target/benchmarks/smoke.json
```

The runner builds the locked release workspace, creates a private X11 display and launches one viewer at a time. Both use a 1040 × 740 window, a temporary state directory and the same generated JPEGs. No personal images, desktop input or saved zoom preferences are used. Allow a few minutes after the build and avoid competing workloads.

## Recorded comparisons

The [29 December 2026 results](results/2026-12-29-eed8cee-xvfb.json) cover three paired runs of commit `eed8cee` on Xvfb with an NVIDIA GeForce RTX 4070 Laptop GPU. The report includes raw timings and summaries for both viewers.

The [GPUI CE prefetch results](results/2026-12-29-gpui-prefetch-xvfb.json) use the same hardware, settings and workload. Median GPUI CE navigation through the sequential gallery took 45.6 ms on first visits and 48.0 ms on repeats, including the blur. The baseline took 95.1 ms and 95.8 ms respectively. The p95 zoom interval increased from 70.4 to 77.0 ms.

The [Rune prefetch results](results/2026-12-29-rune-prefetch-xvfb.json) use the same setup. Rune started in 93.2 ms. Median time to the first visible change was 109.8 ms on first visits and 109.6 ms on repeats. The photo and blur settled in 333.3 ms and 330.3 ms respectively. Compared with Rune in the preceding report, peak VRAM fell from 74.9 to 60.9 MiB and idle RAM increased from 190.4 to 195.3 MiB.

## Reading the results

The terminal shows median, p95 and p99. The JSON file includes sample counts, per-launch values, per-image timings, motion input and change timestamps in milliseconds, settings and host information. Use `--output` to preserve multiple runs. By default the next successful run replaces `target/benchmarks/latest.json`.

| Measurement | Method |
| --- | --- |
| Startup | From spawning the process to observing the first photo's colour at the centre of its window. A separate completion time includes the backdrop. |
| Idle CPU and RAM | Wait three seconds for thumbnails and controls to settle. During `--idle` seconds (default 5), report process CPU time as a percentage of one core and median resident memory sampled every 100 ms. Short intervals can round CPU usage to zero. |
| Peak RAM and VRAM | Linux process RSS high-water mark and highest observed per-process NVIDIA graphics memory sampled about every 50 ms across the workload. VRAM is unavailable if NVML cannot report it. Short GPU spikes can be missed. |
| Navigation | Right-arrow injection to the first visible change and to completion of both the photo and blur. Compare `nav_first_complete_ms` and `nav_repeat_complete_ms` for the whole transition. |
| Zoom and pan consistency | For each action, record intervals between visible changes in a horizontal scanline and the number of changes per second. Submit 60 inputs per second for `--motion` seconds (default 3). Zoom cycles the shared keyboard stops from 1× to 4× and back. Pan drags horizontally at 3×. |
| Binary size | On-disk size of the two optimized executables, excluding shared libraries. Memory and file sizes use MiB. |

### Why two navigation passes?

Each launch opens image zero, advances once through the other images, wraps to zero, waits for the toolbar to hide and then repeats the same sequence in the same process. Startup and the wrap are excluded from both navigation distributions. Each pass contributes `--images` minus one samples per launch. The default is eight images, and the count must be even.

A first visit means the first full-size selection. Filmstrip thumbnails may already exist, and generated files are likely in the OS page cache. Neither pass flushes caches. Both viewers prepare one adjacent photo, thumbnail and backdrop in the current browsing direction and check file metadata before reuse. Both passes can benefit because they browse in order. Random jumps and direction changes can still require a foreground decode.

Rune uses the filmstrip worker for prefetching. Its 280 ms cross-fade is included in the observed timings. The outgoing layer now eases out from the start, so the first visible change reflects both loading and animation. GPUI CE switches images without a cross-fade.

Both viewers limit speculative reads to JPEG, PNG and WebP files with at most 32 MiB each of encoded data and decoded pixels. Larger images still open normally on selection. For large opaque stills, the viewers can upload a reduced texture when it has enough pixels to cover the displayed image. Zooming in uses the full-resolution image already in memory.

The 1600 × 1600 opaque images alternate warm and cool colours, with texture for detecting movement. One X11 read samples the centre of the photo and a point in the side margin. Navigation starts counting visible change at 12 levels of difference in any RGB channel. The runner checks the new photo and backdrop colours for 350 ms, then finds the earliest sample from which both stay within eight levels of their final values. This excludes the verification wait from reported latency. Missing images, missing backdrops and motion with fewer than three changes fail the run.

These are end-to-end app measurements on Xvfb. Polling sleeps for 1 ms between reads and can miss frames. The intervals describe observed content changes and include input handling and animations. GPU render duration, physical monitor presentation and native Wayland behaviour require separate measurements. Percentiles use nearest rank, so p95 and p99 can both equal the maximum in small samples.

Run the timing and aggregation tests with `python3 -B -m unittest discover -s benchmarks`.
