//! What `libraries/libavcodec/recipe.toml` builds.
#![allow(unsafe_code)]

use std::ffi::{CStr, c_char, c_void};
use std::path::PathBuf;

use anyhow::{Context as _, Result};

type Find = unsafe extern "C" fn(*const c_char) -> *const c_void;

#[test]
fn the_build_has_what_hearth_uses_and_no_part_under_the_gpl() -> Result<()> {
    let directory = std::env::var_os("HEARTH_LIBRARIES_DIR").context("HEARTH_LIBRARIES_DIR")?;
    let path = PathBuf::from(directory).join("libavcodec.so");
    hearth_ffmpeg::Library::load(&path)?;

    let parts: [(&CStr, &[&CStr]); 4] = [
        (
            c"avcodec_find_decoder_by_name",
            &[c"h264", c"hevc", c"av1", c"aac"],
        ),
        (
            c"avcodec_find_encoder_by_name",
            &[c"h264_vaapi", c"hevc_vaapi", c"av1_vaapi", c"aac"],
        ),
        (
            c"avfilter_get_by_name",
            &[c"buffer", c"scale_vaapi", c"buffersink"],
        ),
        (c"av_find_input_format", &[c"mov"]),
    ];
    // SAFETY: the library is Hearth's own build, and has these functions with these types.
    unsafe {
        let library = libloading::Library::new(&path)?;
        for (find, names) in parts {
            let find = library.get::<Find>(find)?;
            for name in names {
                assert!(!find(name.as_ptr()).is_null(), "{name:?} is missing");
            }
            assert!(find(c"libx264".as_ptr()).is_null());
        }
        let muxer = library.get::<unsafe extern "C" fn(
            *const c_char,
            *const c_char,
            *const c_char,
        ) -> *const c_void>(c"av_guess_format")?;
        let none = std::ptr::null();
        assert!(!muxer(c"mp4".as_ptr(), none, none).is_null());
        assert!(muxer(c"matroska".as_ptr(), none, none).is_null());
        let license = library.get::<unsafe extern "C" fn() -> *const c_char>(c"avcodec_license")?;
        assert_eq!(CStr::from_ptr(license()), c"LGPL version 2.1 or later");
    }
    Ok(())
}
