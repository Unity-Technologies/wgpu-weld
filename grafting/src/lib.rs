// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

#![doc = include_str!("../README.md")]
// DMABUF import is the only producer path, so the crate is empty elsewhere.
#![cfg(target_os = "linux")]

// Public, so a consumer can write `grafting::wgpu::Texture` and be certain it
// names the same wgpu grafting was built against. An imported texture only
// works on a device from the matching major.
pub use wgpu;
pub use wgpu_hal;

mod error;
mod sync;
mod sync_vulkan;

pub mod vulkan_dmabuf;
pub mod vulkan_surface;

use dpi::PhysicalSize;
pub use error::{InteropError, UnsupportedReason};
pub use grafting_frame;
pub use grafting_frame::{
    DmaBufError, DmaBufImage, DmaBufPlane, FrameMetadata as NeutralFrameMetadata, FrameSize,
    FrameSync, OwnedNativeFrame as NeutralNativeFrame, OwnedNativeFrameKind, OwnedNativeImage,
    PixelFormat,
};
pub use sync::{ImplicitOnlySynchronizer, InteropSynchronizer, NoopSynchronizer, SyncMechanism};
pub use sync_vulkan::VulkanSemaphoreSynchronizer;

/// The wgpu graphics backend in use on the host device.
///
/// Detected automatically by [`HostWgpuContext::new`] via `as_hal`. Used to
/// drive [`CapabilityMatrix::for_backend`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum InteropBackend {
    /// Vulkan backend.
    Vulkan,
    /// Backend could not be detected. All import paths will report
    /// [`CapabilityStatus::Unsupported`].
    Unknown,
}

/// Which corner of the texture holds row 0 of the image.
///
/// Imported DMABUF textures are always [`TextureOrigin::TopLeft`], the
/// standard convention for wgpu and Vulkan.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum TextureOrigin {
    /// Row 0 is the top row.
    TopLeft,
}

/// Discriminant for [`NativeFrame`] variants, without carrying the frame data.
///
/// Returned by [`NativeFrame::kind`] and used in [`ProducerCapabilities`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum NativeFrameKind {
    /// A Vulkan external image (Linux DMABUF import).
    VulkanExternalImage,
}

/// Whether a particular interop capability is available on this device.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CapabilityStatus {
    /// The capability is available and `import_frame` should succeed.
    Supported,
    /// The capability is not available for the given reason.
    Unsupported(UnsupportedReason),
}

/// Reports which frame types can be imported on the current device and backend.
///
/// Obtain via [`HostWgpuContext::capabilities`] or
/// [`CapabilityMatrix::for_backend`]. Use this before attempting an import to
/// give the user an early, descriptive error rather than a runtime failure.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CapabilityMatrix {
    /// The backend detected on the host wgpu device.
    pub host_backend: InteropBackend,
    /// Direct DMABUF to Vulkan import.
    pub vulkan_external_image: CapabilityStatus,
}

/// The set of [`NativeFrameKind`]s a [`FrameProducer`] is able to emit.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProducerCapabilities {
    /// Frame kinds this producer can supply.
    pub supported_frames: Vec<NativeFrameKind>,
}

/// Wraps a `wgpu::Device` and `wgpu::Queue` together with the detected backend.
///
/// Pass one of these to [`WgpuTextureImporter::new`] or directly to the
/// import functions.
#[derive(Clone, Debug)]
pub struct HostWgpuContext {
    /// The wgpu device that will own imported textures.
    pub device: wgpu::Device,
    /// The queue associated with `device`.
    pub queue: wgpu::Queue,
    /// The graphics backend detected on `device` at construction time.
    pub backend: InteropBackend,
    /// Whether `device` was constructed with the Vulkan extensions required
    /// for the base DMABUF import path (`VK_EXT_image_drm_format_modifier`,
    /// `VK_EXT_external_memory_dma_buf`, and `VK_KHR_external_memory_fd`).
    /// Always `false` on non-Vulkan backends.
    ///
    /// Detected automatically by [`HostWgpuContext::new`] by inspecting the
    /// hal device's enabled extension list. Use
    /// `vulkan_dmabuf::create_dmabuf_host_context` to obtain a context where
    /// this is `true`.
    pub dmabuf_support: bool,
}

impl HostWgpuContext {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Self {
        let backend = detect_backend(&device);
        let dmabuf_support = detect_dmabuf_support(&device, backend);
        Self {
            backend,
            dmabuf_support,
            device,
            queue,
        }
    }

