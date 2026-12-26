//! The GPU that decodes, through VA-API.

use std::ffi::{CString, c_int, c_void};
use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;
use std::ptr::{self, NonNull};
use std::sync::Arc;

use crate::library::{
    Buffer, DeviceContext, VA_ATTRIBUTE_NOT_SUPPORTED, VA_ENTRYPOINT_VLD, VA_MAX_PICTURE_HEIGHT,
    VA_MAX_PICTURE_WIDTH, VA_SUCCESS, VaAttribute,
};
use crate::{Codec, Error, Library, Result};

/// A GPU that has a driver of VA-API. Unverified: no GPU has decoded with it yet.
pub struct Gpu {
    library: Arc<Library>,
    device: NonNull<Buffer>,
}

impl Gpu {
    /// Opens the GPU of a render node, such as `/dev/dri/renderD128`.
    pub fn open(library: &Arc<Library>, node: &Path) -> Result<Self> {
        let node = CString::new(node.as_os_str().as_bytes())
            .map_err(|_| Error::Failed("the path of the GPU has a zero".to_owned()))?;
        let codecs = &library.codecs;
        let mut device = ptr::null_mut();
        // SAFETY: the texts are C strings, and `device` is written only on success.
        library.check(unsafe {
            let kind = (codecs.device_type)(c"vaapi".as_ptr());
            (codecs.open_device)(&raw mut device, kind, node.as_ptr(), ptr::null_mut(), 0)
        })?;
        Ok(Self {
            library: Arc::clone(library),
            device: NonNull::new(device).ok_or(Error::Memory)?,
        })
    }

    pub(crate) fn device(&self) -> *const Buffer {
        self.device.as_ptr()
    }

    /// The largest width and height of the pictures of `codec` that it decodes, if it does.
    pub fn largest(&self, codec: Codec) -> Option<(u32, u32)> {
        let profile = match codec {
            Codec::H264 => 7,
            Codec::Hevc => 17,
            Codec::Av1 => 32,
        };
        if !self.entrypoints(profile).contains(&VA_ENTRYPOINT_VLD) {
            return None;
        }
        let mut attributes =
            [VA_MAX_PICTURE_WIDTH, VA_MAX_PICTURE_HEIGHT].map(|kind| VaAttribute {
                kind,
                value: VA_ATTRIBUTE_NOT_SUPPORTED,
            });
        // SAFETY: the display is open, and the library writes in the two attributes.
        let status = unsafe {
            (self.library.va.attributes)(
                self.display(),
                profile,
                VA_ENTRYPOINT_VLD,
                attributes.as_mut_ptr(),
                2,
            )
        };
        let [width, height] = attributes.map(|attribute| attribute.value);
        let known = status == VA_SUCCESS
            && width != VA_ATTRIBUTE_NOT_SUPPORTED
            && height != VA_ATTRIBUTE_NOT_SUPPORTED;
        known.then_some((width, height))
    }

    /// What it does with pictures of `profile`: nothing when it does not know them.
    fn entrypoints(&self, profile: c_int) -> Vec<c_int> {
        let va = &self.library.va;
        // SAFETY: the display is open.
        let most = unsafe { (va.entrypoint_count)(self.display()) };
        let mut entrypoints = vec![0; usize::try_from(most).unwrap_or(0)];
        let mut count = 0;
        // SAFETY: the list has the length that the library asks for.
        let status = unsafe {
            (va.entrypoints)(
                self.display(),
                profile,
                entrypoints.as_mut_ptr(),
                &raw mut count,
            )
        };
        let count = if status == VA_SUCCESS { count } else { 0 };
        entrypoints.truncate(usize::try_from(count).unwrap_or(0));
        entrypoints
    }

    fn display(&self) -> *mut c_void {
        // SAFETY: the buffer of a device holds its context, and that of VA-API its display,
        // both for as long as the device is open.
        unsafe { *(*self.device.as_ref().data.cast::<DeviceContext>()).specific }
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        let mut device = self.device.as_ptr();
        // SAFETY: the reference is this value's, and is released once.
        unsafe { (self.library.codecs.release)(&raw mut device) };
    }
}
