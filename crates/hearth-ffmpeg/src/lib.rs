//! Hearth's build of FFmpeg, for the crates that decode and encode with it: the library that
//! they load, what it allocates, and the GPU.
//!
//! Apart from both, because a program that only decodes brings no encoder, and one that loads
//! the library or opens the GPU twice would hold them twice.
#![allow(unsafe_code)]

mod gpu;
pub mod library;
mod owned;

pub use gpu::{Encoding, Gpu};
pub use library::{Library, PATH};
pub use owned::{Context, OwnedBuffer, OwnedFrame, OwnedPacket};

use std::ffi::CStr;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("cannot load Hearth's FFmpeg: {0}")]
    Library(#[from] libloading::Error),
    /// In its own words.
    #[error("FFmpeg failed: {0}")]
    Failed(String),
    #[error("there is no memory left for a picture")]
    Memory,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    H264,
    Hevc,
    Av1,
}

impl Codec {
    /// What FFmpeg calls its decoder.
    pub fn decoder(self) -> &'static CStr {
        match self {
            Self::H264 => c"h264",
            Self::Hevc => c"hevc",
            Self::Av1 => c"av1",
        }
    }

    /// What FFmpeg calls its encoder on a GPU.
    pub fn encoder(self) -> &'static CStr {
        match self {
            Self::H264 => c"h264_vaapi",
            Self::Hevc => c"hevc_vaapi",
            Self::Av1 => c"av1_vaapi",
        }
    }
}
