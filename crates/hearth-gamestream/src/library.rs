//! `moonlight-common-c`, the library of the protocol, loaded as `hearth-emu` loads a core.
//!
//! The declarations are the part of its `Limelight.h` that Hearth uses, at the commit of
//! `libraries/moonlight-common-c/recipe.toml`.
#![allow(unsafe_code)]

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::mem;
use std::path::Path;
use std::ptr::{self, NonNull};
use std::time::Duration;

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;

use crate::hex::bytes_of_hex;
use crate::{Error, Result};

/// Where the image has it.
pub const PATH: &str = "/usr/lib/hearth/libmoonlight-common-c.so";

const PS_OK: c_int = 0;
const PS_SEND_REQ: c_int = 1;
const PS_INCORRECT_PIN: c_int = -2;
const PS_MISSING_RESP: c_int = -5;
const SID_OK: c_int = 0;

/// What the server identity of a computer with a certificate of its own starts with, before
/// the SHA-256 of its public key in hexadecimal.
const SPKI_PREFIX: &str = "spki-";

#[repr(C)]
struct ClientKeyPair {
    certificate: *const c_char,
    key: *const c_char,
}

#[repr(C)]
struct PairingConfig {
    pin: *const c_char,
    client_certificate: *const c_char,
    client_key: *const c_char,
    unique_id: *const c_char,
    device_name: *const c_char,
    app_version: *const c_char,
    expected_server_id: *const c_char,
    server_address: *const c_char,
    https_port: u16,
}

#[repr(C)]
struct RequestData {
    path: *const c_char,
    query: *const c_char,
    use_https: bool,
    unverified_certificate: *const c_char,
    timeout_ms: u32,
    content_type: *const c_char,
    post_body: *const u8,
    post_body_length: usize,
}

#[repr(C)]
struct ServerIdentity {
    server_id: *const c_char,
    certificate_chain: *const c_char,
}

type GenerateClientKeyPair = unsafe extern "C" fn(*const c_void) -> *mut ClientKeyPair;
type FreeClientKeyPair = unsafe extern "C" fn(*mut ClientKeyPair);
type AllocatePairingContext = unsafe extern "C" fn(*const PairingConfig) -> *mut c_void;
type FreePairingContext = unsafe extern "C" fn(*mut c_void);
type NextPairingStep =
    unsafe extern "C" fn(*mut c_void, *mut *mut RequestData, *const u8, usize) -> c_int;
type FreeRequestData = unsafe extern "C" fn(*mut RequestData);
type ComputeServerIdentity =
    unsafe extern "C" fn(*const c_char, *const c_char, u16, *mut *mut ServerIdentity) -> c_int;
type FreeServerIdentity = unsafe extern "C" fn(*mut ServerIdentity);

mod stream;

pub(crate) use stream::*;

/// The library, with the functions that Hearth calls. It writes its log on the standard output.
pub struct Library {
    generate_client_key_pair: GenerateClientKeyPair,
    free_client_key_pair: FreeClientKeyPair,
    allocate_pairing_context: AllocatePairingContext,
    free_pairing_context: FreePairingContext,
    next_pairing_step: NextPairingStep,
    free_request_data: FreeRequestData,
    compute_server_identity: ComputeServerIdentity,
    free_server_identity: FreeServerIdentity,
    streaming: Streaming,
}

/// A certificate that its owner signed, and its private key, in PEM.
pub struct KeyPair {
    pub certificate: String,
    pub key: String,
}

/// A request that a pairing asks for.
pub struct PairingRequest {
    pub path: String,
    pub query: String,
    /// The certificate that the computer must have, for a request over HTTPS.
    pub host_certificate: Option<String>,
    /// `None` when the answer waits for the player.
    pub timeout: Option<Duration>,
}

/// Where a pairing is.
pub enum PairingStep {
    /// This has to be sent, and its answer given to the next step.
    Send(PairingRequest),
    Paired,
}

