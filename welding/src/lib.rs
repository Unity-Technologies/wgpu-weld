// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

#![doc = include_str!("../README.md")]
// CEF accelerated paint is wired for Linux only; the crate is empty elsewhere.
#![cfg(target_os = "linux")]
// The subprocess-tax doc examples exist to show WHERE in `main` the call must
// sit, so their `fn main` wrapper is the point, not boilerplate.
#![allow(clippy::needless_doctest_main)]

// Public re-exports let hosts name the exact Device/Texture types welding
// expects.
pub use wgpu;
pub use wgpu_hal;

// File-descriptor numbers are process-wide and may be reused immediately after
// close. Tests which assert descriptor ownership must share one lock across
// modules or a parallel test can make a closed descriptor appear live again.
#[cfg(test)]
pub(crate) fn lock_fd_table() -> std::sync::MutexGuard<'static, ()> {
    static FD_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    FD_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub mod error;
pub mod native_frame;
pub mod runtime;
pub mod surface;

// Only the producers consume this, and they are cef-runtime-only. The logic is
// worth unit-testing either way, so allow rather than cfg the module out.
#[cfg_attr(not(feature = "cef-runtime"), allow(dead_code))]
pub mod app;
#[cfg_attr(not(feature = "cef-runtime"), allow(dead_code))]
mod auth;
#[cfg_attr(not(feature = "cef-runtime"), allow(dead_code))]
mod cookies;
#[cfg_attr(not(feature = "cef-runtime"), allow(dead_code))]
mod cursor;
#[cfg_attr(not(feature = "cef-runtime"), allow(dead_code))]
mod devtools;
#[cfg_attr(not(feature = "cef-runtime"), allow(dead_code))]
mod downloads;
#[cfg_attr(not(feature = "cef-runtime"), allow(dead_code))]
mod ime;
#[cfg_attr(not(feature = "cef-runtime"), allow(dead_code))]
mod permissions;
#[cfg_attr(not(feature = "cef-runtime"), allow(dead_code))]
mod popup;
#[cfg_attr(not(feature = "cef-runtime"), allow(dead_code))]
mod view;

#[cfg(feature = "cef-runtime")]
mod cef_input;
#[cfg(feature = "cef-runtime")]
mod drag;
#[cfg(feature = "cef-runtime")]
mod profile;
#[cfg(feature = "cef-runtime")]
mod snapshot;

pub mod linux_cef;

// ── Platform aliases ──────────────────────────────────────────────────────────

pub use linux_cef::{LinuxCefConfig as PlatformCefConfig, LinuxCefProducer as PlatformCefProducer};

// ── Flat re-exports ───────────────────────────────────────────────────────────

pub use auth::AuthId;
pub use downloads::DownloadId;
pub use error::WeldError;
pub use native_frame::build_dmabuf_capable_device;
pub use native_frame::{
    HostWgpuContext, ImportError, ImportedTexture, InteropBackend, NativeFrame, NativeFrameKind,
    NativeFramePixelFormat, WgpuTextureImporter,
};
pub use permissions::{PermissionId, PermissionKind};
pub use runtime::{CefLogSeverity, CefRuntime, CefRuntimeConfig, CefSandboxMode};
pub use surface::{
    BrowserFeatureStatus, CefSurfaceCapabilities, CefSurfaceConfig, CefSurfaceEvent,
    CefSurfaceMode, CefSurfaceProducer, ContactDevice, ContextMenuTarget, Cookie, CursorShape,
    DragEventKind, DragFile, DragInput, DragOperations, DragPayload, EventModifiers,
    FocusDirection, ImeComposition, KeyEvent, KeyEventKind, MouseAction, MouseButton, MouseEvent,
    NavigationEvent, PopupRect, PopupSurface, ProcessTerminationStatus, SameSite,
    SnapshotPngCompletion, SnapshotRequestId, TouchInput, TouchPhase, WebRequestId, ZoomCommand,
};
