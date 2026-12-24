//! The GPU that games draw with, which the compositor names to its clients.

use anyhow::Context as _;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_registry;
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::wp::linux_dmabuf::zv1::client::zwp_linux_dmabuf_feedback_v1::{
    self, ZwpLinuxDmabufFeedbackV1,
};
use wayland_protocols::wp::linux_dmabuf::zv1::client::zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1;

/// The version of linux-dmabuf that names the main device.
const DMABUF_VERSION: u32 = 4;

#[derive(Default)]
struct Feedback {
    main_device: Option<u64>,
}

/// The device number of the GPU that the compositor's clients draw with.
pub fn main_device() -> anyhow::Result<u64> {
    let connection = Connection::connect_to_env().context("cannot reach the compositor")?;
    let (globals, mut queue) =
        registry_queue_init::<Feedback>(&connection).context("cannot list its globals")?;
    let handle = queue.handle();
    let dmabuf: ZwpLinuxDmabufV1 = globals
        .bind(&handle, DMABUF_VERSION..=DMABUF_VERSION, ())
        .context("the compositor draws without a GPU")?;
    dmabuf.get_default_feedback(&handle, ());
    let mut feedback = Feedback::default();
    queue
        .roundtrip(&mut feedback)
        .context("the compositor connection broke")?;
    feedback
        .main_device
        .context("the compositor names no main device")
}

impl Dispatch<ZwpLinuxDmabufFeedbackV1, ()> for Feedback {
    fn event(
        state: &mut Self,
        _: &ZwpLinuxDmabufFeedbackV1,
        event: zwp_linux_dmabuf_feedback_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_linux_dmabuf_feedback_v1::Event::MainDevice { device } = event {
            state.main_device = device.try_into().ok().map(u64::from_ne_bytes);
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Feedback {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Feedback: ignore ZwpLinuxDmabufV1);
