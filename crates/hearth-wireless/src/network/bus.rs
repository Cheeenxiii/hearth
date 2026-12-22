//! NetworkManager on the system bus: its objects, its signals and the calls to it.

use std::collections::HashMap;
use std::num::NonZeroUsize;

use serde::Serialize;
use tracing::{debug, info, warn};
use zbus::DBusError;
use zbus::message::{Message, Type};
use zbus::names::OwnedUniqueName;
use zbus::{Connection, DynamicType, MatchRule, MessageStream, OwnedObjectPath, Variant};

use super::model::{self, Call, Change, Interfaces, Task};
use super::profile::{self, Purpose, ReadSettings};
use super::state::{Refusal, Ssid};
use crate::errors::is_gone;

pub const NAME: &str = "org.freedesktop.NetworkManager";
const MANAGER_PATH: &str = "/org/freedesktop/NetworkManager";
const SETTINGS_PATH: &str = "/org/freedesktop/NetworkManager/Settings";
const SETTINGS: &str = "org.freedesktop.NetworkManager.Settings";
/// Where NetworkManager's object manager is, above all its objects.
const ROOT: &str = "/org/freedesktop";
const OBJECT_MANAGER: &str = "org.freedesktop.DBus.ObjectManager";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
/// `NM_SETTINGS_ADD_CONNECTION2_FLAG_TO_DISK`.
const TO_DISK: u32 = 0x1;
/// `NM_SETTINGS_UPDATE2_FLAG_NO_REAPPLY`: the connection in use is left alone.
const NO_REAPPLY: u32 = 0x40;
/// The signals that may wait to be read. A scan in a crowded place brings hundreds at once.
const QUEUE: NonZeroUsize = NonZeroUsize::new(4096).unwrap();

type Options = HashMap<&'static str, Variant<'static>>;

/// One run of NetworkManager. Calls go to its unique name, so that they can neither start it
/// nor reach the next run.
#[derive(Debug, Clone)]
pub struct NetworkManager {
    bus: Connection,
    owner: OwnedUniqueName,
}

impl NetworkManager {
    pub fn new(bus: Connection, owner: OwnedUniqueName) -> NetworkManager {
        NetworkManager { bus, owner }
    }

    async fn call<B: Serialize + DynamicType>(
        &self,
        path: &str,
        interface: &str,
        method: &str,
        body: &B,
    ) -> zbus::Result<Message> {
        self.bus
            .call_method(
                Some(self.owner.as_ref()),
                path,
                Some(interface),
                method,
                body,
            )
            .await
    }

    pub async fn signals(&self) -> zbus::Result<MessageStream> {
        let rule = MatchRule::builder()
            .msg_type(Type::Signal)
            .sender(self.owner.as_ref())
            .path_namespace(ROOT)
            .build()?;
        MessageStream::for_match_rule(rule, &self.bus, Some(QUEUE)).await
    }

    pub async fn objects(&self) -> zbus::Result<HashMap<OwnedObjectPath, Interfaces>> {
        let reply = self
            .call(ROOT, OBJECT_MANAGER, "GetManagedObjects", &())
            .await?;
        reply.body().deserialize()
    }

    /// Reads what a profile is for; `None` if it is gone.
    pub async fn purpose(&self, profile: &OwnedObjectPath) -> Option<Purpose> {
        match self.settings(profile).await {
            Ok(settings) => Some(Purpose::of(&settings)),
            Err(error) => {
                debug!(%profile, error = name(&error), "cannot read a profile");
                None
            }
        }
    }

    async fn settings(&self, profile: &OwnedObjectPath) -> zbus::Result<ReadSettings> {
        let reply = self
            .call(profile.as_str(), model::PROFILE, "GetSettings", &())
            .await?;
        reply.body().deserialize()
    }

    /// Whether NetworkManager uses `profile` by itself. The settings go back as they came,
    /// without the secrets, which it then keeps.
    async fn set_autoconnect(&self, profile: &OwnedObjectPath, on: bool) -> zbus::Result<()> {
        let mut settings = self.settings(profile).await?;
        settings
            .entry(profile::CONNECTION.to_owned())
            .or_default()
            .insert(
                profile::AUTOCONNECT.to_owned(),
                Variant::from(on).try_into()?,
            );
        let body = (settings, NO_REAPPLY, Options::new());
        self.call(profile.as_str(), model::PROFILE, "Update2", &body)
            .await?;
        Ok(())
    }

    /// Looks for networks: all those that announce themselves, or one by its name.
    pub async fn scan(&self, device: &OwnedObjectPath, ssid: Option<&Ssid>) {
        let mut options = Options::new();
        if let Some(ssid) = ssid {
            options.insert("ssids", vec![ssid.as_bytes().to_vec()].into());
        }
        let options = (options,);
        if let Err(error) = self
            .call(device.as_str(), model::WIRELESS, "RequestScan", &options)
            .await
        {
            debug!(error = name(&error), "no scan");
        }
    }

    pub async fn carry_out(&self, task: &Task) {
        let result = match task {
            // It also makes the profile no longer volatile.
            Task::Save(profile) => self
                .call(profile.as_str(), model::PROFILE, "Save", &())
                .await
                .map(drop),
            Task::Delete(profile) => self.delete(profile).await,
            Task::Autoconnect(profile) => self.set_autoconnect(profile, true).await,
            Task::GiveUp(active) => self.deactivate(active).await,
            Task::Scan { device, ssid } => return self.scan(device, Some(ssid)).await,
        };
        match result {
            Ok(()) => info!(?task, "done"),
            Err(error) => warn!(?task, error = name(&error), "not done"),
        }
    }

