//! A finger on the machine's touch screen, which QEMU emulates over the whole of a panel.

use std::thread::sleep;
use std::time::Duration;

use anyhow::Result;
use serde_json::{Value, json};

use super::output::{Output, PanelOrientation};
use super::qmp::Qmp;

/// Highest position on either axis of the touch screen; the lowest is 0.
const AXIS_MAX: f64 = 0x7fff as f64;

/// How long the finger stays down.
const TAP_TIME: Duration = Duration::from_millis(100);

/// Touches `output` for a moment at `point`, in pixels of the upright picture.
pub fn tap(qmp: &mut Qmp, output: &Output, point: (f64, f64)) -> Result<()> {
    let (x, y) = panel_point(output, point);
    let position = |at: f64| (at * AXIS_MAX).round() as i64;
    send(
        qmp,
        &[
            event("begin", 0, "x", 0),
            event("data", 0, "x", position(x)),
            event("data", 0, "y", position(y)),
        ],
    )?;
    sleep(TAP_TIME);
    send(qmp, &[event("end", -1, "x", 0)])
}

/// The place of `point`, in pixels of the upright picture, from 0 to 1 across the native width
/// and height of the panel.
fn panel_point(output: &Output, point: (f64, f64)) -> (f64, f64) {
    let (width, height) = output.logical_size();
    let (x, y) = (point.0 / f64::from(width), point.1 / f64::from(height));
    match output.panel_orientation.unwrap_or(PanelOrientation::Normal) {
        PanelOrientation::Normal => (x, y),
        PanelOrientation::UpsideDown => (1.0 - x, 1.0 - y),
        PanelOrientation::LeftSideUp => (y, 1.0 - x),
        PanelOrientation::RightSideUp => (1.0 - y, x),
    }
}

/// An event of the only finger. QEMU wants every field in each, and reads the axis and its
/// value in `data` alone.
fn event(kind: &str, tracking_id: i64, axis: &str, value: i64) -> Value {
    json!({
        "type": "mtt",
        "data": {
            "type": kind,
            "slot": 0,
            "tracking-id": tracking_id,
            "axis": axis,
            "value": value,
        },
    })
}

fn send(qmp: &mut Qmp, events: &[Value]) -> Result<()> {
    qmp.execute("input-send-event", Some(json!({ "events": events })))
        .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vm::output::parse;

    #[test]
    fn a_finger_lands_where_the_panel_shows_the_point() {
        for (orientation, size, expected) in [
            ("normal", (800.0, 1280.0), (0.25, 0.125)),
            ("upside_down", (800.0, 1280.0), (0.75, 0.875)),
            // The native left edge is at the top, the top edge on the right.
            ("left_side_up", (1280.0, 800.0), (0.125, 0.75)),
            // The native right edge is at the top, the top edge on the left.
            ("right_side_up", (1280.0, 800.0), (0.875, 0.25)),
        ] {
            let output = parse(&format!("Virtual-1=800x1280:{orientation}"));
            let point = (size.0 * 0.25, size.1 * 0.125);
            assert_eq!(panel_point(&output, point), expected, "{orientation}");
        }
    }
}
