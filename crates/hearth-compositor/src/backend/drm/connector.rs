//! What the kernel, a display's EDID and udev tell of a connector.

use anyhow::Context;
use libdisplay_info::info::Info;
use smithay::output::Subpixel;
use smithay::reexports::drm::control::{Device as ControlDevice, connector, property};
use smithay::reexports::udev;

use crate::displays::{Description, Identity, is_panel_connector};
use crate::orientation::PanelOrientation;

/// The udev property that says whether a connector carries the machine's
/// own panel, `1` or `0`, on a machine whose connector types do not tell. A
/// hwdb entry or a rule matching the machine sets it (ADR 0009).
const BUILT_IN_PROPERTY: &str = "HEARTH_BUILT_IN";

/// The kernel's connector name, such as `eDP-1` or `HDMI-A-1`.
pub fn name(connector: &connector::Info) -> String {
    format!(
        "{}-{}",
        connector.interface().as_str(),
        connector.interface_id()
    )
}

/// The connectors of `device` that have a display, probed now, in the
/// kernel's order. A connector that is gone, as those of a docking station
/// are once it is unplugged, is not one of them.
pub fn connected(device: &impl ControlDevice) -> anyhow::Result<Vec<connector::Info>> {
    let resources = device
        .resource_handles()
        .context("cannot list the connectors")?;
    Ok(resources
        .connectors()
        .iter()
        .filter_map(|&handle| device.get_connector(handle, true).ok())
        .filter(|c| c.state() == connector::State::Connected)
        .collect())
}

/// Describes the display on `connector` of the GPU `card`, its sysfs name,
/// whose EDID is `edid`.
pub fn describe(card: &str, connector: &connector::Info, edid: Option<&[u8]>) -> Description {
    let name = name(connector);
    let built_in = built_in_override(card, &name).unwrap_or_else(|| is_panel_connector(&name));
    let identity = edid.map(identity).transpose().unwrap_or_else(|error| {
        tracing::warn!("{name}: {error:#}; the display has no identity");
        None
    });
    Description {
        connector: name,
        built_in,
        identity: identity.flatten(),
    }
}

fn built_in_override(card: &str, connector: &str) -> Option<bool> {
    let device =
        udev::Device::from_subsystem_sysname("drm".into(), format!("{card}-{connector}")).ok()?;
    match device.property_value(BUILT_IN_PROPERTY)?.as_encoded_bytes() {
        b"1" => Some(true),
        b"0" => Some(false),
        value => {
            let value = String::from_utf8_lossy(value);
            tracing::warn!("{connector}: {BUILT_IN_PROPERTY} is {value}, not 0 or 1; ignored");
            None
        }
    }
}

/// The EDID of the display on `connector`, if it has one.
pub fn edid(
    device: &impl ControlDevice,
    connector: connector::Handle,
) -> anyhow::Result<Option<Vec<u8>>> {
    let Some((info, raw)) = find_property(device, connector, "EDID")? else {
        return Ok(None);
    };
    let Some(blob) = info
        .value_type()
        .convert_value(raw)
        .as_blob()
        .filter(|&b| b != 0)
    else {
        return Ok(None);
    };
    device
        .get_property_blob(blob)
        .map(Some)
        .context("cannot read the EDID")
}

/// The identity `edid` gives, if any.
fn identity(edid: &[u8]) -> anyhow::Result<Option<Identity>> {
    let info = Info::parse_edid(edid).context("cannot parse the EDID")?;
    let identity = Identity {
        make: info.make().unwrap_or_default(),
        model: info.model().unwrap_or_default(),
        serial: info.serial().unwrap_or_default(),
    };
    let known = [&identity.make, &identity.model, &identity.serial]
        .iter()
        .any(|part| !part.is_empty());
    Ok(known.then_some(identity))
}

/// Reads the connector's `panel orientation` property. Connectors without
/// it, such as external displays, are upright.
pub fn panel_orientation(
    device: &impl ControlDevice,
    connector: connector::Handle,
) -> anyhow::Result<PanelOrientation> {
    let Some((info, raw)) = find_property(device, connector, "panel orientation")? else {
        return Ok(PanelOrientation::Normal);
    };
    let value_type = info.value_type();
    let value = value_type.convert_value(raw);
    let name = value
        .as_enum()
        .map(|e| e.name().to_string_lossy().into_owned())
        .with_context(|| format!("panel orientation has a non-enum value {raw}"))?;
    PanelOrientation::from_drm_name(&name)
        .with_context(|| format!("unknown panel orientation `{name}`"))
}

/// The property `name` of `connector` and its value, if it has it.
fn find_property(
    device: &impl ControlDevice,
    connector: connector::Handle,
    name: &str,
) -> anyhow::Result<Option<(property::Info, property::RawValue)>> {
    let properties = device
        .get_properties(connector)
        .context("cannot read the connector properties")?;
    let (handles, values) = properties.as_props_and_values();
    for (&handle, &raw) in handles.iter().zip(values) {
        let info = device
            .get_property(handle)
            .context("cannot read a connector property")?;
        if info.name().to_bytes() == name.as_bytes() {
            return Ok(Some((info, raw)));
        }
    }
    Ok(None)
}

pub fn subpixel(subpixel: connector::SubPixel) -> Subpixel {
    match subpixel {
        connector::SubPixel::HorizontalRgb => Subpixel::HorizontalRgb,
        connector::SubPixel::HorizontalBgr => Subpixel::HorizontalBgr,
        connector::SubPixel::VerticalRgb => Subpixel::VerticalRgb,
        connector::SubPixel::VerticalBgr => Subpixel::VerticalBgr,
        connector::SubPixel::None => Subpixel::None,
        _ => Subpixel::Unknown,
    }
}
