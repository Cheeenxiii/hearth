//! What crosses the link: a header, JSON, for a cover the bytes of an image, and for a file
//! its descriptor.

use std::io::{self, IoSlice, IoSliceMut, Read as _};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd as _, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;

use hearth_peer::{ANSWER_LIMIT, COVER_LIMIT};
use rustix::io::retry_on_intr;
use rustix::net::{
    RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, ReturnFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags, recvmsg, sendmsg,
};
use serde::{Serialize, de::DeserializeOwned};

/// Bytes of the JSON of a call, a request or an answer at most: the largest answer of another
/// device, and the little that the link writes around it.
const LARGE: usize = ANSWER_LIMIT + (4 << 20);

/// Bytes of the JSON of anything else at most.
const SMALL: usize = 1 << 20;

/// Bytes of a cover at most.
const BYTES_LIMIT: usize = COVER_LIMIT as usize;

/// Kind, number, size of the JSON, size of the bytes.
const HEADER: usize = 1 + 8 + 4 + 4;

/// What a frame is. Each goes one way only.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub(crate) enum Kind {
    /// From the shell, once, before anything else: the settings and the key.
    Start = 1,
    /// From the program, once, before anything else: whether the network is open.
    Started = 2,
    Event = 3,
    Command = 4,
    /// From the program: a call of the store of the shell.
    Call = 5,
    /// From the program: what another device asks of a program of this console.
    Ask = 6,
    /// From the shell, to a call or an ask.
    Reply = 7,
    /// From the shell: a request for another device.
    Request = 8,
    /// From the program, to a request.
    Answer = 9,
}

/// The end of the link that reads.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum End {
    Shell,
    Program,
}

impl Kind {
    const ALL: [Self; 9] = [
        Self::Start,
        Self::Started,
        Self::Event,
        Self::Command,
        Self::Call,
        Self::Ask,
        Self::Reply,
        Self::Request,
        Self::Answer,
    ];

    fn read_by(self) -> End {
        match self {
            Self::Started | Self::Event | Self::Call | Self::Ask | Self::Answer => End::Shell,
            Self::Start | Self::Command | Self::Reply | Self::Request => End::Program,
        }
    }

    fn json_limit(self) -> usize {
        match self {
            Self::Start | Self::Started | Self::Event | Self::Command | Self::Ask => SMALL,
            Self::Call | Self::Reply | Self::Request | Self::Answer => LARGE,
        }
    }

