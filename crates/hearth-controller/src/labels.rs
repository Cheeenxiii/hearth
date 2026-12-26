//! What is printed on the buttons of a controller, which the hints draw.

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Labels {
    /// Not known: the hints show where the buttons are.
    #[default]
    Position,
    Xbox,
    PlayStation,
    Nintendo,
    /// It is the remote of a television, which the hints draw no button of.
    Remote,
}

// `CONTROLLERS`, sorted by vendor and product.
include!(concat!(env!("OUT_DIR"), "/controllers.rs"));

/// 8BitDo sells some products with the labels of an Xbox or with those of a
/// Switch: none of its controllers is taken for known.
const AMBIGUOUS_VENDOR: u16 = 0x2dc8;

pub fn of(vendor: Option<u16>, product: Option<u16>) -> Labels {
    vendor
        .zip(product)
        .filter(|(vendor, _)| *vendor != AMBIGUOUS_VENDOR)
        .and_then(|id| {
            let known = CONTROLLERS.binary_search_by_key(&id, |(known, _)| *known);
            Some(CONTROLLERS[known.ok()?].1)
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_labels_are_those_of_the_controller() {
        for (vendor, product, labels) in [
            (0x045e, 0x028e, Labels::Xbox),
            (0x045e, 0x0b00, Labels::Xbox),
            (0x28de, 0x1205, Labels::Xbox),
            (0x0f0d, 0x01ab, Labels::Xbox),
            (0x054c, 0x0ce6, Labels::PlayStation),
            (0x054c, 0x0df2, Labels::PlayStation),
            (0x054c, 0x09cc, Labels::PlayStation),
            (0x1532, 0x0401, Labels::PlayStation),
            (0x9886, 0x0024, Labels::PlayStation),
            (0x0f0d, 0x00ed, Labels::PlayStation),
            (0x057e, 0x2009, Labels::Nintendo),
            (0x057e, 0x2006, Labels::Nintendo),
            (0x2dc8, 0x3106, Labels::Position),
            (0x0079, 0x0006, Labels::Position),
            (0xffff, 0xffff, Labels::Position),
        ] {
            let found = of(Some(vendor), Some(product));
            assert_eq!(found, labels, "{vendor:04x}:{product:04x}");
        }
        assert_eq!(of(None, None), Labels::Position);
    }
}
