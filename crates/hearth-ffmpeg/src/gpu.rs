//! The GPU that decodes and encodes, through VA-API.

use std::ffi::{CString, c_int, c_void};
use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;
use std::ptr;
use std::sync::Arc;

use crate::library::{
    DeviceContext, VA_ATTRIBUTE_NOT_SUPPORTED, VA_ENTRYPOINT_ENC_SLICE, VA_ENTRYPOINT_ENC_SLICE_LP,
    VA_ENTRYPOINT_VLD, VA_MAX_PICTURE_HEIGHT, VA_MAX_PICTURE_WIDTH, VA_SUCCESS, VaAttribute,
};
use crate::{Codec, Error, Library, OwnedBuffer, Result};

/// A GPU that has a driver of VA-API. Unverified: no GPU has worked with it yet.
pub struct Gpu {
    device: OwnedBuffer,
}

/// How a GPU encodes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Encoding {
    /// The largest width and height of the pictures.
    pub largest: (u32, u32),
    /// Whether it does it with its fixed circuits alone (`EncSliceLP`), which some GPUs do.
    pub low_power: bool,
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
        // SAFETY: the reference is the caller's, who gives it here.
        let device = unsafe { OwnedBuffer::from_raw(library, device) }?;
        Ok(Self { device })
    }

    pub fn device(&self) -> &OwnedBuffer {
        &self.device
    }

    /// The largest width and height of the pictures of `codec` that it decodes, if it does.
    pub fn decodes(&self, codec: Codec) -> Option<(u32, u32)> {
        let profile = match codec {
            Codec::H264 => 7,
            Codec::Hevc => 17,
            Codec::Av1 => 32,
        };
        self.entrypoints(profile)
            .contains(&VA_ENTRYPOINT_VLD)
            .then(|| self.largest(profile, VA_ENTRYPOINT_VLD))?
    }

    /// How it encodes `codec`, if it does: for H.264, in the constrained baseline profile.
    pub fn encodes(&self, codec: Codec) -> Option<Encoding> {
        let profile = match codec {
            Codec::H264 => 13,
            Codec::Hevc => 17,
            Codec::Av1 => 32,
        };
        let entrypoints = self.entrypoints(profile);
        let entrypoint = [VA_ENTRYPOINT_ENC_SLICE, VA_ENTRYPOINT_ENC_SLICE_LP]
            .into_iter()
            .find(|entrypoint| entrypoints.contains(entrypoint))?;
        Some(Encoding {
            largest: self.largest(profile, entrypoint)?,
            low_power: entrypoint == VA_ENTRYPOINT_ENC_SLICE_LP,
        })
    }

    /// The largest width and height of the pictures of `profile`, if the driver tells.
    fn largest(&self, profile: c_int, entrypoint: c_int) -> Option<(u32, u32)> {
        let mut attributes =
            [VA_MAX_PICTURE_WIDTH, VA_MAX_PICTURE_HEIGHT].map(|kind| VaAttribute {
                kind,
                value: VA_ATTRIBUTE_NOT_SUPPORTED,
            });
        // SAFETY: the display is open, and the library writes in the two attributes.
        let status = unsafe {
            (self.device.library().va.attributes)(
                self.display(),
                profile,
                entrypoint,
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
        let va = &self.device.library().va;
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
        unsafe { *(*self.device.data().cast::<DeviceContext>()).specific }
    }
}