    /// Covers go both ways.
    fn bytes_limit(self) -> usize {
        match self {
            Self::Call | Self::Reply => BYTES_LIMIT,
            _ => 0,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum FrameError {
    /// The other end closed the link between two frames.
    #[error("the other end left")]
    Ended,
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("not a frame of this link")]
    Kind,
    #[error("too large")]
    TooLarge,
    #[error("a descriptor where none belongs")]
    Descriptor,
    #[error("cannot be read: {0}")]
    Json(#[from] serde_json::Error),
    #[error("said out of turn")]
    OutOfTurn,
    #[error("no answer in time")]
    TimedOut,
}

impl From<rustix::io::Errno> for FrameError {
    fn from(error: rustix::io::Errno) -> Self {
        Self::Io(error.into())
    }
}

#[derive(Debug)]
pub(crate) struct Frame {
    pub kind: Kind,
    /// What an answer and its question have in common; 0 for the rest.
    pub id: u64,
    json: Vec<u8>,
    pub bytes: Vec<u8>,
    pub file: Option<OwnedFd>,
}

impl Frame {
    /// Fails for what the other end would refuse.
    pub(crate) fn new(kind: Kind, id: u64, said: &impl Serialize) -> Result<Self, FrameError> {
        let json = serde_json::to_vec(said)?;
        if json.len() > kind.json_limit() {
            return Err(FrameError::TooLarge);
        }
        Ok(Self {
            kind,
            id,
            json,
            bytes: Vec::new(),
            file: None,
        })
    }

    pub(crate) fn with_bytes(mut self, bytes: Vec<u8>) -> Result<Self, FrameError> {
        if bytes.len() > self.kind.bytes_limit() {
            return Err(FrameError::TooLarge);
        }
        self.bytes = bytes;
        Ok(self)
    }

    pub(crate) fn with_file(mut self, file: Option<OwnedFd>) -> Self {
        self.file = file;
        self
    }

    pub(crate) fn said<T: DeserializeOwned>(&self) -> Result<T, serde_json::Error> {
        serde_json::from_slice(&self.json)
    }

    /// The bytes that it holds in memory.
    pub(crate) fn size(&self) -> usize {
        self.json.len() + self.bytes.len()
    }

    /// Writes the frame whole. The descriptor goes with the first byte.
    pub(crate) fn write(&self, link: &UnixStream) -> Result<(), FrameError> {
        let mut header = [0; HEADER];
        header[0] = self.kind as u8;
        header[1..9].copy_from_slice(&self.id.to_be_bytes());
        header[9..13].copy_from_slice(&size_field(self.json.len())?);
        header[13..].copy_from_slice(&size_field(self.bytes.len())?);

        let mut file = self.file.as_ref().map(OwnedFd::as_fd);
        let mut parts = [&header[..], &self.json, &self.bytes];
        while parts.iter().any(|part| !part.is_empty()) {
            let mut sent = send(link, &parts, file.take())?;
            for part in &mut parts {
                let taken = sent.min(part.len());
                *part = &part[taken..];
                sent -= taken;
            }
        }
        Ok(())
    }

    /// Reads the next frame that `reader` may be told.
    pub(crate) fn read(link: &UnixStream, reader: End) -> Result<Self, FrameError> {
        let mut header = [0; HEADER];
        let file = receive_header(link, &mut header)?;
        let [
            kind,
            i0,
            i1,
            i2,
            i3,
            i4,
            i5,
            i6,
            i7,
            j0,
            j1,
            j2,
            j3,
            b0,
            b1,
            b2,
            b3,
        ] = header;
        let kind = Kind::ALL
            .into_iter()
            .find(|known| *known as u8 == kind && known.read_by() == reader)
            .ok_or(FrameError::Kind)?;
        // A descriptor of the program's choice could hold up whoever reads it.
        if file.is_some() && kind != Kind::Reply {
            return Err(FrameError::Descriptor);
        }
        let json = u32::from_be_bytes([j0, j1, j2, j3]);
        let bytes = u32::from_be_bytes([b0, b1, b2, b3]);
        if json as usize > kind.json_limit() || bytes as usize > kind.bytes_limit() {
            return Err(FrameError::TooLarge);
        }
        Ok(Self {
            kind,
            id: u64::from_be_bytes([i0, i1, i2, i3, i4, i5, i6, i7]),
            json: receive(link, json)?,
            bytes: receive(link, bytes)?,
            file,
        })
    }
}

fn size_field(size: usize) -> Result<[u8; 4], FrameError> {
    u32::try_from(size)
        .map(u32::to_be_bytes)
        .map_err(|_| FrameError::TooLarge)
}

/// Sends the beginning of `parts`, and says how much of them.
fn send(
    link: &UnixStream,
    parts: &[&[u8]; 3],
    file: Option<BorrowedFd<'_>>,
) -> Result<usize, FrameError> {
    let parts = parts.map(IoSlice::new);
    let files: Vec<_> = file.into_iter().collect();
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let mut control = SendAncillaryBuffer::new(&mut space);
    if !files.is_empty() && !control.push(SendAncillaryMessage::ScmRights(&files)) {
        return Err(FrameError::Descriptor);
    }
    let sent = retry_on_intr(|| sendmsg(link, &parts, &mut control, SendFlags::NOSIGNAL))?;
    Ok(sent)
}

/// Reads a header, and the descriptor that came with its first byte.
fn receive_header(
    link: &UnixStream,
    header: &mut [u8; HEADER],
) -> Result<Option<OwnedFd>, FrameError> {
    let mut file = None;
    let mut held = 0;
    while held < HEADER {
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
        let mut control = RecvAncillaryBuffer::new(&mut space);
        let received = retry_on_intr(|| {
            recvmsg(
                link,
                &mut [IoSliceMut::new(&mut header[held..])],
                &mut control,
                RecvFlags::CMSG_CLOEXEC,
            )
        })?;
        // Dropped, a descriptor is closed.
        let mut files: Vec<OwnedFd> = control
            .drain()
            .filter_map(|message| match message {
                RecvAncillaryMessage::ScmRights(files) => Some(files),
                _ => None,
            })
            .flatten()
            .collect();
        if received.flags.contains(ReturnFlags::CTRUNC) || files.len() > 1 {
            return Err(FrameError::Descriptor);
        }
        if received.bytes == 0 {
            return Err(if held == 0 {
                FrameError::Ended
            } else {
                io::Error::from(io::ErrorKind::UnexpectedEof).into()
            });
        }
        if let Some(received) = files.pop() {
            if held > 0 {
                return Err(FrameError::Descriptor);
            }
            file = Some(received);
        }
        held += received.bytes;
    }
    Ok(file)
}

fn receive(link: &UnixStream, size: u32) -> Result<Vec<u8>, FrameError> {
    let mut data = Vec::new();
    // The memory follows what comes, not what was announced.
    if link.take(size.into()).read_to_end(&mut data)? < size as usize {
        return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io::{Read as _, Seek as _, Write as _};
    use std::thread;

    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn header(kind: u8, json: u32, bytes: u32) -> Vec<u8> {
        [
            &[kind][..],
            &7u64.to_be_bytes(),
            &json.to_be_bytes(),
            &bytes.to_be_bytes(),
        ]
        .concat()
    }

    #[test]
    fn a_frame_arrives_as_it_left_with_its_file() -> TestResult {
        let (here, there) = UnixStream::pair()?;
        let mut file = tempfile::tempfile()?;
        file.write_all(b"the save")?;
        file.rewind()?;
        // Larger than the buffer of a socket.
        let cover = vec![9; 3 << 20];
        let frame = Frame::new(Kind::Reply, 42, &"said")?
            .with_bytes(cover.clone())?
            .with_file(Some(file.into()));
        let writer = thread::spawn(move || frame.write(&here));
        let read = Frame::read(&there, End::Program)?;
        writer.join().map_err(|_| "the writer failed")??;
        assert_eq!((read.kind, read.id), (Kind::Reply, 42));
        assert_eq!(read.said::<String>()?, "said");
        assert_eq!(read.bytes, cover);
        let mut text = String::new();
        File::from(read.file.ok_or("no file")?).read_to_string(&mut text)?;
        assert_eq!(text, "the save");
        Ok(())
    }

    #[test]
    fn what_the_other_end_may_not_say_is_refused() -> TestResult {
        let too_large = u32::try_from(LARGE)? + 1;
        for (reader, sent) in [
            (End::Shell, header(0, 0, 0)),
            (End::Shell, header(200, 0, 0)),
            (End::Shell, header(Kind::Reply as u8, 2, 0)),
            (End::Program, header(Kind::Call as u8, 2, 0)),
            (End::Shell, header(Kind::Call as u8, too_large, 0)),
            (End::Shell, header(Kind::Call as u8, u32::MAX, u32::MAX)),
            (End::Shell, header(Kind::Event as u8, 2, 1)),
        ] {
            let (mut here, there) = UnixStream::pair()?;
            here.write_all(&sent)?;
            assert!(
                matches!(
                    Frame::read(&there, reader),
                    Err(FrameError::Kind | FrameError::TooLarge)
                ),
                "{sent:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn a_frame_that_is_cut_is_no_end() -> TestResult {
        let (here, there) = UnixStream::pair()?;
        drop(here);
        assert!(matches!(
            Frame::read(&there, End::Shell),
            Err(FrameError::Ended)
        ));
        for sent in [vec![Kind::Call as u8], header(Kind::Call as u8, 10, 0)] {
            let (mut here, there) = UnixStream::pair()?;
            here.write_all(&sent)?;
            drop(here);
            assert!(matches!(
                Frame::read(&there, End::Shell),
                Err(FrameError::Io(_))
            ));
        }
        Ok(())
    }

    #[test]
    fn the_shell_takes_no_descriptor() -> TestResult {
        let (here, there) = UnixStream::pair()?;
        Frame::new(Kind::Call, 1, &"overview")?
            .with_file(Some(tempfile::tempfile()?.into()))
            .write(&here)?;
        assert!(matches!(
            Frame::read(&there, End::Shell),
            Err(FrameError::Descriptor)
        ));
        Ok(())
    }
}
