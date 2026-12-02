// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

//! Native GPU surface handles produced by CEF's `OnAcceleratedPaint` callback,
//! plus the wgpu import infrastructure.
//!
//! This is the CEF-shaped analogue of `wgpu-scry::native_frame` and
//! `wgpu-graft::grafting`: the producer gives us a borrowed native resource in
//! the paint callback, `weld` copies or retains that resource immediately, and
//! the host later receives an owned texture bound to its `wgpu::Device`.

use dpi::PhysicalSize;

// ── Backend detection ─────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum InteropBackend {
    Vulkan,
    Unknown,
}

impl InteropBackend {
    pub fn detect(device: &wgpu::Device) -> Self {
        // SAFETY: only queries whether the device is backed by Vulkan HAL.
        if unsafe { device.as_hal::<wgpu::wgc::api::Vulkan>() }.is_some() {
            return InteropBackend::Vulkan;
        }
        InteropBackend::Unknown
    }
}

// ── Native frame types ────────────────────────────────────────────────────────

/// A GPU surface resource originating from CEF's `OnAcceleratedPaint`
/// callback, ready to be imported into the host's wgpu pipeline.
#[derive(Debug)]
#[non_exhaustive]
pub enum NativeFrame {
    /// Linux: native pixmap / DMABUF planes from accelerated OSR.
    DmaBufImage(DmaBufImage),
    /// CPU bitmap from `OnPaint` (requires `feature = "cpu-paint-fallback"`).
    #[cfg(feature = "cpu-paint-fallback")]
    CpuBitmap(CpuBitmap),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum NativeFrameKind {
    DmaBufImage,
    #[cfg(feature = "cpu-paint-fallback")]
    CpuBitmap,
}

impl NativeFrame {
    pub fn kind(&self) -> NativeFrameKind {
        match self {
            NativeFrame::DmaBufImage(_) => NativeFrameKind::DmaBufImage,
            #[cfg(feature = "cpu-paint-fallback")]
            NativeFrame::CpuBitmap(_) => NativeFrameKind::CpuBitmap,
        }
    }

    pub fn size(&self) -> PhysicalSize<u32> {
        match self {
            NativeFrame::DmaBufImage(frame) => frame.size(),
            #[cfg(feature = "cpu-paint-fallback")]
            NativeFrame::CpuBitmap(frame) => frame.size,
        }
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        match self {
            NativeFrame::DmaBufImage(frame) => frame.format(),
            #[cfg(feature = "cpu-paint-fallback")]
            NativeFrame::CpuBitmap(frame) => frame.format,
        }
    }

    /// Pixel format metadata without exposing the selected wgpu major in the
    /// caller's type surface.
    pub fn pixel_format(&self) -> NativeFramePixelFormat {
        NativeFramePixelFormat::from_wgpu(self.format())
    }

    pub fn generation(&self) -> u64 {
        match self {
            NativeFrame::DmaBufImage(frame) => frame.generation(),
            #[cfg(feature = "cpu-paint-fallback")]
            NativeFrame::CpuBitmap(frame) => frame.generation,
        }
    }
}

/// Pixel format metadata that does not depend on a specific wgpu texture type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum NativeFramePixelFormat {
    Rgba8Unorm,
    Rgba8UnormSrgb,
    Bgra8Unorm,
    Bgra8UnormSrgb,
    /// The frame uses a format this neutral metadata vocabulary cannot name.
    Unsupported,
}

impl NativeFramePixelFormat {
    fn from_wgpu(format: wgpu::TextureFormat) -> Self {
        match format {
            wgpu::TextureFormat::Rgba8Unorm => Self::Rgba8Unorm,
            wgpu::TextureFormat::Rgba8UnormSrgb => Self::Rgba8UnormSrgb,
            wgpu::TextureFormat::Bgra8Unorm => Self::Bgra8Unorm,
            wgpu::TextureFormat::Bgra8UnormSrgb => Self::Bgra8UnormSrgb,
            _ => Self::Unsupported,
        }
    }
}

#[cfg(test)]
mod pixel_format_tests {
    use super::*;

