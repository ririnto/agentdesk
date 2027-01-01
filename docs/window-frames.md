# Space to a rendered window change on macOS

Keep Auto. On the Mac tested, Auto submitted WebGL 2 lines and Off used
SVG without requesting a WebGL context. Neither interaction established a
speed advantage. The ranges overlap and the median differences are smaller
than the typical interval between captured frames.

## Reproduce

Use macOS 14 or later with Command Line Tools, Python 3 and existing
Accessibility, event-posting and window capture access. Use only a
disposable checkout. Follow the [release setup](../README.md#repeat-the-macos-release-check)
through the fixture host build, then create the [background configuration](../README.md#compare-topology-and-timeline-interactions-on-macos).
Before packaging, import the [canvas observer](../tests/wkwebview-context.js)
first in that copy only. Do not distribute the instrumented bundle.

```sh
python3 - <<'PY'
from pathlib import Path
entry = Path('src/main.tsx')
entry.write_text('import "../tests/wkwebview-context.js";\n' + entry.read_text())
PY
pnpm build:desktop --bundles app --config src-tauri/background.json -- --locked
python3 tests/wkwebview.py target/release/bundle/macos/AgentDesk.app --frames
```

The [runner](../tests/wkwebview.py) alternates pair order across five
pairs of new app processes. It reuses one temporary profile, eight linked
worktrees and eight commits. Each trial checks the actual preference and
graph legend. The observer counts WebGL requests on page and offscreen
canvases and records the first nonempty WebGL 2 line submission. A fallback
does not pass Auto. Even an unsuccessful WebGL request fails Off.

The [keyboard probe](../tests/wkwebview.swift) warms each interaction and
records a reference from the selected `coast main` node or the visible
`Sample 7` Git title. It switches back to the review checkout or the
Workspace filter, then focuses the target. Each reference and pre-key
state requires three consecutive identical samples. The two states must
differ. The probe posts Space only to the inactive test process. It checks
the selected draft and all eight Git titles separately from frame timing.

The [frame observer](../tests/window-frames.swift) captures only that app's
window without cursor or shadow. It compares BGRA pixels in the target's
accessibility bounds at one pixel per window point. Both clocks use Mach
ticks. Timing starts immediately before the key-down post and ends at the
first complete matching frame's ScreenCaptureKit `displayTime` from the
window server, not the callback arrival time. The sample gap is the time
since the previous complete frame. The stream requests up to 120 samples
per second, not a guaranteed refresh rate. A stale target or missing match
stops the course. The probe does not save screen images.

## Measured result

Apple M1 Max, macOS 27.3.1, packaged release WKWebView, 1280 x 800 background
window, English dark theme. Five trials per mode, no failed trials. Each raw
row reports topology, timeline, topology sample gap and timeline sample gap
in milliseconds, then the canvas observation. Median (range), in ms:

| Endpoint | Auto | Off |
| --- | ---: | ---: |
| Selected topology node | 92.1 (90.8-92.9) | 90.1 (75.3-91.8) |
| Git title | 33.4 (32.0-38.9) | 18.5 (15.4-39.0) |
| Topology sample gap | 16.9 (16.5-17.6) | 16.8 (16.5-20.5) |
| Timeline sample gap | 17.0 (16.9-22.5) | 17.0 (15.8-22.7) |

Every Auto process made one WebGL request and submitted 56 vertices on
its first line draw. WebKit reported `Apple GPU`. Every Off process made
zero WebGL requests. The renderer string does not identify a physical
adapter or prove execution on a particular device. Off disables graph
WebGL, not GPU compositing. The timeline uses ordinary web content in both
modes. These measurements include background event delivery, application
work, compositing and capture sampling. They are not physical keyboard or
panel scanout timings. The accessibility course measures different endpoints
and the hosted Linux and Windows restart checks do not measure these frames.
