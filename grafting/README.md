# grafting

Import native GPU textures (Linux DMABUF images) into host-owned `wgpu`
textures over Vulkan. This crate supports Linux with wgpu 30; it is empty on
other operating systems.

This crate is **framework-agnostic**: it can be used by any application that
needs to import externally-produced GPU content into wgpu. It is the interop
core of [`welding`](../welding/).

## What it does

A "producer" (a browser, a video decoder, etc.) renders into a native GPU
resource. This crate imports that resource into a `wgpu::Texture` owned by the
host application, enabling zero-copy compositing across API boundaries.

## Key types

- `HostWgpuContext` - wraps the host's `wgpu::Device` and `wgpu::Queue`
- `NativeFrame` - frame produced by the offscreen renderer
- `ImportedTexture` - the result of importing a `NativeFrame` into wgpu
- `ImportOptions` - reserved import options (currently empty)
- `CapabilityMatrix` - runtime query of what the current driver supports
- `InteropBackend` - detected backend (Vulkan)
- `FrameProducer` / `TextureImporter` - traits for the produce/import pipeline
- `WgpuTextureImporter` - default `TextureImporter` implementation
- `InteropSynchronizer` - trait for cross-API synchronization policies

## Native resource ownership

`NativeFrame` is move-only when it carries a native resource. Safe imports
consume the frame, so Graft closes a Vulkan descriptor on failed import and
hands it to the driver only after successful import. Raw native descriptors
are available only through explicitly `unsafe` constructors or import
functions. Their safety documentation names the owner and required lifetime;
use them only when an integration cannot transfer custody to Graft.

## Modules

- `vulkan_dmabuf` - owned DMABUF import, including explicit DRM modifiers,
  same-buffer multi-plane layouts, and foreign-queue acquisition. Use
  `create_dmabuf_host_context` when constructing the app's unified wgpu device;
  a default device does not enable `VK_EXT_queue_family_foreign`.
- `vulkan_surface` - exportable, single-plane linear RGBA8 DMA-BUF storage and
  its import side.

## Usage

```toml
[dependencies]
grafting = "0.6"
```

The host creates its Vulkan device with
`vulkan_dmabuf::create_dmabuf_host_context` before constructing its renderers.
`import_dmabuf` records foreign ownership acquisition through a wgpu-owned raw
command encoder and retains the image through submission completion. It does
not wait for queue idle. The producer must have completed its writes before
the frame is imported.

## Linux Vulkan export storage

`vulkan_surface::SharedVulkanSurface` allocates exportable, single-plane linear
RGBA8 DMA-BUF storage on a context from `create_dmabuf_host_context`. It queries
export/import support for the exact DRM modifier and image usage. `copy_from`
copies a texture on that device, releases ownership to FOREIGN/GENERAL, and
provides nonblocking `poll_ready`; `export_fd` refuses an unfinished frame.

`vulkan_surface::import_surface` consumes an owned descriptor after the host has
observed producer completion. Its `VulkanRelease` waits for a sealed queue fence
and destruction of every wgpu texture/view alias, then submits a real native
ownership release. Only completion of that release permits an acknowledgement.
The final consumer transition discards consumed pixels, so it does not assume a
particular final wgpu layout. Reuse always overwrites the complete image.

The host owns descriptor transport, trust, placement, leases, and stale-message
rejection. Calling the producer's unsafe `acknowledge_release` requires that
validated release witness from every importer. A dead peer is insufficient.
Unsupported devices refuse this path; it does not implement external semaphore
synchronization, modifier negotiation, cross-device qualification, or presentation.

## License

[MPL-2.0](../LICENSE)
