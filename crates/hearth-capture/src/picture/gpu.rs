//! Buffers in the memory of the GPU that the compositor draws with (unverified: it takes a
//! machine with one).

use std::fs::{self, File};
use std::io;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};

use gbm::{BufferObject, BufferObjectFlags, Format, Modifier};

use super::Size;

/// A picture in the memory of the GPU. It is finished: nothing has to be waited for.
#[derive(Debug)]
pub struct Dmabuf {
    /// The DRM code of its format, one of 8 bits for each colour without transparency.
    pub format: u32,
    /// The DRM modifier, which says how it is laid out.
    pub modifier: u64,
    pub planes: Vec<Plane>,
}

#[derive(Debug)]
pub struct Plane {
    pub fd: OwnedFd,
    pub offset: u32,
    pub stride: u32,
}

/// The GPU that the compositor draws with.
pub struct Gpu {
    device: gbm::Device<File>,
    node: PathBuf,
}

impl Gpu {
    /// Opens the GPU that the compositor names by one of its nodes.
    pub fn open(device: u64) -> io::Result<Gpu> {
        let node = render_node(Path::new("/sys/dev/char"), device)?;
        let file = File::options().read(true).write(true).open(&node)?;
        Ok(Gpu {
            device: gbm::Device::new(file)?,
            node,
        })
    }

    pub fn node(&self) -> &Path {
        &self.node
    }

    /// A buffer to draw to, in the first of `formats` that there is one in.
    pub fn allocate(&self, size: Size, formats: &[(u32, Vec<u64>)]) -> io::Result<Dmabuf> {
        let mut refusal = io::Error::from(io::ErrorKind::Unsupported);
        for (code, modifiers) in formats {
            let Ok(format) = Format::try_from(*code) else {
                continue;
            };
            match self.allocate_as(size, format, modifiers) {
                Ok(dmabuf) => return Ok(dmabuf),
                Err(error) => refusal = error,
            }
        }
        Err(refusal)
    }

    fn allocate_as(&self, size: Size, format: Format, modifiers: &[u64]) -> io::Result<Dmabuf> {
        let usage = BufferObjectFlags::RENDERING;
        let explicit: Vec<Modifier> = modifiers
            .iter()
            .map(|&modifier| Modifier::from(modifier))
            .filter(|&modifier| modifier != Modifier::Invalid)
            .collect();
        // A driver without modifiers names only the invalid one: it keeps the layout to itself.
        let buffer: BufferObject<()> = if explicit.is_empty() {
            self.device
                .create_buffer_object(size.width, size.height, format, usage)?
        } else {
            self.device.create_buffer_object_with_modifiers2(
                size.width,
                size.height,
                format,
                explicit.into_iter(),
                usage,
            )?
        };
        let planes = (0..buffer.plane_count() as i32)
            .map(|plane| {
                Ok(Plane {
                    fd: buffer.fd_for_plane(plane).map_err(io::Error::other)?,
                    offset: buffer.offset(plane),
                    stride: buffer.stride_for_plane(plane),
                })
            })
            .collect::<io::Result<Vec<Plane>>>()?;
        Ok(Dmabuf {
            format: format as u32,
            modifier: buffer.modifier().into(),
            planes,
        })
    }
}

/// The render node of the GPU that has the node `device`, among the `devices` of sysfs.
fn render_node(devices: &Path, device: u64) -> io::Result<PathBuf> {
    let (major, minor) = (rustix::fs::major(device), rustix::fs::minor(device));
    let nodes = devices.join(format!("{major}:{minor}/device/drm"));
    fs::read_dir(nodes)?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .find(|name| name.starts_with("renderD"))
        .map(|name| Path::new("/dev/dri").join(name))
        .ok_or_else(|| io::ErrorKind::NotFound.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_render_node_is_that_of_the_same_device() -> io::Result<()> {
        let devices = tempfile::tempdir()?;
        for (number, nodes) in [
            ("226:1", ["card1", "renderD129"]),
            ("226:0", ["card0", "x"]),
        ] {
            for node in nodes {
                fs::create_dir_all(devices.path().join(number).join("device/drm").join(node))?;
            }
        }
        let of = |minor| render_node(devices.path(), rustix::fs::makedev(226, minor));
        assert_eq!(of(1)?, Path::new("/dev/dri/renderD129"));
        assert!(of(0).is_err(), "it has no render node");
        assert!(of(2).is_err(), "there is no such device");
        Ok(())
    }
}