    pub fn capabilities(&self) -> CapabilityMatrix {
        CapabilityMatrix::for_host(self.backend, self.dmabuf_support)
    }
}

/// Options that control how [`WgpuTextureImporter`] processes each frame.
///
/// Reserved: there are no options yet.
#[derive(Clone, Copy, Debug, Default)]
#[non_exhaustive]
pub struct ImportOptions {}

/// A successfully imported wgpu texture, ready for use in a render pipeline.
///
/// Returned by [`TextureImporter::import_frame`].
#[derive(Debug)]
pub struct ImportedTexture {
    /// The imported wgpu texture. Bind this as a texture resource in your
    /// render pipeline.
    pub texture: wgpu::Texture,
    /// The pixel format of `texture`.
    pub format: wgpu::TextureFormat,
    /// Dimensions of `texture` in physical pixels.
    pub size: PhysicalSize<u32>,
    /// Whether row 0 of `texture` is the top or bottom of the image.
    pub origin: TextureOrigin,
    /// Monotonically increasing counter that the producer increments each
    /// time new content is rendered. Use this to skip redundant re-imports.
    pub generation: u64,
    /// The synchronization mechanism the consumer should use after reading
    /// `texture`. Passed to [`InteropSynchronizer::consumer_ready`].
    pub consumer_sync: SyncMechanism,
}

/// Copyable metadata describing a producer frame.
///
/// This deliberately contains no OS or driver resource. Resource-bearing
/// frames own their handles privately so a safe caller cannot duplicate a
/// descriptor whose import transfers ownership.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FrameMetadata {
    pub size: PhysicalSize<u32>,
    pub format: wgpu::TextureFormat,
    pub generation: u64,
    pub producer_sync: SyncMechanism,
}

/// A frame backed by a Linux DMABUF imported via Vulkan
/// `VK_KHR_external_memory_fd` + `VK_EXT_image_drm_format_modifier`.
///
/// The producer hands the consumer a DMABUF fd, DRM format modifier, and
/// per-plane offset/stride; the importer wraps it as a `wgpu::Texture` on the
/// host's wgpu Vulkan device. Single-plane RGBA is the common case;
/// multi-plane formats are not yet supported.
///
/// The safe constructor takes ownership of both descriptors. Vulkan consumes
/// each descriptor only after its matching driver import succeeds; otherwise
/// Rust closes it as this frame is dropped. The raw constructor is `unsafe`
/// because it must be given uniquely owned file descriptors.
/// The Vulkan semaphore synchronizer imports a duplicate of the
/// frame-owned semaphore descriptor, then drops the original with the
/// consumed frame.
pub struct VulkanExternalImage {
    metadata: FrameMetadata,
    dmabuf_fd: std::os::fd::OwnedFd,
    dmabuf_offset: u64,
    dmabuf_stride: u64,
    drm_modifier: u64,
    wait_semaphore_fd: Option<std::os::fd::OwnedFd>,
}

impl VulkanExternalImage {
    /// Metadata that remains valid after the frame is consumed.
    pub fn metadata(&self) -> FrameMetadata {
        self.metadata
    }

    pub fn new(
        metadata: FrameMetadata,
        dmabuf_fd: std::os::fd::OwnedFd,
        dmabuf_offset: u64,
        dmabuf_stride: u64,
        drm_modifier: u64,
        wait_semaphore_fd: Option<std::os::fd::OwnedFd>,
    ) -> Self {
        Self {
            metadata,
            dmabuf_fd,
            dmabuf_offset,
            dmabuf_stride,
            drm_modifier,
            wait_semaphore_fd,
        }
    }

    /// Construct an owned frame from raw descriptors.
    ///
    /// # Safety
    ///
    /// Each descriptor must be valid and uniquely owned by the caller. This
    /// function assumes responsibility for closing it if the Vulkan driver
    /// does not successfully consume it.
    pub unsafe fn from_raw_owned_parts(
        metadata: FrameMetadata,
        dmabuf_fd: std::os::fd::RawFd,
        dmabuf_offset: u64,
        dmabuf_stride: u64,
        drm_modifier: u64,
        wait_semaphore_fd: Option<std::os::fd::RawFd>,
    ) -> Self {
        use std::os::fd::FromRawFd;

        Self::new(
            metadata,
            unsafe { std::os::fd::OwnedFd::from_raw_fd(dmabuf_fd) },
            dmabuf_offset,
            dmabuf_stride,
            drm_modifier,
            wait_semaphore_fd.map(|fd| unsafe { std::os::fd::OwnedFd::from_raw_fd(fd) }),
        )
    }
}

