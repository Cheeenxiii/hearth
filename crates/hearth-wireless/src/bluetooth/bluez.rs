//! The calls to BlueZ, and what its errors mean.

use std::cell::Cell;
use std::collections::HashMap;
use std::convert::Infallible;
use std::io;
use std::pin::pin;
use std::time::Duration;

use async_channel::Receiver;
use async_io::Timer;
use futures_util::future::{self, Either};
use serde::Serialize;
use tracing::{debug, info, warn};
use zbus::connection::Builder;
use zbus::fdo::ManagedObjects;
use zbus::names::OwnedUniqueName;
use zbus::{Connection, DynamicType, Message, ObjectPath, Variant};

use super::objects::{ADAPTER, DEVICE, Switch, short};
use super::{Failure, agent};
use crate::errors::is_gone;

pub const DESTINATION: &str = "org.bluez";
const AGENT_MANAGER: &str = "org.bluez.AgentManager1";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const OBJECT_MANAGER: &str = "org.freedesktop.DBus.ObjectManager";
/// The console shows a code and answers yes or no.
const CAPABILITY: &str = "DisplayYesNo";

/// The longest wait for the bus, and for the answer to an ordinary call. Turning an adapter on
/// and disconnecting a device take seconds.
pub const CALL_TIMEOUT: Duration = Duration::from_secs(10);

pub async fn system() -> zbus::Result<Connection> {
    within(CALL_TIMEOUT, Builder::system().build()).await
}

/// Gives up `work` after `limit`.
pub async fn within<T>(
    limit: Duration,
    work: impl Future<Output = zbus::Result<T>>,
) -> zbus::Result<T> {
    match future::select(pin!(work), Timer::after(limit)).await {
        Either::Left((result, _)) => result,
        Either::Right(_) => Err(io::Error::from(io::ErrorKind::TimedOut).into()),
    }
}

/// The part of a BlueZ error's name that tells it from the others.
fn error_name(error: &zbus::Error) -> Option<&str> {
    match error {
        zbus::Error::MethodError(name, _, _) => name.as_str().strip_prefix("org.bluez.Error."),
        _ => None,
    }
}

pub fn failure(error: &zbus::Error) -> Failure {
    if let Some(name) = error_name(error) {
        return match name {
            "Blocked" => Failure::Blocked,
            "NotReady" => Failure::Unavailable,
            // BlueZ also says "canceled" when the device disconnects.
            "ConnectionAttemptFailed"
            | "AuthenticationTimeout"
            | "AuthenticationCanceled"
            | "DoesNotExist" => Failure::NoAnswer,
            "AuthenticationFailed" | "AuthenticationRejected" => Failure::Refused,
            _ => Failure::Other,
        };
    }
    match error {
        zbus::Error::MethodError(..) => Failure::Other,
        zbus::Error::InputOutput(error) if error.kind() == io::ErrorKind::TimedOut => {
            Failure::NoAnswer
        }
        // The object is that of the device.
        error if is_gone(error) => Failure::NoAnswer,
        _ => Failure::Unavailable,
    }
}

/// Whether what failed may work later with nothing changed.
fn may_pass(failure: Failure) -> bool {
    !matches!(failure, Failure::Unavailable | Failure::Blocked)
}

/// How far a pairing went, which says how to undo it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Progress {
    /// BlueZ may still be pairing.
    Asked,
    /// BlueZ said that it failed: nothing remains of it.
    Failed,
    Paired,
}

/// One run of BlueZ, called by its unique name: a call never starts another one.
#[derive(Clone)]
pub struct Bluez {
    bus: Connection,
    owner: OwnedUniqueName,
    connect_again_after: Duration,
}

impl Bluez {
    pub fn new(bus: Connection, owner: OwnedUniqueName, connect_again_after: Duration) -> Bluez {
        Bluez {
            bus,
            owner,
            connect_again_after,
        }
    }

    pub fn owner(&self) -> &OwnedUniqueName {
        &self.owner
    }

    async fn call<B: Serialize + DynamicType>(
        &self,
        path: &ObjectPath<'_>,
        interface: &str,
        method: &str,
        body: &B,
    ) -> zbus::Result<Message> {
        within(CALL_TIMEOUT, self.wait(path, interface, method, body)).await
    }

    /// A call that takes as long as the caller lets it.
    async fn wait<B: Serialize + DynamicType>(
        &self,
        path: &ObjectPath<'_>,
        interface: &str,
        method: &str,
        body: &B,
    ) -> zbus::Result<Message> {
        self.bus
            .call_method(
                Some(self.owner.as_str()),
                path,
                Some(interface),
                method,
                body,
            )
            .await
    }