    #[test]
    fn neutral_format_names_every_cef_frame_format() {
        assert_eq!(
            NativeFramePixelFormat::from_wgpu(wgpu::TextureFormat::Rgba8Unorm),
            NativeFramePixelFormat::Rgba8Unorm
        );
        assert_eq!(
            NativeFramePixelFormat::from_wgpu(wgpu::TextureFormat::Rgba8UnormSrgb),
            NativeFramePixelFormat::Rgba8UnormSrgb
        );
        assert_eq!(
            NativeFramePixelFormat::from_wgpu(wgpu::TextureFormat::Bgra8Unorm),
            NativeFramePixelFormat::Bgra8Unorm
        );
        assert_eq!(
            NativeFramePixelFormat::from_wgpu(wgpu::TextureFormat::Bgra8UnormSrgb),
            NativeFramePixelFormat::Bgra8UnormSrgb
        );
        assert_eq!(
            NativeFramePixelFormat::from_wgpu(wgpu::TextureFormat::Depth32Float),
            NativeFramePixelFormat::Unsupported
        );
    }
}

/// One plane of a DMABUF-backed image.
///
/// The plane is copyable metadata only. `buffer_index` selects the owned
/// descriptor in [`DmaBufImage`]'s buffer table, so dropping a standalone plane
/// never owns or leaks a file descriptor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DmaBufPlane {
    /// Index into `DmaBufImage`'s owned buffer table.
    buffer_index: usize,
    /// Byte offset into the dmabuf where the plane data starts.
    offset: u64,
    /// Byte size of the plane.
    size: u64,
    /// Row stride in bytes.
    stride: u32,
}

impl DmaBufPlane {
    pub fn new(buffer_index: usize, offset: u64, size: u64, stride: u32) -> Self {
        Self {
            buffer_index,
            offset,
            size,
            stride,
        }
    }

    pub fn buffer_index(&self) -> usize {
        self.buffer_index
    }

    pub fn offset(&self) -> u64 {
        self.offset
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    pub fn stride(&self) -> u32 {
        self.stride
    }
}

#[derive(Debug)]
pub struct DmaBufImage {
    buffers: Vec<std::os::fd::OwnedFd>,
    planes: Vec<DmaBufPlane>,
    size: PhysicalSize<u32>,
    format: wgpu::TextureFormat,
    drm_format: u32,
    modifier: u64,
    generation: u64,
}

impl DmaBufImage {
    pub fn planes(&self) -> &[DmaBufPlane] {
        &self.planes
    }

    /// The owned descriptor table that [`DmaBufPlane::buffer_index`] points
    /// into. Lets a host pass the image to another process without importing it.
    pub fn buffers(&self) -> &[std::os::fd::OwnedFd] {
        &self.buffers
    }