impl Library {
    pub fn load(path: &Path) -> Result<Self> {
        // SAFETY: the library is the one that Hearth builds, whose initialisation has no
        // requirement, and each function has the type that its header declares. They are
        // called only once it is loaded, for ever.
        unsafe {
            let library = libloading::Library::new(path)?;
            let functions = Self {
                generate_client_key_pair: *library.get(b"LiGenerateClientKeyPair\0")?,
                free_client_key_pair: *library.get(b"LiFreeClientKeyPair\0")?,
                allocate_pairing_context: *library.get(b"LiAllocatePairingContext\0")?,
                free_pairing_context: *library.get(b"LiFreePairingContext\0")?,
                next_pairing_step: *library.get(b"LiNextPairingStep\0")?,
                free_request_data: *library.get(b"LiFreeHttpRequestData\0")?,
                compute_server_identity: *library.get(b"LiComputeServerIdentityFromCert\0")?,
                free_server_identity: *library.get(b"LiFreeServerIdentity\0")?,
                streaming: Streaming::load(&library)?,
            };
            // Never unloaded: the thread that tells the end of a stream outlives the stream.
            mem::forget(library);
            Ok(functions)
        }
    }

    /// Makes a key for one computer.
    pub fn generate_key_pair(&self) -> Result<KeyPair> {
        // SAFETY: a null configuration asks for the defaults.
        let pair = unsafe { (self.generate_client_key_pair)(ptr::null()) };
        let pair = NonNull::new(pair).ok_or(Error::Pairing("no key could be made"))?;
        // SAFETY: the pair is valid until it is freed, once, after its texts were copied.
        unsafe {
            let texts = (text(pair.as_ref().certificate), text(pair.as_ref().key));
            (self.free_client_key_pair)(pair.as_ptr());
            Ok(KeyPair {
                certificate: texts.0?,
                key: texts.1?,
            })
        }
    }

    /// The public key of `certificate`, in PEM, as curl takes the one a server must have.
    pub fn public_key(&self, certificate: &str) -> Result<String> {
        let certificate = c_string(certificate)?;
        let mut identity = ptr::null_mut();
        // SAFETY: the certificate is a C string, the address may be null for a certificate
        // that its owner signed, and `identity` is written only on success.
        let status = unsafe {
            (self.compute_server_identity)(certificate.as_ptr(), ptr::null(), 0, &raw mut identity)
        };
        let identity = NonNull::new(identity).filter(|_| status == SID_OK);
        let identity = identity.ok_or_else(|| {
            Error::Invalid("its certificate is not one that it signed itself".to_owned())
        })?;
        // SAFETY: the identity is valid until it is freed, once, after its text was copied.
        let server_id = unsafe {
            let server_id = text(identity.as_ref().server_id);
            (self.free_server_identity)(identity.as_ptr());
            server_id?
        };
        server_id
            .strip_prefix(SPKI_PREFIX)
            .and_then(bytes_of_hex)
            .map(|digest| format!("sha256//{}", BASE64_STANDARD.encode(digest)))
            .ok_or_else(|| Error::Invalid(format!("the identity {server_id:?}")))
    }

    /// Starts a pairing. `attempt` names it for the computer, and is alphanumeric; `console`
    /// names who asks, while the computer waits for the digits.
    pub fn pair(
        &self,
        pin: &str,
        client: &KeyPair,
        attempt: &str,
        console: &str,
    ) -> Result<Pairing<'_>> {
        let pin = c_string(pin)?;
        let certificate = c_string(&client.certificate)?;
        let key = c_string(&client.key)?;
        let attempt = c_string(attempt)?;
        let console = c_string(&encode(console))?;
        let config = PairingConfig {
            pin: pin.as_ptr(),
            client_certificate: certificate.as_ptr(),
            client_key: key.as_ptr(),
            unique_id: attempt.as_ptr(),
            device_name: console.as_ptr(),
            app_version: ptr::null(),
            expected_server_id: ptr::null(),
            server_address: ptr::null(),
            https_port: 0,
        };
        // SAFETY: the texts are C strings or null where the header allows it, and the library
        // copies them.
        let context = unsafe { (self.allocate_pairing_context)(&raw const config) };
        let context =
            NonNull::new(context).ok_or(Error::Pairing("the library refused to start it"))?;
        Ok(Pairing {
            library: self,
            context,
        })
    }
}

