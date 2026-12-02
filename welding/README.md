# welding

Embed Chromium in a `wgpu` application. `welding` drives the Chromium Embedded
Framework in accelerated off-screen rendering mode and hands each painted frame
to the host as a GPU texture on the host's own device, with no CPU round trip.

This crate supports Linux with the Vulkan backend of wgpu 30. CEF's DMABUF
output is imported through [`grafting`](https://crates.io/crates/grafting).
On other operating systems the crate compiles to nothing.

Use it when you want a full Chromium in your renderer, and you are willing to
ship Chromium to get it. `welding::wgpu` re-exports the wgpu version the crate
was built against, so public device and texture types cannot silently come
from a different major.

The crate targets CEF 154 or newer (`cef` `>=154.5.0`), and needs the matching
CEF binaries at runtime.

## Status

| Feature | Linux |
| --- | --- |
| Accelerated frame import | DMABUF to Vulkan [^linux] |
| Mouse, wheel, keyboard, touch | verified |
| Cursor shape, HiDPI scale factor, IME composition | verified |
| Navigation, title and console events | verified |
| Cookies, script results, command-line switches | verified |
| Popup widgets (`<select>`) | opens and reports geometry; import not re-measured |
| Visibility (`set_visible`) | wired |
| Renderer crash recovery | event not delivered [^linuxcrash] |
| DevTools window | refused by design [^devtools] |
| DevTools protocol (CDP) | verified |
| Permission requests, context menus | verified |
| Downloads | untested on CEF 151 and later |
| Find in page, zoom, history state | verified [^zoomlevel] |
| Print to PDF, user agent override | verified |
| System printer dialog | unavailable [^linuxprint] |
| Host/page drag-drop, PNG snapshot | verified |
| Per-producer profile | verified |
| Auth challenges | wired, never observed to fire [^auth] |

"verified" means observed working on hardware. "wired" means implemented but
not exercised.

`DragInput` drives an OS-originated drag into the page and `DragStarted` hands
a page-originated payload to the host's toolkit drag loop; `TouchInput` keeps
contact identifiers and phases intact; `request_snapshot_png` /
`poll_snapshot_png` return an ID-correlated compositor PNG completion
asynchronously. Welding admits at most 16 captures awaiting completion or
polling, and rejects a further request rather than discarding an admitted
completion. Every producer owns a CEF `RequestContext`. Pointer and pen remain
unmodelled.

[^linux]: Linux needs the DMABUF buffer to carry a DRM format modifier.
Intel/Mesa supplies an explicit one. AMD/RADV hands over
`DRM_FORMAT_MOD_INVALID` instead, and importing that needs
`VK_EXT_image_drm_format_modifier` on the wgpu device. Create the unified host
device through `welding::build_dmabuf_capable_device`; Graft adds the complete
DMA-BUF extension set, including `VK_EXT_queue_family_foreign`.
wgpu exposes the extension as `VULKAN_EXTERNAL_MEMORY_DMA_BUF`. Graft also
acquires CEF's image from Vulkan's foreign queue family and registers the
resulting shader-readable state with wgpu. An implicit buffer is deliberately
treated as `DRM_FORMAT_MOD_LINEAR`.

[^zoomlevel]: `zoom` works anywhere. `zoom_level`, the getter, only reads
truly where the host thread is CEF's UI thread, because CEF documents
`GetZoomLevel` as UI-thread-only. `set_zoom_level`, the absolute setter, is
wired but not yet measured by a headed receipt.

[^auth]: `GetAuthCredentials` is registered and the answer path is
implemented: `NavigationEvent::AuthChallenged` plus `answer_auth` /
`cancel_auth`, held open only when `CefSurfaceConfig::handle_auth_challenges`
is set, and declined immediately otherwise so an unwired host fails requests
instead of hanging them. CEF has simply never been seen to call it. A probe
inside the handler counted zero invocations against a top-level 401 that
Chromium itself then failed with `ERR_INVALID_AUTH_CREDENTIALS`. Proxy
authentication is untested. Do not rely on this row.

[^linuxprint]: Linux CEF provides no native printer dialog. It requires an
embedder-owned `CefPrintHandler` to supply both the dialog and spooler, so
`print()` returns an explained unsupported error. `welding` does not silently
select a default printer or invoke `lp`.

[^devtools]: On CEF 151 and later, opening DevTools for a windowless browser
crashes the host process (segmentation fault, exit 139). The producer refuses
the native window and reports it unsupported; the DevTools protocol remains
supported for host-owned inspector UIs.

[^linuxcrash]: A renderer crash does not reach the host. Chromium logs
`Intentionally crashing` and then `Failed to send GetTerminationStatus request
to zygote`, and `OnRenderProcessTerminated` never fires, so `welding` has
nothing to report. `--no-zygote` does not change it.

The CEF runtime is explicit about its security posture: pass
`CefSandboxMode::UnsandboxedTrustedContent` to the subprocess entry point and
to `CefRuntimeConfig::new` to disable Chromium's process sandbox. That mode is
for trusted-content embedding, not arbitrary untrusted browsing.

## Checking it yourself

`demo-weld-linux` takes environment knobs so a battery can run unattended.
Input is scripted because a machine nobody is sitting at cannot click:

```sh
export WELD_URL=file:///path/to/testing/weld_input_probe.html
export WELD_SCALE=2                # force HiDPI on a 1x display
export WELD_CLICK_AT=100,100       # physical pixels
export WELD_WHEEL=-360             # scroll after the click
export WELD_KEY=k                  # then type one character
export WELD_TOUCH_AT=100,100       # direct touch contact in physical pixels
export WELD_DROP_FILE=/tmp/example  # staged Enter, Over, Drop at that point
export WELD_PAGE_DRAG=100,100,220,100 # source drag in physical pixels
export WELD_FINISH_PAGE_DRAG=1      # finish that source drag as a copy
export WELD_SCRIPT='({dpr: window.devicePixelRatio})'
export WELD_COOKIE_URL=https://example.com/
export WELD_SNAPSHOT=/tmp/page.png # private CDP screenshot helper
export WELD_CACHE_ROOT=/tmp/weld-cache
export WELD_PROFILE=/tmp/weld-cache/person-a
export WELD_TIMEOUT_SECS=45          # gracefully end a scripted battery
export WELD_SWITCHES=disable-popup-blocking,lang=en-GB
export WELD_SKIP_CASES="popup"       # explicit documented platform skips
export WELD_BACKGROUND=transparent # or rrggbb; unset = opaque white
```

Create the root or the profile's parent, but leave the final profile directory
absent. CEF creates that directory itself; pre-creating it makes Chrome reject
the named profile and fall back to `Default`.

The demo always adds `no-first-run` and `no-default-browser-check`, so a
fresh CEF profile cannot block inside `CefInitialize` before the demo timeout
starts. `WELD_SWITCHES` appends host-specific switches to those defaults.

`testing/weld_input_probe.html` reports what it received through
`document.title`, which comes back as a `TitleChanged` navigation event, so
every gesture becomes a checkable claim. `testing/weld_select_probe.html` does
the same for the popup path.

## Using it

Frames, and the popup widget surface that CEF paints separately:

```rust,ignore
// Every tick, after CefRuntime::do_message_loop_work().
if let Some(frame) = producer.acquire_frame(&host_ctx)? {
    // frame.texture / frame.view live on your wgpu device.
    self.frame = Some(frame);
}

// A <select> dropdown is its own surface. Draw it over the view at rect,
// and drop it when popup_rect() goes back to None.
if let Some(popup) = producer.acquire_popup(&host_ctx)? {
    self.popup = Some(popup);
}
if producer.popup_rect().is_none() {
    self.popup = None;
}
```

Input is in **physical** pixels, the units a window system gives you.
`scale_factor` tells CEF how many of those make one CSS pixel:

```rust,ignore
let config = CefSurfaceConfig {
    initial_url: "https://example.com".into(),
    initial_size: window.inner_size(),   // physical
    scale_factor: window.scale_factor() as f32,
    ..Default::default()
};
// and when the window moves to another display:
producer.set_scale_factor(new_scale)?;
```

Rendering the page to a PDF, and being someone else on the wire:

```rust,ignore
producer.print_to_pdf(Path::new("/tmp/page.pdf"))?;
// Completion arrives later, since Chromium answers asynchronously:
// NavigationEvent::PdfPrintFinished { path, ok }

// The user agent is process-wide, not per producer -- CEF takes it in
// CefSettings, so every producer under one runtime shares it.
let sandbox = CefSandboxMode::UnsandboxedTrustedContent;
let mut runtime = CefRuntimeConfig::new(&cef_path, sandbox);
runtime.user_agent_product = Some("MyApp/1.0".into());  // or user_agent for all of it
```

For the remaining W8 operations:

```rust,ignore
use welding::{
    DragEventKind, DragInput, DragOperations, DragPayload, EventModifiers,
    TouchInput, TouchPhase,
};

producer.send_touch_input(TouchInput {
    id: 1,
    x: 240.0,
    y: 160.0,
    radius_x: 8.0,
    radius_y: 8.0,
    rotation_angle: 0.0,
    pressure: 1.0,
    phase: TouchPhase::Started,
    modifiers: EventModifiers::default(),
})?;

producer.send_drag_input(DragInput {
    kind: DragEventKind::Enter,
    payload: Some(DragPayload::default()),
    x: 240,
    y: 160,
    modifiers: EventModifiers::default(),
    allowed_operations: DragOperations::COPY,
})?;

let requested = producer.request_snapshot_png()?;
if let Some(completion) = producer.poll_snapshot_png() {
    assert_eq!(completion.id, requested);
    assert!(completion.result?.starts_with(b"\x89PNG\r\n\x1a\n"));
}
```

`CefSurfaceConfig::user_data_dir` opts a producer into a persistent profile.
It must be absolute and below the process-wide `CefRuntimeConfig::cache_path`;
without it, each producer still receives a separate in-memory `RequestContext`.

The Chrome DevTools Protocol goes through unwrapped — the thing a system
webview cannot offer. JSON in, JSON out, exactly as the protocol documents it,
so an existing CDP client can drive it:

```rust,ignore
let config = CefSurfaceConfig {
    devtools_protocol: true,   // off by default: CDP is chatty
    ..Default::default()
};

producer.send_devtools_message(r#"{"id":1,"method":"Page.enable"}"#)?;

// Every tick. The queue is bounded, so a host that stops polling loses the
// oldest messages -- devtools_dropped() says how many, rather than hiding it.
while let Some(json) = producer.poll_devtools_message() {
    // {"id":1,"result":{...}} and {"method":"Page.loadEventFired",...}
}
```

A right-click gets no menu from CEF — it has nowhere to draw one under
windowless rendering — so `welding` suppresses it and hands the host what it
needs to draw its own:

```rust,ignore
if let NavigationEvent::ContextMenuRequested { x, y, targets, link_url, .. } = event {
    // x, y are physical pixels, like every other coordinate here.
    // targets is e.g. [Page, Frame, Link]; several apply at once.
    my_menu.open_at(x, y, &targets, &link_url);
}
```

Permission requests — camera, microphone, location, notifications — are
reported and denied unless the host opts in, because an unanswered request
leaves the page waiting forever:

```rust,ignore
let config = CefSurfaceConfig {
    handle_permission_requests: true,   // off by default: report and deny
    ..Default::default()
};

if let NavigationEvent::PermissionRequested { id, origin, permissions, .. } = event {
    // permissions is e.g. [PermissionKind::Geolocation]; anything this build
    // does not name still arrives, as PermissionKind::Other(bit).
    if trusted(&origin) { producer.grant_permission(id)?; }
    else { producer.deny_permission(id)?; }
}
```

Chromium remembers a decision per origin in the profile, so a granted
permission stays granted across runs sharing a `cache_path`.

Downloads are refused unless the host says where they may land. CEF asks for a
destination inside a callback it cancels the download without an answer to, and
that callback runs on the thread a host reply would have to
come back on — so the directory is policy, and the steering happens afterwards:

```rust,ignore
let config = CefSurfaceConfig {
    download_dir: Some("/home/me/Downloads".into()),  // None refuses downloads
    ..Default::default()
};

// Then, on ordinary ticks:
match event {
    NavigationEvent::DownloadStarted { id, destination_path, .. } => { /* show it */ }
    NavigationEvent::DownloadProgress { id, bytes_received, .. } => { /* at most 10/s */ }
    NavigationEvent::DownloadFinished { id, error, .. } => { /* error is Some on failure */ }
    NavigationEvent::DownloadCancelled { id, .. } => {}
    _ => {}
}
producer.pause_download(id)?;   // applied on that download's next update
producer.cancel_download(id)?;
```

The server's suggested filename only contributes its final component, so it
cannot place a file outside `download_dir`.

IME composition goes in as text, and the page sees a real composition:

```rust,ignore
producer.ime_set_composition("weldime", (7, 7))?;   // composing
producer.ime_commit_text("weldime")?;               // committed
// The page gets compositionstart, compositionupdate, textInput,
// compositionend, and the field ends up holding the text.
```

Cookies and script results are request-then-event, because CEF answers both
asynchronously and the calling thread *is* CEF's UI thread,
so blocking would wait on the loop carrying the answer:

```rust,ignore
producer.set_cookie("https://example.com/", &cookie)?;
producer.request_cookies(WebRequestId::new(41), Some("https://example.com/"))?;
producer.request_script_result(
    WebRequestId::new(42),
    "({title: document.title, n: 2+2})",
)?;

// later, on ordinary ticks:
while let Some(event) = producer.poll_web_event() {
    match event {
        CefSurfaceEvent::CookiesCompleted { id, result } => { /* ... */ }
        CefSurfaceEvent::ScriptCompleted { id, result } => {
            // Ok => {"title":"Example Domain","n":4}
        }
        CefSurfaceEvent::Navigation(event) => { /* ... */ }
        CefSurfaceEvent::WebMessage(message) => { /* ... */ }
        _ => {}
    }
}
```

The ID belongs to the caller and preserves the full `u64` range. Successful
submission means exactly one matching completion will be emitted. Immediate
failure emits none.

When the renderer dies, the browser survives and the host gets told what
happened. Recovering takes two steps, and the second one is easy to miss:

```rust,ignore
if let NavigationEvent::ContentProcessTerminated { status, .. } = event {
    // Not worth retrying an OutOfMemory: the retry reaches it again.
    if status != ProcessTerminationStatus::OutOfMemory {
        // Somewhere known-good. Reloading re-runs the page that just killed
        // the renderer, which kills its replacement too.
        producer.navigate_to_url(&home_url)?;
        // Painting is change-driven and the fresh renderer has nothing queued
        // for this surface, so without this the host presents its pre-crash
        // frame forever.
        producer.request_repaint()?;
    }
}
```

Reaching Chromium behaviour that has no CEF API:

```rust,ignore
let sandbox = CefSandboxMode::UnsandboxedTrustedContent;
let mut config = CefRuntimeConfig::new(&cef_path, sandbox);
config.command_line_switches = vec![("disable-popup-blocking".into(), None)];
```

Ask before you assume, and report the answer to your own users:

```rust,ignore
let caps = producer.capabilities();
// Every Supported here is pinned to a handler that exists; anything missing
// carries a reason string explaining why.
```

## CEF foibles

Four constraints govern every use of this crate.

### 1. The subprocess tax

CEF runs its renderer, GPU and utility work in separate processes. It starts
them by re-executing your binary, so `CefRuntime::execute_process_from` must be
the first thing in `main`, before winit, wgpu, or any thread pool:

```rust,no_run
fn main() {
    let cef_path = std::env::var("CEF_PATH").expect("CEF_PATH required");
    let sandbox = welding::CefSandboxMode::UnsandboxedTrustedContent;
    if let Some(code) = welding::CefRuntime::execute_process_from(cef_path.as_ref(), sandbox)
        .expect("failed to probe CEF subprocess role")
    {
        std::process::exit(code);
    }
    let config = welding::CefRuntimeConfig::new(cef_path, sandbox);
    // initialize CEF with config, then create browsers
}
```

A separate helper executable must call
`CefRuntime::try_run_subprocess(args, sandbox)`, not `cef_execute_process`
directly, or the renderer comes up with no handlers and anything needing it
(script results) never answers.

### 2. Sandbox policy

Sandbox policy is explicit and has no default. Pass the same local value to
the subprocess entry point and `CefRuntimeConfig::new`.

`CefSandboxMode::Sandboxed` sets `CefSettings.no_sandbox = 0`, and CEF uses its
native Chromium sandbox selection. It needs packaging that fits the chosen
sandbox and headed hardware proof before an application treats it as part of
its security boundary.

`CefSandboxMode::UnsandboxedTrustedContent` passes null `sandbox_info` and sets
`CefSettings.no_sandbox = 1`. It is intended only for trusted content and
demos, not arbitrary web content.

### 3. Handle lifetime

The resource `OnAcceleratedPaint` hands over is callback-scoped. `welding`
copies or retains it inside the callback and only ever exposes an owned
resource: `dup(2)`ed plane fds. Never hold CEF's own handle past the callback.

### 4. Distribution

CEF is not a system library. `libcef.so` ships with your application, and its
path goes to `CefRuntimeConfig`. Under the `cef-runtime` feature the `cef` /
`cef-dll-sys` crates download and link it at build time.

## Features

- `cef-runtime` (off by default) enables the real CEF integration. Without it
  the crate still compiles and every producer constructor returns a
  pending-wiring error; `CefSurfaceCapabilities::probe()` also reports the
  CEF-backed browser features as unsupported, which keeps `cargo check` cheap
  without overstating runtime support.
- `cpu-paint-fallback` (off by default) enables the slower `OnPaint` CPU-bitmap
  path, for when accelerated OSR is unavailable.

## License

MPL-2.0.