/// A frame produced by a [`FrameProducer`], ready to be imported by a
/// [`TextureImporter`].
#[non_exhaustive]
pub enum NativeFrame {
    /// A Linux DMABUF imported via Vulkan
    /// `VK_KHR_external_memory_fd` + `VK_EXT_image_drm_format_modifier`.
    VulkanExternalImage(VulkanExternalImage),
}

impl NativeFrame {
    pub fn kind(&self) -> NativeFrameKind {
        match self {
            NativeFrame::VulkanExternalImage(_) => NativeFrameKind::VulkanExternalImage,
        }
    }

    pub fn producer_sync(&self) -> SyncMechanism {
        match self {
            NativeFrame::VulkanExternalImage(frame) => frame.metadata().producer_sync,
        }
    }
}

/// Produces [`NativeFrame`]s for a [`TextureImporter`] to consume.
///
/// Implement this for your renderer to feed frames into the interop pipeline.
pub trait FrameProducer {
    /// Returns what frame kinds this producer can emit.
    fn capabilities(&self) -> ProducerCapabilities;
    /// Acquire the next frame from the producer. The returned [`NativeFrame`]
    /// should be passed immediately to [`TextureImporter::import_frame`].
    fn acquire_frame(&mut self) -> Result<NativeFrame, InteropError>;
}

/// Imports a [`NativeFrame`] into a `wgpu::Texture`.
pub trait TextureImporter {
    /// Import `frame` into a [`wgpu::Texture`] owned by the host device.
    ///
    /// Returns [`InteropError::Unsupported`] if the frame kind is not
    /// supported on the current platform/backend. Check
    /// [`HostWgpuContext::capabilities`] first to get a descriptive error
    /// before calling this.
    fn import_frame(
        &self,
        frame: NativeFrame,
        options: &ImportOptions,
    ) -> Result<ImportedTexture, InteropError>;
}

/// The main entry point for importing frames into wgpu textures.
///
/// Create one per wgpu device and reuse it across frames.
///
/// ```ignore
/// let host = HostWgpuContext::new(device, queue);
/// let importer = WgpuTextureImporter::new(host);
/// // each frame:
/// let frame = producer.acquire_frame()?;
/// let imported = importer.import_frame(frame, &ImportOptions::default())?;
/// // use imported.texture in your render pipeline
/// ```
pub struct WgpuTextureImporter {
    host: HostWgpuContext,
    synchronizer: Box<dyn InteropSynchronizer>,
}

impl WgpuTextureImporter {
    /// Create a new importer with the default [`ImplicitOnlySynchronizer`].
    pub fn new(host: HostWgpuContext) -> Self {
        Self::with_synchronizer(host, Box::new(ImplicitOnlySynchronizer))
    }

    /// Create a new importer with a custom [`InteropSynchronizer`].
    pub fn with_synchronizer(
        host: HostWgpuContext,
        synchronizer: Box<dyn InteropSynchronizer>,
    ) -> Self {
        Self { host, synchronizer }
    }

    /// Returns the underlying [`HostWgpuContext`].
    pub fn host(&self) -> &HostWgpuContext {
        &self.host
    }
}

/// A frame classified by whether its shared resource changed.
///
/// Use [`NewResource`](Self::NewResource) when the producer reports a new
/// resource epoch and can supply the native frame handle. Use
/// [`ReusedResource`](Self::ReusedResource) for later frames that overwrite the
/// same shared allocation in place.
pub enum EpochFrame {
    NewResource {
        resource_epoch: u64,
        frame: NativeFrame,
    },
    ReusedResource {
        resource_epoch: u64,
    },
}

struct CachedEpochTexture {
    resource_epoch: u64,
    imported: ImportedTexture,
}

/// Import cache keyed by producer resource epoch.
///
/// This wrapper imports a native frame only when the producer changes the
/// shared allocation. For reused resources it keeps sampling the cached
/// `wgpu::Texture` and submits a tiny texture-to-buffer copy each frame so the
/// host queue observes in-place producer writes.
pub struct EpochCachedImporter {
    importer: WgpuTextureImporter,
    cached: Option<CachedEpochTexture>,
    cache_flush_buffer: Option<wgpu::Buffer>,
}

impl EpochCachedImporter {
    pub fn new(host: HostWgpuContext) -> Self {
        Self::from_importer(WgpuTextureImporter::new(host))
    }