    async fn set(
        &self,
        path: &ObjectPath<'_>,
        interface: &str,
        property: &str,
        value: bool,
    ) -> zbus::Result<()> {
        let body = (interface, property, Variant::from(value));
        self.call(path, PROPERTIES, "Set", &body).await?;
        Ok(())
    }

    /// Registers the agent and lists the objects.
    pub async fn attach(&self) -> zbus::Result<ManagedObjects> {
        let agent = ObjectPath::try_from(agent::PATH)?;
        let manager = ObjectPath::try_from("/org/bluez")?;
        let registered = self
            .call(
                &manager,
                AGENT_MANAGER,
                "RegisterAgent",
                &(&agent, CAPABILITY),
            )
            .await;
        match registered {
            Err(error) if error_name(&error) != Some("AlreadyExists") => return Err(error),
            _ => {}
        }
        // BlueZ asks the agent of the client that pairs, default or not.
        if let Err(error) = self
            .call(&manager, AGENT_MANAGER, "RequestDefaultAgent", &(&agent,))
            .await
        {
            warn!(%error, "not the default agent of BlueZ");
        }
        let root = ObjectPath::try_from("/")?;
        let objects = self
            .call(&root, OBJECT_MANAGER, "GetManagedObjects", &())
            .await?;
        objects.body().deserialize()
    }

    pub async fn start_search(&self, adapter: &ObjectPath<'_>) -> Result<(), Failure> {
        let start = async {
            self.set(adapter, ADAPTER, "Powered", true).await?;
            // With duplicates, BlueZ tells of a device each time it is seen: otherwise only when
            // its signal changes much, and one that stays in pairing mode falls silent.
            let filter = HashMap::from([
                ("Transport", Variant::from("auto")),
                ("DuplicateData", Variant::from(true)),
            ]);
            if let Err(error) = self
                .call(adapter, ADAPTER, "SetDiscoveryFilter", &(filter,))
                .await
            {
                warn!(%error, "no discovery filter");
            }
            match self.call(adapter, ADAPTER, "StartDiscovery", &()).await {
                Err(error) if error_name(&error) != Some("InProgress") => Err(error),
                _ => Ok(()),
            }
        };
        start.await.map_err(|error| {
            // Tried again and again; the state tells of it once.
            debug!(%error, "cannot search for devices");
            match failure(&error) {
                Failure::NoAnswer => Failure::Unavailable,
                failure => failure,
            }
        })
    }

    pub async fn set_switch(
        &self,
        adapter: &ObjectPath<'_>,
        switch: Switch,
        on: bool,
    ) -> Result<(), Failure> {
        let set = self.set(adapter, ADAPTER, switch.property(), on).await;
        set.map_err(|error| {
            // Tried again and again.
            debug!(%error, ?switch, on, "cannot switch the adapter");
            failure(&error)
        })
    }

    pub async fn stop_search(&self, adapter: &ObjectPath<'_>) {
        if let Err(error) = self.call(adapter, ADAPTER, "StopDiscovery", &()).await {
            warn!(%error, "cannot stop the search");
        }
    }

    /// Pairs and connects `device`. With `trust`, it is trusted, or left unpaired by a failure;
    /// without it, whoever asks decides what becomes of the pairing. It tries to connect until
    /// closing `cancelled` gives up.
    pub async fn pair(
        &self,
        device: &ObjectPath<'_>,
        trust: bool,
        cancelled: Receiver<Infallible>,
    ) -> Result<(), Failure> {
        let progress = Cell::new(Progress::Asked);
        let work = pin!(self.pair_and_connect(device, trust, &progress));
        let failure = match future::select(work, pin!(cancelled.recv())).await {
            Either::Left((Ok(()), _)) => return Ok(()),
            Either::Left((Err(failure), _)) => failure,
            Either::Right(_) => Failure::Cancelled,
        };
        // A pairing without a connection is undone, so that the device can be found and paired
        // again.
        let undo = match progress.get() {
            Progress::Failed => false,
            Progress::Paired => trust,
            // It may have ended just now.
            Progress::Asked => self
                .call(device, DEVICE, "CancelPairing", &())
                .await
                .is_err_and(|error| trust && error_name(&error) == Some("DoesNotExist")),
        };
        if undo {
            // The reason of the failure is what matters.
            let _ = self.remove(device).await;
        }
        Err(failure)
    }

