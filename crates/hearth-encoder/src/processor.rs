//! H.264 on the processor, by OpenH264.
#![allow(unsafe_code)]

use std::ffi::{c_int, c_void};
use std::ptr::{self, NonNull};
use std::time::Duration;

use openh264_sys2::source::APILoader as OpenH264;
use openh264_sys2::{
    CAMERA_VIDEO_REAL_TIME, CONSTANT_ID, ENCODER_OPTION_BITRATE, ENCODER_OPTION_TRACE_LEVEL,
    ISVCEncoder, ISVCEncoderVtbl, LOW_COMPLEXITY, PRO_BASELINE, RC_BITRATE_MODE, SBitrateInfo,
    SEncParamExt, SFrameBSInfo, SM_FIXEDSLCNUM_SLICE, SPATIAL_LAYER_ALL, SSourcePicture,
    WELS_LOG_QUIET, videoFormatI420, videoFrameTypeIDR,
};

use crate::convert::Planes;
use crate::{Codec, Error, Result, Settings, Source};

/// The largest picture that OpenH264 takes, one way or the other.
const LARGEST: (u32, u32) = (3840, 2160);
const HIGHEST_RATE: u32 = 60;
/// The largest picture that is encoded in one part, in pixels. OpenH264 holds the bits of such
/// a picture close to its share, and misses by up to four times with several parts; a larger
/// one takes too long without them.
const LARGEST_SLICE: c_int = 1280 * 720;
/// The parts that are encoded at the same time, at most: the game needs the processor too.
const MOST_SLICES: usize = 4;
/// Of BT.709 in the VUI, for the primaries, the transfer and the matrix.
const BT709: u8 = 1;

pub struct Processor {
    encoder: OwnedEncoder,
    size: (u32, u32),
    planes: Planes,
}

impl Processor {
    pub fn new(settings: &Settings) -> Result<Self> {
        if settings.codec != Codec::H264 || !(1..=HIGHEST_RATE).contains(&settings.rate) {
            return Err(Error::NotOnProcessor);
        }
        let (width, height) = settings.size;
        if width.max(height) > LARGEST.0 || width.min(height) > LARGEST.1 {
            return Err(Error::Size(width, height));
        }
        Ok(Self {
            encoder: OwnedEncoder::new(settings)?,
            size: settings.size,
            planes: Planes::new(width as usize, height as usize),
        })
    }

    /// A picture in memory is of the size of the settings.
    pub fn encode(
        &mut self,
        source: &Source<'_>,
        time: Duration,
        key: bool,
    ) -> Result<(Vec<u8>, bool)> {
        let Source::Memory { pixels, pitch } = *source else {
            return Err(Error::NotOnProcessor);
        };
        self.planes.read(pixels, pitch);
        self.encoder.encode(&self.planes, self.size, time, key)
    }

    pub fn set_bit_rate(&self, bit_rate: u32) -> Result<()> {
        self.encoder.set_bit_rate(bit_rate)
    }
}

struct OwnedEncoder(NonNull<ISVCEncoder>);

// SAFETY: the encoder belongs to this value alone, and OpenH264 has no thread in mind.
unsafe impl Send for OwnedEncoder {}

impl OwnedEncoder {
    fn new(settings: &Settings) -> Result<Self> {
        let mut encoder = ptr::null_mut();
        // SAFETY: the encoder is written there, or nothing.
        check(unsafe { OpenH264::WelsCreateSVCEncoder(&raw mut encoder) })?;
        // From here on, dropping it frees the encoder.
        let this = Self(NonNull::new(encoder).ok_or(hearth_ffmpeg::Error::Memory)?);

        let mut quiet = WELS_LOG_QUIET;
        this.set(ENCODER_OPTION_TRACE_LEVEL, &mut quiet)?;
        let mut parameters = SEncParamExt::default();
        // SAFETY: the encoder is valid, and writes the parameters.
        check(unsafe {
            function(this.functions().GetDefaultParams)?(this.0.as_ptr(), &raw mut parameters)
        })?;
        describe(settings, &mut parameters);
        // SAFETY: the encoder is valid, and copies the parameters.
        check(unsafe {
            function(this.functions().InitializeExt)?(this.0.as_ptr(), &raw const parameters)
        })?;
        Ok(this)
    }

    fn functions(&self) -> &ISVCEncoderVtbl {
        // SAFETY: an encoder starts with the address of its functions, which never change.
        unsafe { &**self.0.as_ptr() }
    }

    fn set<T>(&self, option: c_int, value: &mut T) -> Result<()> {
        // SAFETY: the encoder is valid, and copies the value, whose type the callers match to
        // the option.
        check(unsafe {
            function(self.functions().SetOption)?(
                self.0.as_ptr(),
                option,
                ptr::from_mut(value).cast::<c_void>(),
            )
        })
    }

    fn set_bit_rate(&self, bit_rate: u32) -> Result<()> {
        let mut bit_rate = SBitrateInfo {
            iLayer: SPATIAL_LAYER_ALL,
            iBitrate: c_int::try_from(bit_rate).unwrap_or(c_int::MAX),
        };
        self.set(ENCODER_OPTION_BITRATE, &mut bit_rate)
    }