/// A pairing under way.
pub struct Pairing<'a> {
    library: &'a Library,
    context: NonNull<c_void>,
}

impl Pairing<'_> {
    /// The next step, from the answer to the request of the one before: `None` for the first
    /// step, and for a request that had no answer.
    pub fn next(&mut self, answer: Option<&[u8]>) -> Result<PairingStep> {
        let (body, length) = answer.map_or((ptr::null(), 0), |body| (body.as_ptr(), body.len()));
        let mut request = ptr::null_mut();
        // SAFETY: the context is valid until it is dropped, the body is as long as it says,
        // and `request` is written when a request has to be sent.
        let status = unsafe {
            (self.library.next_pairing_step)(self.context.as_ptr(), &raw mut request, body, length)
        };
        let request = NonNull::new(request).map(|request| {
            // SAFETY: the request is valid until it is freed, once, after its texts were
            // copied.
            unsafe {
                let copy = copy(request.as_ref());
                (self.library.free_request_data)(request.as_ptr());
                copy
            }
        });
        match (status, request) {
            (PS_OK, _) => Ok(PairingStep::Paired),
            (PS_SEND_REQ, Some(request)) => Ok(PairingStep::Send(request?)),
            (PS_INCORRECT_PIN, _) => Err(Error::WrongPin),
            (PS_MISSING_RESP, _) => Err(Error::NoAnswer),
            (status, _) => Err(Error::Pairing(reason(status))),
        }
    }
}

impl Drop for Pairing<'_> {
    fn drop(&mut self) {
        // SAFETY: the context came from the library and is freed once.
        unsafe { (self.library.free_pairing_context)(self.context.as_ptr()) }
    }
}

/// What the status of a pairing that failed means, by the library's header.
fn reason(status: c_int) -> &'static str {
    match status {
        -3 => "a certificate or a key is wrong",
        -4 => "an answer was not understood",
        -6 => "another pairing is under way",
        -7 => "the computer refused it",
        -8 => "the computer changed its certificate",
        _ => "for an unknown reason",
    }
}

/// # Safety
/// The texts of `request` are C strings or null.
unsafe fn copy(request: &RequestData) -> Result<PairingRequest> {
    // Every request of a pairing with Sunshine is a GET.
    if !request.post_body.is_null() {
        return Err(Error::Pairing("a request has a body"));
    }
    // SAFETY: the caller vouches for the texts.
    unsafe {
        let certificate = request.unverified_certificate;
        let host_certificate = match (request.use_https, certificate.is_null()) {
            (false, _) => None,
            (true, false) => Some(text(certificate)?),
            (true, true) => {
                return Err(Error::Invalid(
                    "its certificate is not one that it signed itself".to_owned(),
                ));
            }
        };
        let query = if request.query.is_null() {
            String::new()
        } else {
            text(request.query)?
        };
        Ok(PairingRequest {
            path: text(request.path)?,
            query,
            host_certificate,
            timeout: (request.timeout_ms > 0)
                .then(|| Duration::from_millis(request.timeout_ms.into())),
        })
    }
}

/// # Safety
/// `text` is a C string or null.
unsafe fn text(text: *const c_char) -> Result<String> {
    if text.is_null() {
        return Err(Error::Pairing("the library gave no text"));
    }
    // SAFETY: the caller vouches for it.
    let text = unsafe { CStr::from_ptr(text) };
    text.to_str()
        .map(str::to_owned)
        .map_err(|_| Error::Invalid("a text is not UTF-8".to_owned()))
}

/// Writes `text` as a query takes it, which the library leaves to its caller.
fn encode(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' => char::from(byte).to_string(),
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

fn c_string(text: &str) -> Result<CString> {
    CString::new(text).map_err(|_| Error::Invalid("a text holds a zero".to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_encoded_for_a_query() {
        assert_eq!(encode("Léa's 2"), "L%C3%A9a%27s%202");
    }
}