    async fn pair_and_connect(
        &self,
        device: &ObjectPath<'_>,
        trust: bool,
        progress: &Cell<Progress>,
    ) -> Result<(), Failure> {
        match self.wait(device, DEVICE, "Pair", &()).await {
            Err(error) if error_name(&error) != Some("AlreadyExists") => {
                info!(%error, device = short(device), "not paired");
                if error_name(&error).is_some() {
                    progress.set(Progress::Failed);
                }
                return Err(failure(&error));
            }
            _ => progress.set(Progress::Paired),
        }
        let connected = async {
            if trust {
                self.set(device, DEVICE, "Trusted", true).await?;
            }
            self.connect(device).await
        };
        connected.await.map_err(|error| {
            info!(%error, device = short(device), "paired but not connected");
            match failure(&error) {
                Failure::Unavailable => Failure::Unavailable,
                _ => Failure::NotConnected,
            }
        })
    }

    /// Connects `device`, however long it takes: BlueZ may still be busy with its services, or
    /// the device with its own connection.
    async fn connect(&self, device: &ObjectPath<'_>) -> zbus::Result<()> {
        loop {
            match self.call(device, DEVICE, "Connect", &()).await {
                Ok(_) => return Ok(()),
                Err(error) if error_name(&error) == Some("AlreadyConnected") => return Ok(()),
                Err(error) if is_gone(&error) || !may_pass(failure(&error)) => return Err(error),
                Err(error) => debug!(%error, "not connected yet"),
            }
            Timer::after(self.connect_again_after).await;
            if self.is_connected(device).await? {
                return Ok(());
            }
        }
    }

    async fn is_connected(&self, device: &ObjectPath<'_>) -> zbus::Result<bool> {
        let property = (DEVICE, "Connected");
        let reply = self.call(device, PROPERTIES, "Get", &property).await?;
        let body = reply.body();
        body.deserialize::<Variant<'_>>()?.try_into()
    }

    pub async fn trust(&self, device: &ObjectPath<'_>) -> Result<(), Failure> {
        let set = self.set(device, DEVICE, "Trusted", true).await;
        set.map_err(|error| {
            warn!(%error, device = short(device), "cannot keep the gamepad");
            failure(&error)
        })
    }

    /// Removes `device` with its pairing. BlueZ does it only on an adapter that is on.
    pub async fn remove(&self, device: &ObjectPath<'_>) -> Result<(), Failure> {
        let adapter = device
            .rsplit_once('/')
            .and_then(|(adapter, _)| ObjectPath::try_from(adapter).ok())
            .ok_or(Failure::Other)?;
        let remove = async || {
            self.call(&adapter, ADAPTER, "RemoveDevice", &(device,))
                .await
        };
        let result = match remove().await {
            Err(error) if error_name(&error) == Some("NotReady") => {
                match self.set(&adapter, ADAPTER, "Powered", true).await {
                    Ok(()) => remove().await,
                    Err(error) => Err(error),
                }
            }
            result => result,
        };
        match result {
            Err(error) if error_name(&error) != Some("DoesNotExist") => {
                warn!(%error, device = short(device), "cannot forget the device");
                Err(failure(&error))
            }
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The error a caller gets for a reply of this name.
    fn reply(name: &str) -> zbus::Result<zbus::Error> {
        let call = Message::method_call("/", "Pair")
            .sender(":1.1")
            .build(&())?;
        let reply = Message::error(&call.header(), name).build(&("text",))?;
        Ok(zbus::Error::from(reply))
    }

    #[test]
    fn errors_have_a_reason() -> zbus::Result<()> {
        for (name, expected) in [
            ("org.bluez.Error.Blocked", Failure::Blocked),
            ("org.bluez.Error.NotReady", Failure::Unavailable),
            ("org.bluez.Error.AuthenticationRejected", Failure::Refused),
            ("org.bluez.Error.AuthenticationCanceled", Failure::NoAnswer),
            ("org.bluez.Error.Failed", Failure::Other),
            ("com.example.Unknown", Failure::Other),
            (
                "org.freedesktop.DBus.Error.UnknownObject",
                Failure::NoAnswer,
            ),
            ("org.freedesktop.DBus.Error.NoReply", Failure::Unavailable),
        ] {
            assert_eq!(failure(&reply(name)?), expected, "{name}");
        }
        let timeout = zbus::Error::from(io::Error::from(io::ErrorKind::TimedOut));
        assert_eq!(failure(&timeout), Failure::NoAnswer);
        Ok(())
    }
}
