# wgpu-weld

Weld Chromium Embedded Framework (CEF) rendered output into wgpu-importable
GPU textures via CEF's accelerated off-screen rendering. The
[`welding`](welding/) library bundles Chromium through CEF and routes its
paint output into host-owned wgpu textures, so an app can render live web
content inside its own pipeline.

This is a fork of [merely-made/wgpu-weld](https://github.com/merely-made/wgpu-weld),
trimmed to one target: Linux, Vulkan, wgpu 30. The original project covers
Windows and macOS and several wgpu versions; this tree removes that code. See
upstream for those platforms.

| Crate | What it is |
| --- | --- |
| [`welding`](welding/) | CEF producer: accelerated paint, input, cookies, downloads, DevTools protocol |
| [`grafting`](grafting/) | Imports Linux DMABUF images into host-owned wgpu textures over Vulkan |
| [`grafting-frame`](grafting-frame/) | wgpu-free ownership types for native frames and their synchronization |
| `demo-weld-linux` | Demo and pixel fixture: CEF rendered into a wgpu surface |

All crates are empty on other operating systems, so `cargo check` stays cheap
elsewhere. Linux is the only supported target.

## Use

Three constraints govern every consumer (details in
[`welding/README.md`](welding/README.md)):

1. CEF re-executes the host binary for its subprocesses: call
   `CefRuntime::execute_process_from(..., sandbox)` first thing in `main()`
   and exit if it returns an exit code.
2. Choose a sandbox policy explicitly and pass the same value to the process
   entry point and `CefRuntimeConfig::new`. The fallback
   `UnsandboxedTrustedContent` mode is for trusted content.
3. CEF's paint handles are callback-scoped: `welding` takes ownership inside
   the callback and exposes only owned resources.

CEF is not a system library: ship libcef with the app and point `CEF_PATH` at
the CEF binary distribution that matches the resolved `cef` crate.

```toml
[dependencies]
welding = { version = "0.15", features = ["cef-runtime"] }
```

```sh
cargo check -p welding                          # no CEF needed
cargo check -p welding --features cef-runtime   # real integration
cargo run -p demo-weld-linux
```

Without the `cef-runtime` feature the library compiles with no CEF
distribution; producer constructors return a pending-wiring error, and the
capability probe reports the CEF-backed browser features as unsupported.

## License

MPL-2.0 ([LICENSE](LICENSE)). See [NOTICE](NOTICE) for attribution.

## Local checks

Enable the commit checks with `prek install --allow-missing-config`; run
`prek run --all-files` alongside the existing local gates. Check definitions
live in `.pre-commit-config.yaml`, with source-size exclusions and exceptions
in `line-ceiling.toml`.