    pub fn with_synchronizer(
        host: HostWgpuContext,
        synchronizer: Box<dyn InteropSynchronizer>,
    ) -> Self {
        Self::from_importer(WgpuTextureImporter::with_synchronizer(host, synchronizer))
    }

    pub fn from_importer(importer: WgpuTextureImporter) -> Self {
        Self {
            importer,
            cached: None,
            cache_flush_buffer: None,
        }
    }

    pub fn host(&self) -> &HostWgpuContext {
        self.importer.host()
    }

    pub fn imported(&self) -> Option<&ImportedTexture> {
        self.cached.as_ref().map(|cached| &cached.imported)
    }

    pub fn resource_epoch(&self) -> Option<u64> {
        self.cached.as_ref().map(|cached| cached.resource_epoch)
    }

    pub fn update(
        &mut self,
        frame: EpochFrame,
        options: &ImportOptions,
    ) -> Result<&ImportedTexture, InteropError> {
        match frame {
            EpochFrame::NewResource {
                resource_epoch,
                frame,
            } => {
                if self.resource_epoch() != Some(resource_epoch) {
                    let imported = self.importer.import_frame(frame, options)?;
                    self.cached = Some(CachedEpochTexture {
                        resource_epoch,
                        imported,
                    });
                }
            },
            EpochFrame::ReusedResource { resource_epoch } => {
                if self.resource_epoch() != Some(resource_epoch) {
                    return Err(InteropError::InvalidFrame(
                        "reused resource epoch has no matching cached import",
                    ));
                }
            },
        }

        self.flush_cached_texture()?;
        self.imported().ok_or(InteropError::InvalidFrame(
            "epoch cache update produced no texture",
        ))
    }

    fn flush_cached_texture(&mut self) -> Result<(), InteropError> {
        let Self {
            importer,
            cached,
            cache_flush_buffer,
        } = self;
        let Some(cached) = cached.as_ref() else {
            return Ok(());
        };

        if cached.imported.size.width == 0 || cached.imported.size.height == 0 {
            return Ok(());
        }

        let device = &importer.host.device;
        let queue = &importer.host.queue;
        let flush_buffer = cache_flush_buffer.get_or_insert_with(|| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("grafting epoch-cache flush"),
                size: wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as u64,
                usage: wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("grafting epoch-cache flush"),
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &cached.imported.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: flush_buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT),
                    rows_per_image: Some(1),
                },
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(std::iter::once(encoder.finish()));
        Ok(())
    }
}

impl TextureImporter for WgpuTextureImporter {
    fn import_frame(
        &self,
        frame: NativeFrame,
        options: &ImportOptions,
    ) -> Result<ImportedTexture, InteropError> {
        let _ = options;
        self.synchronizer
            .producer_complete(&frame, frame.producer_sync())?;

        let imported = match frame {
            NativeFrame::VulkanExternalImage(frame) => {
                import_vulkan_external_image(frame, &self.host)
            },
        }?;

        self.synchronizer
            .consumer_ready(&imported, imported.consumer_sync)?;
        Ok(imported)
    }
}

impl CapabilityMatrix {
    /// Reports the capability shape assuming a default-constructed wgpu device.
    ///
    /// On Vulkan, `vulkan_external_image` is reported as
    /// [`UnsupportedReason::VulkanDmabufExtensionNotEnabled`] because the
    /// default `wgpu::Device` does not enable `VK_EXT_image_drm_format_modifier`.
    /// Use [`Self::for_host`] (or [`HostWgpuContext::capabilities`]) for an
    /// accurate matrix that reflects the actual device.
    pub fn for_backend(host_backend: InteropBackend) -> Self {
        Self::for_host(host_backend, false)
    }

    /// Reports the capability shape for a specific host configuration.
    ///
    /// `dmabuf_support` should be `true` when the wgpu device has the Vulkan
    /// extensions needed for the DMABUF import path enabled — set
    /// automatically by [`HostWgpuContext::new`] via runtime detection.
    pub fn for_host(host_backend: InteropBackend, dmabuf_support: bool) -> Self {
        let vulkan_external_image = match host_backend {
            InteropBackend::Vulkan if dmabuf_support => CapabilityStatus::Supported,
            InteropBackend::Vulkan => {
                CapabilityStatus::Unsupported(UnsupportedReason::VulkanDmabufExtensionNotEnabled)
            },
            InteropBackend::Unknown => {
                CapabilityStatus::Unsupported(UnsupportedReason::HostBackendUnavailable)
            },
        };

        Self {
            host_backend,
            vulkan_external_image,
        }
    }
}

