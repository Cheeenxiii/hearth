//! A fake systemd-timedated, for the shell's tests. Test support only: no
//! product binary depends on it.
//!
//! It serves the `Timezone` property of `org.freedesktop.timedate1`, UTC at
//! first as on a new console, and announces its changes. `SetTimezone` refuses
//! a zone the system does not have. `SetTime` is recorded: the clock of the
//! machine stays as it is.

use std::path::Path;

use zbus::blocking::Connection;
use zbus::blocking::connection::Builder;
use zbus::fdo;
use zbus::object_server::SignalEmitter;

const BUS_NAME: &str = "org.freedesktop.timedate1";
const PATH: &str = "/org/freedesktop/timedate1";
const ZONES: &str = "/usr/share/zoneinfo";

struct Timedated {
    timezone: String,
    times: Vec<i64>,
}

#[zbus::interface(name = "org.freedesktop.timedate1")]
impl Timedated {
    #[zbus(property)]
    fn timezone(&self) -> String {
        self.timezone.clone()
    }

    async fn set_timezone(
        &mut self,
        timezone: String,
        _interactive: bool,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> fdo::Result<()> {
        if !Path::new(ZONES).join(&timezone).is_file() {
            return Err(fdo::Error::InvalidArgs(format!(
                "Invalid or not installed time zone '{timezone}'"
            )));
        }
        self.timezone = timezone;
        self.timezone_changed(&emitter).await?;
        Ok(())
    }

    fn set_time(&mut self, usec_utc: i64, relative: bool, _interactive: bool) -> fdo::Result<()> {
        if relative {
            return Err(fdo::Error::NotSupported("a relative time".into()));
        }
        if usec_utc <= 0 {
            return Err(fdo::Error::InvalidArgs("Invalid absolute time".into()));
        }
        self.times.push(usec_utc);
        Ok(())
    }
}

/// timedated on a private bus, gone when dropped.
pub struct FakeTimedated {
    connection: Connection,
}

impl FakeTimedated {
    /// Serves the bus at `address`.
    pub fn start(address: &str) -> zbus::Result<Self> {
        let timedated = Timedated {
            timezone: "UTC".into(),
            times: Vec::new(),
        };
        let connection = Builder::address(address)?
            .serve_at(PATH, timedated)?
            .name(BUS_NAME)?
            .build()?;
        Ok(Self { connection })
    }

    /// Changes the time zone, as another client than the shell does.
    pub fn set_time_zone(&self, id: &str) -> zbus::Result<()> {
        let timedated = self
            .connection
            .object_server()
            .interface::<_, Timedated>(PATH)?;
        timedated.get_mut().timezone = id.to_owned();
        zbus::block_on(timedated.get().timezone_changed(timedated.signal_emitter()))
    }

    /// The times set so far, in microseconds since the Unix epoch.
    pub fn times(&self) -> zbus::Result<Vec<i64>> {
        let timedated = self
            .connection
            .object_server()
            .interface::<_, Timedated>(PATH)?;
        let times = timedated.get().times.clone();
        Ok(times)
    }
}
