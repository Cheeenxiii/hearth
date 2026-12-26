//! Which processes are of a game.
//!
//! systemd puts every process of a game in the control group of its unit, and the sandbox gives
//! the game no control group that it can write to, so a process cannot leave its own nor enter
//! that of another. What a client says of itself, such as its name or its role, proves nothing.

use std::fs;

/// Whether the process `pid` is in the unit `unit`.
pub(super) fn holds(unit: &str, pid: &str) -> bool {
    // From a client of the sound server, though only the server writes this property.
    let Ok(pid) = pid.parse::<u32>() else {
        return false;
    };
    fs::read_to_string(format!("/proc/{pid}/cgroup")).is_ok_and(|groups| is_inside(unit, &groups))
}

/// Whether a process whose `/proc/<pid>/cgroup` reads `groups` is in `unit`, or in a group below
/// it. Only the unified hierarchy counts, the one that systemd keeps.
fn is_inside(unit: &str, groups: &str) -> bool {
    groups
        .lines()
        .find_map(|line| line.strip_prefix("0::"))
        .is_some_and(|path| path.split('/').any(|group| group == unit))
}

#[cfg(test)]
mod tests {
    use super::is_inside;

    const UNIT: &str = "hearth-game-0123456789abcdef0123456789abcdef.service";
    const SLICE: &str = "/user.slice/user-1000.slice/user@1000.service/hearth.slice";

    #[test]
    fn a_process_of_the_unit_or_below_it_is_inside() {
        assert!(is_inside(UNIT, &format!("0::{SLICE}/{UNIT}\n")));
        assert!(is_inside(UNIT, &format!("0::{SLICE}/{UNIT}/payload\n")));
        assert!(is_inside(
            UNIT,
            &format!("4:memory:/other\n0::{SLICE}/{UNIT}\n")
        ));
    }

    #[test]
    fn any_other_process_is_outside() {
        assert!(!is_inside(UNIT, ""));
        assert!(!is_inside(UNIT, "0::/\n"));
        assert!(!is_inside(
            UNIT,
            &format!("0::{SLICE}/hearth-shell.service\n")
        ));
        assert!(!is_inside(UNIT, &format!("0::{SLICE}/x{UNIT}\n")));
        assert!(!is_inside(UNIT, &format!("4:memory:/{UNIT}\n0::/other\n")));
    }
}