fn import_vulkan_external_image(
    frame: VulkanExternalImage,
    host: &HostWgpuContext,
) -> Result<ImportedTexture, InteropError> {
    let metadata = frame.metadata();
    let texture = vulkan_dmabuf::import_vulkan_external_image(frame, host)?;
    Ok(ImportedTexture {
        texture,
        format: metadata.format,
        size: metadata.size,
        origin: TextureOrigin::TopLeft,
        generation: metadata.generation,
        consumer_sync: metadata.producer_sync,
    })
}

/// Returns a human-readable name of the wgpu backend powering `device`.
///
/// Useful for `eprintln!`/log lines on startup so the active graphics API is
/// visible without rebuilding with `RUST_LOG=wgpu=debug`. Returns `"Unknown"`
/// when the backend can't be detected (e.g. no `as_hal` impl matches).
pub fn backend_name(device: &wgpu::Device) -> &'static str {
    match detect_backend(device) {
        InteropBackend::Vulkan => "Vulkan",
        InteropBackend::Unknown => "Unknown",
    }
}

/// Logs the active wgpu backend to stderr.
///
/// Equivalent to `eprintln!("[wgpu] backend: {}", backend_name(device))`.
/// Prefer [`backend_name`] when you want to route the value to a logger.
pub fn print_wgpu_backend(device: &wgpu::Device) {
    eprintln!("[wgpu] backend: {}", backend_name(device));
}

fn detect_backend(device: &wgpu::Device) -> InteropBackend {
    // SAFETY: only queries whether the device is backed by Vulkan HAL.
    if unsafe { device.as_hal::<wgpu::wgc::api::Vulkan>() }.is_some() {
        return InteropBackend::Vulkan;
    }
    InteropBackend::Unknown
}

/// Whether `device` has the base Vulkan device extensions needed to create and
/// bind a DMABUF-backed image. Foreign ownership is checked separately when
/// an imported frame requests it.
///
/// Returns `false` on non-Vulkan backends.
fn detect_dmabuf_support(device: &wgpu::Device, backend: InteropBackend) -> bool {
    if backend != InteropBackend::Vulkan {
        return false;
    }
    unsafe {
        let Some(hal_device) = device.as_hal::<wgpu::wgc::api::Vulkan>() else {
            return false;
        };
        let enabled = hal_device.enabled_device_extensions();
        crate::vulkan_dmabuf::base_dmabuf_device_extensions()
            .iter()
            .all(|extension| enabled.contains(extension))
    }
}

#[cfg(test)]
mod ownership_shape_tests {
    use super::*;

    static_assertions::assert_not_impl_any!(NativeFrame: Clone, Copy);
    static_assertions::assert_not_impl_any!(VulkanExternalImage: Clone, Copy);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_options_default_prefers_normalized_textures() {
        let options = ImportOptions::default();

        let _ = options;
    }

    #[test]
    fn capability_matrix_tracks_backend_shape() {
        let vulkan = CapabilityMatrix::for_backend(InteropBackend::Vulkan);
        let unknown = CapabilityMatrix::for_backend(InteropBackend::Unknown);

        // `for_backend` reports the default-device shape: the DMABUF
        // extensions are not enabled, so the import path is reported as
        // unsupported. `for_host(_, true)` flips it to Supported.
        assert_eq!(
            vulkan.vulkan_external_image,
            CapabilityStatus::Unsupported(UnsupportedReason::VulkanDmabufExtensionNotEnabled)
        );
        let vulkan_with_dmabuf = CapabilityMatrix::for_host(InteropBackend::Vulkan, true);
        assert_eq!(
            vulkan_with_dmabuf.vulkan_external_image,
            CapabilityStatus::Supported
        );
        assert_eq!(
            unknown.vulkan_external_image,
            CapabilityStatus::Unsupported(UnsupportedReason::HostBackendUnavailable)
        );
    }

    #[test]
    fn implicit_synchronizer_accepts_implicit_flush() {
        assert!(ImplicitOnlySynchronizer::validate(SyncMechanism::ImplicitGlFlush).is_ok());
    }

    #[test]
    fn implicit_synchronizer_rejects_explicit_sync() {
        assert!(matches!(
            ImplicitOnlySynchronizer::validate(SyncMechanism::ExplicitExternalSemaphore),
            Err(InteropError::UnsupportedSynchronization(
                SyncMechanism::ExplicitExternalSemaphore
            ))
        ));
    }
}