    /// Deletes a profile, which may be gone already.
    async fn delete(&self, profile: &OwnedObjectPath) -> zbus::Result<()> {
        match self
            .call(profile.as_str(), model::PROFILE, "Delete", &())
            .await
        {
            Err(error) if !is_gone(&error) => Err(error),
            _ => Ok(()),
        }
    }

    async fn deactivate(&self, active: &OwnedObjectPath) -> zbus::Result<()> {
        let end = self
            .call(
                MANAGER_PATH,
                model::MANAGER,
                "DeactivateConnection",
                &(active,),
            )
            .await;
        match end {
            Err(error) if !has_name(&error, "ConnectionNotActive") => Err(error),
            _ => Ok(()),
        }
    }

    /// Carries out a command; gives the active connection that a join starts.
    pub async fn perform(&self, call: Call) -> Result<Option<OwnedObjectPath>, Refusal> {
        debug!(?call, "asked");
        self.request(call).await.map_err(|error| {
            warn!(error = name(&error), "NetworkManager refused");
            refusal(&error)
        })
    }

    async fn request(&self, call: Call) -> zbus::Result<Option<OwnedObjectPath>> {
        let none = OwnedObjectPath::default();
        match call {
            Call::SetWifi(on) => {
                let property = (model::MANAGER, "WirelessEnabled", Variant::from(on));
                self.call(MANAGER_PATH, PROPERTIES, "Set", &property)
                    .await?;
            }
            Call::Activate { profile, device } => {
                let reply = self
                    .call(
                        MANAGER_PATH,
                        model::MANAGER,
                        "ActivateConnection",
                        &(profile, device, none),
                    )
                    .await?;
                return reply.body().deserialize().map(Some);
            }
            Call::AddAndActivate {
                settings,
                device,
                access_point,
            } => {
                let options = Options::from([("persist", "volatile".into())]);
                let reply = self
                    .call(
                        MANAGER_PATH,
                        model::MANAGER,
                        "AddAndActivateConnection2",
                        &(settings.0, device, access_point.unwrap_or(none), options),
                    )
                    .await?;
                let body = reply.body();
                let (_, active, _): (OwnedObjectPath, OwnedObjectPath, HashMap<&str, Variant>) =
                    body.deserialize()?;
                return Ok(Some(active));
            }
            Call::Deactivate(active) => self.deactivate(&active).await?,
            Call::Leave { profile, active } => {
                self.set_autoconnect(&profile, false).await?;
                self.deactivate(&active).await?;
            }
            Call::Delete(profiles) => {
                let mut result = Ok(());
                for profile in profiles {
                    result = result.and(self.delete(&profile).await);
                }
                result?;
            }
            Call::Add(settings) => {
                self.call(
                    SETTINGS_PATH,
                    SETTINGS,
                    "AddConnection2",
                    &(settings.0, TO_DISK, Options::new()),
                )
                .await?;
            }
        }
        Ok(None)
    }
}

/// Whether NetworkManager answered with this error, whichever of its interfaces it is of.
fn has_name(error: &zbus::Error, name: &str) -> bool {
    matches!(error, zbus::Error::MethodError(it, _, _)
        if it.strip_prefix(NAME).and_then(|it| it.rsplit('.').next()) == Some(name))
}

/// An error without NetworkManager's text, which may hold the name of a network.
fn name(error: &zbus::Error) -> String {
    match error {
        zbus::Error::MethodError(name, _, _) => name.to_string(),
        zbus::Error::FDO(error) => error.name().to_string(),
        error => error.to_string(),
    }
}

fn refusal(error: &zbus::Error) -> Refusal {
    match error {
        zbus::Error::FDO(error) => match **error {
            zbus::fdo::Error::AccessDenied(_) => Refusal::Denied,
            zbus::fdo::Error::ServiceUnknown(_) | zbus::fdo::Error::NameHasNoOwner(_) => {
                Refusal::Unavailable
            }
            _ => Refusal::Failed,
        },
        error if has_name(error, "PermissionDenied") => Refusal::Denied,
        _ => Refusal::Failed,
    }
}

/// Reads a signal; `None` if it is not one that matters.
pub fn read_signal(signal: &Message) -> Option<Change> {
    let header = signal.header();
    let path = OwnedObjectPath::from(header.path()?.to_owned());
    let body = signal.body();
    let change = match (header.interface()?.as_str(), header.member()?.as_str()) {
        (PROPERTIES, "PropertiesChanged") => body
            .deserialize::<(String, _, Vec<String>)>()
            .map(|(interface, properties, _)| Change::Properties(path, interface, properties)),
        (OBJECT_MANAGER, "InterfacesAdded") => body
            .deserialize()
            .map(|(path, interfaces)| Change::Added(path, interfaces)),
        (OBJECT_MANAGER, "InterfacesRemoved") => body
            .deserialize()
            .map(|(path, interfaces)| Change::Removed(path, interfaces)),
        (model::DEVICE, "StateChanged") => body
            .deserialize::<(u32, u32, u32)>()
            .map(|(state, _, reason)| Change::DeviceState(path, state, reason)),
        (model::ACTIVE, "StateChanged") => body
            .deserialize()
            .map(|(state, reason)| Change::ActiveState(path, state, reason)),
        (model::PROFILE, "Updated") => Ok(Change::ProfileUpdated(path)),
        _ => return None,
    };
    change
        .inspect_err(|error| warn!(%error, ?signal, "a signal of NetworkManager cannot be read"))
        .ok()
}