    pub fn size(&self) -> PhysicalSize<u32> {
        self.size
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    pub fn drm_format(&self) -> u32 {
        self.drm_format
    }

    pub fn modifier(&self) -> u64 {
        self.modifier
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Move the owned buffer table and plane metadata to the Linux importer.
    pub(crate) fn into_owned_parts(self) -> (Vec<std::os::fd::OwnedFd>, Vec<DmaBufPlane>) {
        (self.buffers, self.planes)
    }
}

#[cfg(feature = "cpu-paint-fallback")]
#[derive(Clone, Debug)]
pub struct CpuBitmap {
    /// BGRA8 pixel data (matches CEF's OnPaint buffer format).
    pub data: Vec<u8>,
    pub size: PhysicalSize<u32>,
    pub format: wgpu::TextureFormat,
    pub generation: u64,
}

/// Single-slot latest-frame mailbox used by the CEF render callback and host
/// thread. New paints replace old paints; browser hosts normally only want the
/// newest frame available at render time.
#[derive(Debug, Default)]
pub struct PendingFrameSlot {
    frame: Option<NativeFrame>,
    next_generation: u64,
}

impl PendingFrameSlot {
    pub fn next_generation(&mut self) -> u64 {
        self.next_generation += 1;
        self.next_generation
    }

    pub fn store(&mut self, frame: NativeFrame) {
        self.frame = Some(frame);
    }

    pub fn take(&mut self) -> Option<NativeFrame> {
        self.frame.take()
    }

    pub fn has_frame(&self) -> bool {
        self.frame.is_some()
    }
}

// ── Host context ──────────────────────────────────────────────────────────────

/// Wraps the host's wgpu device and queue alongside the detected interop backend.
/// Passed to [`WgpuTextureImporter::import`] and [`CefSurfaceProducer::acquire_frame`].
#[derive(Clone)]
pub struct HostWgpuContext {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub backend: InteropBackend,
}

impl HostWgpuContext {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Self {
        let backend = InteropBackend::detect(&device);
        HostWgpuContext {
            device,
            queue,
            backend,
        }
    }
}

// ── Import result ─────────────────────────────────────────────────────────────

pub struct ImportedTexture {
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub size: wgpu::Extent3d,
    pub format: wgpu::TextureFormat,
    pub generation: u64,
}

// ── Importer ─────────────────────────────────────────────────────────────────

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ImportError {
    #[error("backend mismatch: frame is {frame:?} but wgpu reports {wgpu:?}")]
    BackendMismatch {
        frame: NativeFrameKind,
        wgpu: InteropBackend,
    },
    #[error("invalid native frame: {0}")]
    InvalidFrame(&'static str),
    #[error("native import is not implemented for {0:?}")]
    Unsupported(NativeFrameKind),
    #[error("Vulkan external memory import failed: {0}")]
    VulkanImport(String),
    #[error("wgpu-hal error: {0}")]
    Hal(String),
}

// ── Platform import paths ─────────────────────────────────────────────────────

mod vulkan_dmabuf;

pub use vulkan_dmabuf::build_dmabuf_capable_device;

// ── Importer ─────────────────────────────────────────────────────────────────

/// Converts a [`NativeFrame`] into an [`ImportedTexture`] bound to the host's
/// wgpu device. The import path is chosen by the frame kind and the detected
/// backend in [`HostWgpuContext`].
pub struct WgpuTextureImporter;

impl WgpuTextureImporter {
    pub fn import(
        frame: NativeFrame,
        ctx: &HostWgpuContext,
    ) -> Result<ImportedTexture, ImportError> {
        match frame {
            NativeFrame::DmaBufImage(f) => vulkan_dmabuf::import_vulkan(f, ctx),
            #[cfg(feature = "cpu-paint-fallback")]
            NativeFrame::CpuBitmap(f) => Self::upload_cpu(f, ctx),
        }
    }

    #[cfg(feature = "cpu-paint-fallback")]
    fn upload_cpu(frame: CpuBitmap, ctx: &HostWgpuContext) -> Result<ImportedTexture, ImportError> {
        let size = wgpu::Extent3d {
            width: frame.size.width,
            height: frame.size.height,
            depth_or_array_layers: 1,
        };
        let texture = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cef_cpu_bitmap"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: frame.format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        ctx.queue.write_texture(
            texture.as_image_copy(),
            &frame.data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(frame.size.width * 4),
                rows_per_image: None,
            },
            size,
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Ok(ImportedTexture {
            texture,
            view,
            size,
            format: frame.format,
            generation: frame.generation,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_dmabuf_frame(size: PhysicalSize<u32>, generation: u64) -> NativeFrame {
        NativeFrame::DmaBufImage(DmaBufImage {
            buffers: Vec::new(),
            planes: Vec::new(),
            size,
            format: wgpu::TextureFormat::Bgra8Unorm,
            drm_format: 0,
            modifier: 0,
            generation,
        })
    }

    #[test]
    fn pending_frame_slot_keeps_latest_frame() {
        let mut slot = PendingFrameSlot::default();
        let first = slot.next_generation();
        slot.store(empty_dmabuf_frame(PhysicalSize::new(10, 10), first));
        let second = slot.next_generation();
        slot.store(empty_dmabuf_frame(PhysicalSize::new(20, 10), second));

        let frame = slot.take().expect("latest frame should be present");
        assert_eq!(frame.generation(), second);
        assert_eq!(frame.size(), PhysicalSize::new(20, 10));
        assert!(!slot.has_frame());
    }
}