    /// `planes` are those of a picture of `size`.
    fn encode(
        &mut self,
        planes: &Planes,
        size: (u32, u32),
        time: Duration,
        key: bool,
    ) -> Result<(Vec<u8>, bool)> {
        let (width, height) = (size.0 as c_int, size.1 as c_int);
        if key {
            // SAFETY: the encoder is valid.
            check(unsafe { function(self.functions().ForceIntraFrame)?(self.0.as_ptr(), true) })?;
        }
        let picture = SSourcePicture {
            iColorFormat: videoFormatI420,
            iStride: [width, width / 2, width / 2, 0],
            pData: [
                planes.y.as_ptr().cast_mut(),
                planes.u.as_ptr().cast_mut(),
                planes.v.as_ptr().cast_mut(),
                ptr::null_mut(),
            ],
            iPicWidth: width,
            iPicHeight: height,
            uiTimeStamp: i64::try_from(time.as_millis()).unwrap_or(i64::MAX),
            ..SSourcePicture::default()
        };
        let mut encoded = SFrameBSInfo::default();
        // SAFETY: the planes have the lines of the picture, and OpenH264 only reads them.
        check(unsafe {
            function(self.functions().EncodeFrame)?(
                self.0.as_ptr(),
                &raw const picture,
                &raw mut encoded,
            )
        })?;
        let data = stream(&encoded);
        if data.is_empty() {
            return Err(Error::NoPicture);
        }
        Ok((data, encoded.eFrameType == videoFrameTypeIDR))
    }
}

impl Drop for OwnedEncoder {
    fn drop(&mut self) {
        // SAFETY: the encoder is this value's, and is freed once.
        unsafe {
            if let Some(uninitialize) = self.functions().Uninitialize {
                uninitialize(self.0.as_ptr());
            }
            OpenH264::WelsDestroySVCEncoder(self.0.as_ptr());
        }
    }
}

/// Writes what differs from the defaults, by which no picture is a key one by itself but
/// the first, and one reference is kept.
fn describe(settings: &Settings, parameters: &mut SEncParamExt) {
    let (width, height) = settings.size;
    let [width, height, bit_rate] = [width, height, settings.bit_rate]
        .map(|value| c_int::try_from(value).unwrap_or(c_int::MAX));
    // `Processor::new` checked that it is a small number.
    let rate = settings.rate as f32;
    let slices = if width * height <= LARGEST_SLICE {
        1
    } else {
        std::thread::available_parallelism().map_or(1, |count| count.get().min(MOST_SLICES))
    };

    parameters.iUsageType = CAMERA_VIDEO_REAL_TIME;
    parameters.iPicWidth = width;
    parameters.iPicHeight = height;
    parameters.fMaxFrameRate = rate;
    parameters.iTargetBitrate = bit_rate;
    parameters.iRCMode = RC_BITRATE_MODE;
    // Each picture that goes in comes out, and a cut in the scene costs no key picture.
    parameters.bEnableFrameSkip = false;
    parameters.bEnableSceneChangeDetect = false;
    parameters.iComplexityMode = LOW_COMPLEXITY;
    parameters.eSpsPpsIdStrategy = CONSTANT_ID;
    parameters.iMultipleThreadIdc = slices as u16;

    let layer = &mut parameters.sSpatialLayers[0];
    layer.iVideoWidth = width;
    layer.iVideoHeight = height;
    layer.fFrameRate = rate;
    layer.iSpatialBitrate = bit_rate;
    layer.uiProfileIdc = PRO_BASELINE;
    layer.sSliceArgument.uiSliceMode = SM_FIXEDSLCNUM_SLICE;
    layer.sSliceArgument.uiSliceNum = slices as u32;
    layer.bVideoSignalTypePresent = true;
    layer.bFullRange = false;
    layer.bColorDescriptionPresent = true;
    layer.uiColorPrimaries = BT709;
    layer.uiTransferCharacteristics = BT709;
    layer.uiColorMatrix = BT709;
}

/// Copies what the encoder wrote in its own memory, which is valid until its next picture.
fn stream(encoded: &SFrameBSInfo) -> Vec<u8> {
    let layers = usize::try_from(encoded.iLayerNum).unwrap_or(0);
    let mut data = Vec::new();
    for layer in encoded.sLayerInfo.iter().take(layers) {
        let count = usize::try_from(layer.iNalCount).unwrap_or(0);
        if count == 0 {
            continue;
        }
        // SAFETY: a layer has the lengths of its units, which follow each other.
        unsafe {
            let lengths = std::slice::from_raw_parts(layer.pNalLengthInByte, count);
            let length = lengths.iter().map(|&length| length as usize).sum();
            data.extend_from_slice(std::slice::from_raw_parts(layer.pBsBuf, length));
        }
    }
    data
}

/// An encoder of OpenH264 has every function.
fn function<T>(function: Option<T>) -> Result<T> {
    function.ok_or(Error::OpenH264(0))
}

fn check(status: c_int) -> Result<()> {
    if status == 0 {
        Ok(())
    } else {
        Err(Error::OpenH264(status))
    }
}
