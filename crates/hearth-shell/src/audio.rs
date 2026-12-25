//! The output in use and its volume, through PipeWire
//! (`docs/design/feedback.md`, "Volume").
//!
//! WirePlumber keeps the level of each output and names the default sink in
//! the `default` metadata. The level of a sink that belongs to a sound card is
//! its device's `Route` parameter, which WirePlumber stores for that output;
//! that of any other sink is the node's own `Props`. The shell reports the
//! level in effect, whoever changed it, and changes it in the same place. The
//! route also tells what the sound comes out of, and the card its name.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Cursor;
use std::rc::{Rc, Weak};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use pipewire as pw;
use pw::device::{Device, DeviceListener};
use pw::metadata::{Metadata, MetadataListener};
use pw::node::{Node, NodeChangeMask, NodeListener};
use pw::registry::{GlobalObject, RegistryRc};
use pw::spa;
use pw::types::ObjectType;
use spa::param::ParamType;
use spa::pod::deserialize::PodDeserializer;
use spa::pod::serialize::PodSerializer;
use spa::pod::{Object, Pod, Property, Value, ValueArray};
use spa::utils::dict::DictRef;
use tracing::{debug, error, warn};

use crate::state::{SoundOutput, Volume};

/// Between two attempts to reach a sound server that is gone.
const RECONNECT_AFTER: Duration = Duration::from_secs(1);
/// The metadata key that names the sink in use, as `{"name": <node.name>}`.
const DEFAULT_SINK: &str = "default.audio.sink";
const SINK_CLASS: &str = "Audio/Sink";
const CARD_CLASS: &str = "Audio/Device";

/// The volumes asked for.
pub type Volumes = pw::channel::Receiver<Volume>;
pub type VolumeSender = pw::channel::Sender<Volume>;

pub fn channel() -> (VolumeSender, Volumes) {
    pw::channel::channel()
}

/// What changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The volume of the output in use; none without one.
    Volume(Option<Volume>),
    /// The output in use, once what it is is known.
    Output(SoundOutput),
}

/// Follows the output in use and its volume, on a thread of its own, for as
/// long as the process lives: `report` gets each change. Gives that output each
/// of `volumes`.
pub fn follow(
    mut volumes: Volumes,
    report: impl Fn(Event) + Send + 'static,
) -> std::io::Result<()> {
    thread::Builder::new().name("audio".into()).spawn(move || {
        let mixer = Mixer::shared(report);
        let mut reached = true;
        loop {
            let (receiver, result) = serve(None, volumes, &mixer);
            volumes = receiver;
            let was_reached = std::mem::replace(&mut reached, result.is_ok());
            if let Err(error) = result
                && was_reached
            {
                warn!(error = format!("{error:#}"), "no sound server");
            }
            thread::sleep(RECONNECT_AFTER);
        }
    })?;
    Ok(())
}

/// Serves one connection to the sound server, until it ends; the server is
/// the one at the socket `remote`, or the session's.
fn serve(
    remote: Option<&str>,
    volumes: Volumes,
    mixer: &Rc<RefCell<Mixer>>,
) -> (Volumes, Result<()>) {
    pw::init();
    let main_loop = match pw::main_loop::MainLoopRc::new(None) {
        Ok(main_loop) => main_loop,
        Err(error) => return (volumes, Err(error).context("cannot create the loop")),
    };
    let attached = volumes.attach(main_loop.loop_(), {
        let mixer = Rc::downgrade(mixer);
        move |volume| {
            if let Some(mixer) = mixer.upgrade() {
                mixer.borrow().set(volume);
            }
        }
    });
    let result = connect(remote, &main_loop, mixer);
    (attached.deattach(), result)
}

fn connect(
    remote: Option<&str>,
    main_loop: &pw::main_loop::MainLoopRc,
    mixer: &Rc<RefCell<Mixer>>,
) -> Result<()> {
    let context = pw::context::ContextRc::new(main_loop, None).context("cannot create context")?;
    let server = remote.map(|remote| {
        pw::properties::properties! { *pw::keys::REMOTE_NAME => remote }
    });
    let core = context
        .connect_rc(server)
        .context("cannot connect to the PipeWire server")?;
    let _core_listener = core
        .add_listener_local()
        .error({
            let main_loop = main_loop.clone();
            move |id, seq, res, message| {
                error!(id, seq, res, message, "PipeWire error");
                if id == pw::core::PW_ID_CORE {
                    main_loop.quit();
                }
            }
        })
        .register();
    let registry = core.get_registry_rc().context("cannot list the outputs")?;
    let _registry_listener = registry
        .add_listener_local()
        .global({
            let mixer = Rc::downgrade(mixer);
            let registry = registry.clone();
            move |global| {
                if let Err(error) = Mixer::add(&mixer, &registry, global) {
                    warn!(id = global.id, %error, "an object of the sound server is ignored");
                }
            }
        })
        .global_remove({
            let mixer = Rc::downgrade(mixer);
            move |id| Mixer::update(&mixer, |mixer| mixer.remove(id))
        })
        .register();
    main_loop.run();
    // What is bound goes before the connection it belongs to.
    Mixer::update(&Rc::downgrade(mixer), Mixer::clear);
    Ok(())
}

/// The level of an output, as its `Props` state it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Level {
    volume: Volume,
    channels: usize,
}

/// An object of the sound server and what listens to it. The listener is
/// linked into the proxy, so it goes first: fields drop in their order.
struct Bound<P, L> {
    _listener: L,
    proxy: P,
}

/// A sink, and where its level is.
struct Sink {
    node: Bound<Node, NodeListener>,
    name: String,
    place: Place,
    level: Option<Level>,
}

/// Where a sink is, which its properties tell.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Place {
    /// They have not come yet.
    Unknown,
    /// On a card, at this position of it: `card.profile.device`.
    Card(u32, i32),
    /// On none. Its description, if it has one, names it.
    Alone(Option<String>),
}

/// A sound card, with its active routes.
struct Card {
    device: Bound<Device, DeviceListener>,
    description: Option<String>,
    bluetooth: bool,
    routes: Routes,
}

/// The active routes of a card, by the `card.profile.device` each serves. The
/// server sends the whole list again at each change, one route at a time in
/// the order of their places, which may leave gaps.
#[derive(Default)]
struct Routes {
    by_position: HashMap<i32, (u32, Route)>,
    /// The place of the route received last.
    last: Option<u32>,
}

impl Routes {
    /// Takes in the route at `place` of the list, and forgets the one it
    /// replaces there and those that the server passed over since the last.
    fn receive(&mut self, place: u32, position: i32, route: Route) {
        let last = self.last.replace(place);
        self.by_position.retain(|_, (listed, _)| match last {
            Some(last) if place > last => *listed <= last || *listed > place,
            Some(last) => *listed > place && *listed <= last,
            None => true,
        });
        self.by_position.insert(position, (place, route));
    }

    fn at(&self, position: i32) -> Option<Route> {
        self.by_position
            .get(&position)
            .map(|(_, route)| route.clone())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Route {
    index: i32,
    level: Level,
    port: Port,
}

/// What a route of a card leads to.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Port {
    Speakers,
    Headphones,
    /// A display, by its name if it tells it.
    Display(Option<String>),
    Other,
}

/// The sinks of the sound server, and which one is in use.
struct Mixer {
    report: Box<dyn Fn(Event)>,
    volume: Option<Volume>,
    output: Option<SoundOutput>,
    metadata: Option<(u32, Bound<Metadata, MetadataListener>)>,
    default_sink: Option<String>,
    sinks: HashMap<u32, Sink>,
    cards: HashMap<u32, Card>,
}

impl Mixer {
    fn shared(report: impl Fn(Event) + 'static) -> Rc<RefCell<Self>> {
        Rc::new(RefCell::new(Self {
            report: Box::new(report),
            volume: None,
            output: None,
            metadata: None,
            default_sink: None,
            sinks: HashMap::new(),
            cards: HashMap::new(),
        }))
    }

    /// Applies `change`, then reports the output and the volume if they are
    /// others.
    fn update(mixer: &Weak<RefCell<Self>>, change: impl FnOnce(&mut Self)) {
        let Some(mixer) = mixer.upgrade() else {
            return;
        };
        let mut mixer = mixer.borrow_mut();
        change(&mut mixer);
        let volume = mixer.level().map(|level| level.volume);
        if volume != mixer.volume {
            mixer.volume = volume;
            (mixer.report)(Event::Volume(volume));
        }
        if let Some(output) = mixer.output()
            && mixer.output.as_ref() != Some(&output)
        {
            mixer.output = Some(output.clone());
            (mixer.report)(Event::Output(output));
        }
    }

    /// Follows a new object of the server, if it has to do with an output.
    fn add(
        mixer: &Weak<RefCell<Self>>,
        registry: &RegistryRc,
        global: &GlobalObject<&DictRef>,
    ) -> Result<(), pw::Error> {
        let Some(props) = global.props else {
            return Ok(());
        };
        let class = props.get(*pw::keys::MEDIA_CLASS);
        let id = global.id;
        match global.type_ {
            ObjectType::Metadata if props.get("metadata.name") == Some("default") => {
                let metadata: Metadata = registry.bind(global)?;
                let metadata = Bound {
                    _listener: Self::follow_metadata(mixer, &metadata),
                    proxy: metadata,
                };
                Self::update(mixer, |mixer| mixer.metadata = Some((id, metadata)));
            }
            ObjectType::Node if class == Some(SINK_CLASS) => {
                let name = props.get(*pw::keys::NODE_NAME).unwrap_or_default();
                let node: Node = registry.bind(global)?;
                let node = Bound {
                    _listener: Self::follow_node(mixer, id, &node),
                    proxy: node,
                };
                node.proxy.subscribe_params(&[ParamType::Props]);
                let sink = Sink {
                    node,
                    name: name.to_owned(),
                    place: Place::Unknown,
                    level: None,
                };
                Self::update(mixer, |mixer| {
                    mixer.sinks.insert(id, sink);
                });
            }
            ObjectType::Device if class == Some(CARD_CLASS) => {
                let device: Device = registry.bind(global)?;
                let device = Bound {
                    _listener: Self::follow_device(mixer, id, &device),
                    proxy: device,
                };
                device.proxy.subscribe_params(&[ParamType::Route]);
                let card = Card {
                    device,
                    description: text(props, *pw::keys::DEVICE_DESCRIPTION),
                    bluetooth: props.get(*pw::keys::DEVICE_API) == Some("bluez5"),
                    routes: Routes::default(),
                };
                Self::update(mixer, |mixer| {
                    mixer.cards.insert(id, card);
                });
            }
            _ => {}
        }
        Ok(())
    }

    fn follow_metadata(mixer: &Weak<RefCell<Self>>, metadata: &Metadata) -> MetadataListener {
        let mixer = Weak::clone(mixer);
        metadata
            .add_listener_local()
            .property(move |subject, key, _, value| {
                // No key means that every property of the subject went.
                if subject == pw::core::PW_ID_CORE && key.is_none_or(|key| key == DEFAULT_SINK) {
                    let sink = key.and(value).and_then(sink_name);
                    Self::update(&mixer, |mixer| mixer.default_sink = sink);
                }
                0
            })
            .register()
    }

    fn follow_node(mixer: &Weak<RefCell<Self>>, id: u32, node: &Node) -> NodeListener {
        let of_place = Weak::clone(mixer);
        let of_level = Weak::clone(mixer);
        node.add_listener_local()
            .info(move |info| {
                // A change of anything else comes with no properties at all.
                if info.change_mask().contains(NodeChangeMask::PROPS)
                    && let Some(place) = info.props().map(place_of)
                {
                    Self::update_sink(&of_place, id, |sink| sink.place = place);
                }
            })
            .param(move |_, kind, _, _, pod| {
                if kind == ParamType::Props {
                    let level = pod.and_then(object).as_ref().and_then(level_of);
                    Self::update_sink(&of_level, id, |sink| sink.level = level);
                }
            })
            .register()
    }

    fn update_sink(mixer: &Weak<RefCell<Self>>, id: u32, change: impl FnOnce(&mut Sink)) {
        Self::update(mixer, |mixer| {
            if let Some(sink) = mixer.sinks.get_mut(&id) {
                change(sink);
            }
        });
    }

    fn follow_device(mixer: &Weak<RefCell<Self>>, id: u32, device: &Device) -> DeviceListener {
        let mixer = Weak::clone(mixer);
        device
            .add_listener_local()
            .param(move |_, kind, place, _, pod| {
                if kind != ParamType::Route {
                    return;
                }
                if let Some((position, route)) = pod.and_then(object).as_ref().and_then(route_of) {
                    Self::update(&mixer, |mixer| {
                        if let Some(card) = mixer.cards.get_mut(&id) {
                            card.routes.receive(place, position, route);
                        }
                    });
                }
            })
            .register()
    }

    fn remove(&mut self, id: u32) {
        self.sinks.remove(&id);
        self.cards.remove(&id);
        if self.metadata.take_if(|(bound, ..)| *bound == id).is_some() {
            self.default_sink = None;
        }
    }

    fn clear(&mut self) {
        self.sinks.clear();
        self.cards.clear();
        self.metadata = None;
        self.default_sink = None;
    }

    fn sink(&self) -> Option<&Sink> {
        let name = self.default_sink.as_ref()?;
        self.sinks.values().find(|sink| sink.name == *name)
    }

    /// The card and the route that hold the level of `sink`, if it has any.
    fn route(&self, sink: &Sink) -> Option<(&Card, i32, Route)> {
        let Place::Card(card, position) = sink.place else {
            return None;
        };
        let card = self.cards.get(&card)?;
        Some((card, position, card.routes.at(position)?))
    }

    fn output(&self) -> Option<SoundOutput> {
        let (card, position) = match &self.sink()?.place {
            Place::Unknown => return None,
            Place::Alone(description) => return description.clone().map(SoundOutput::Device),
            Place::Card(card, position) => (self.cards.get(card)?, *position),
        };
        let port = match card.routes.at(position) {
            // The port of Bluetooth headphones is that of those of the jack.
            Some(route) if !card.bluetooth => route.port,
            _ => Port::Other,
        };
        match port {
            Port::Speakers => Some(SoundOutput::Speakers),
            Port::Headphones => Some(SoundOutput::Headphones),
            Port::Display(name) => Some(SoundOutput::Display(name)),
            Port::Other => card.description.clone().map(SoundOutput::Device),
        }
    }

    fn level(&self) -> Option<Level> {
        let sink = self.sink()?;
        self.route(sink)
            .map(|(_, _, route)| route.level)
            .or(sink.level)
    }

    /// Changes the level of the output in use, on every channel; its new
    /// `Props` report it.
    fn set(&self, volume: Volume) {
        let (Some(sink), Some(level)) = (self.sink(), self.level()) else {
            debug!("no output to change the volume of");
            return;
        };
        let level = Level { volume, ..level };
        let result = match self.route(sink) {
            Some((card, position, route)) => {
                bytes(route_object(position, Route { level, ..route })).map(|bytes| {
                    if let Some(pod) = Pod::from_bytes(&bytes) {
                        card.device.proxy.set_param(ParamType::Route, 0, pod);
                    }
                })
            }
            None => bytes(level_object(level, ParamType::Props)).map(|bytes| {
                if let Some(pod) = Pod::from_bytes(&bytes) {
                    sink.node.proxy.set_param(ParamType::Props, 0, pod);
                }
            }),
        };
        if let Err(error) = result {
            error!(%error, "cannot change the volume");
        }
    }
}

/// What `props` say under `key`, unless it is empty.
fn text(props: &DictRef, key: &str) -> Option<String> {
    props
        .get(key)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

fn place_of(props: &DictRef) -> Place {
    let number = |key| props.get(key)?.parse::<i32>().ok();
    let card = props
        .get(*pw::keys::DEVICE_ID)
        .and_then(|id| id.parse().ok());
    match (card, number("card.profile.device")) {
        (Some(card), Some(position)) => Place::Card(card, position),
        _ => Place::Alone(text(props, *pw::keys::NODE_DESCRIPTION)),
    }
}

/// The `node.name` in the value of [`DEFAULT_SINK`].
fn sink_name(value: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(value).ok()?;
    Some(value.get("name")?.as_str()?.to_owned())
}

fn object(pod: &Pod) -> Option<Object> {
    match PodDeserializer::deserialize_any_from(pod.as_bytes()) {
        Ok((_, Value::Object(object))) => Some(object),
        _ => None,
    }
}

fn bytes(object: Object) -> Result<Vec<u8>> {
    PodSerializer::serialize(Cursor::new(Vec::new()), &Value::Object(object))
        .map(|(cursor, _)| cursor.into_inner())
        .map_err(|error| anyhow!("cannot serialize a parameter: {error:?}"))
}

fn value(object: &Object, key: u32) -> Option<&Value> {
    object
        .properties
        .iter()
        .find(|property| property.key == key)
        .map(|property| &property.value)
}

/// The level in a `Props` object, that of its loudest channel.
fn level_of(props: &Object) -> Option<Level> {
    let Some(Value::ValueArray(ValueArray::Float(volumes))) =
        value(props, spa::sys::SPA_PROP_channelVolumes)
    else {
        return None;
    };
    let loudest = volumes.iter().copied().reduce(f32::max)?;
    Some(Level {
        volume: Volume {
            percent: percent(loudest),
            muted: value(props, spa::sys::SPA_PROP_mute) == Some(&Value::Bool(true)),
        },
        channels: volumes.len(),
    })
}

/// The `card.profile.device` a `Route` object serves, and the route.
fn route_of(route: &Object) -> Option<(i32, Route)> {
    let int = |key| match value(route, key) {
        Some(Value::Int(value)) => Some(*value),
        _ => None,
    };
    let Some(Value::Object(props)) = value(route, spa::sys::SPA_PARAM_ROUTE_props) else {
        return None;
    };
    Some((
        int(spa::sys::SPA_PARAM_ROUTE_device)?,
        Route {
            index: int(spa::sys::SPA_PARAM_ROUTE_index)?,
            level: level_of(props)?,
            port: port_of(route),
        },
    ))
}

/// What the information of a `Route` object says that it leads to: a count,
/// then keys and values in turn.
fn port_of(route: &Object) -> Port {
    let Some(Value::Struct(info)) = value(route, spa::sys::SPA_PARAM_ROUTE_info) else {
        return Port::Other;
    };
    let about = |key: &str| {
        info.get(1..)?.chunks_exact(2).find_map(|pair| match pair {
            [Value::String(name), Value::String(value)] if name == key => Some(value.as_str()),
            _ => None,
        })
    };
    match about("port.type") {
        Some("speaker") => Port::Speakers,
        Some("headphones" | "headset") => Port::Headphones,
        Some("hdmi") => Port::Display(
            about("device.product.name")
                .filter(|name| !name.is_empty())
                .map(str::to_owned),
        ),
        _ => Port::Other,
    }
}

/// The `Props` object of `level`, for the parameter `param`.
fn level_object(level: Level, param: ParamType) -> Object {
    let volumes = vec![linear(level.volume.percent); level.channels];
    Object {
        type_: spa::sys::SPA_TYPE_OBJECT_Props,
        id: param.as_raw(),
        properties: vec![
            Property::new(spa::sys::SPA_PROP_mute, Value::Bool(level.volume.muted)),
            Property::new(
                spa::sys::SPA_PROP_channelVolumes,
                Value::ValueArray(ValueArray::Float(volumes)),
            ),
        ],
    }
}

/// The `Route` object that gives `route` its level and has WirePlumber keep
/// it.
fn route_object(position: i32, route: Route) -> Object {
    Object {
        type_: spa::sys::SPA_TYPE_OBJECT_ParamRoute,
        id: ParamType::Route.as_raw(),
        properties: vec![
            Property::new(spa::sys::SPA_PARAM_ROUTE_index, Value::Int(route.index)),
            Property::new(spa::sys::SPA_PARAM_ROUTE_device, Value::Int(position)),
            Property::new(
                spa::sys::SPA_PARAM_ROUTE_props,
                Value::Object(level_object(route.level, ParamType::Route)),
            ),
            Property::new(spa::sys::SPA_PARAM_ROUTE_save, Value::Bool(true)),
        ],
    }
}

/// The percentage of a linear gain on the cubic scale, on which equal steps
/// sound equal; a gain above 1 counts as 100.
fn percent(linear: f32) -> u8 {
    (linear.cbrt().clamp(0.0, 1.0) * 100.0).round() as u8
}

fn linear(percent: u8) -> f32 {
    (f32::from(percent) / 100.0).powi(3)
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use hearth_test_pipewire::PipeWire;

    use super::*;

    const TIMEOUT: Duration = Duration::from_secs(15);

    fn heard(percent: u8) -> Volume {
        Volume {
            percent,
            muted: false,
        }
    }

    #[test]
    fn every_percentage_survives_the_cubic_scale() {
        for value in 0..=100 {
            assert_eq!(percent(linear(value)), value);
        }
        assert_eq!(percent(1.5), 100);
    }

    #[test]
    fn a_route_keeps_its_level_through_its_object() {
        let route = Route {
            index: 3,
            level: Level {
                volume: Volume {
                    percent: 35,
                    muted: true,
                },
                channels: 2,
            },
            port: Port::Other,
        };
        let read = bytes(route_object(1, route.clone()))
            .ok()
            .as_deref()
            .and_then(Pod::from_bytes)
            .and_then(object)
            .as_ref()
            .and_then(route_of);
        assert_eq!(read, Some((1, route)));
    }

    #[test]
    fn a_route_tells_what_it_leads_to() {
        let port = |about: &[(&str, &str)]| {
            let mut info = vec![Value::Int(about.len() as i32)];
            for (key, value) in about {
                info.extend([key, value].map(|text| Value::String((*text).to_owned())));
            }
            port_of(&Object {
                type_: spa::sys::SPA_TYPE_OBJECT_ParamRoute,
                id: ParamType::Route.as_raw(),
                properties: vec![Property::new(
                    spa::sys::SPA_PARAM_ROUTE_info,
                    Value::Struct(info),
                )],
            })
        };
        assert_eq!(port(&[("port.type", "speaker")]), Port::Speakers);
        let jack = [("route.hidden", "false"), ("port.type", "headphones")];
        assert_eq!(port(&jack), Port::Headphones);
        assert_eq!(port(&[("port.type", "hdmi")]), Port::Display(None));
        let tv = [("port.type", "hdmi"), ("device.product.name", "TV")];
        assert_eq!(port(&tv), Port::Display(Some("TV".to_owned())));
        assert_eq!(port(&[("port.type", "line")]), Port::Other);
        assert_eq!(port(&[]), Port::Other);
    }

    #[test]
    fn the_default_sink_is_named_in_json() {
        assert_eq!(
            sink_name(r#"{"name":"alsa_output.pci"}"#).as_deref(),
            Some("alsa_output.pci")
        );
        assert_eq!(sink_name("alsa_output.pci"), None);
    }

    #[test]
    fn a_route_goes_once_the_server_lists_the_routes_without_it() {
        let route = |index| Route {
            index,
            level: Level {
                volume: heard(50),
                channels: 2,
            },
            port: Port::Other,
        };
        let mut routes = Routes::default();
        for (place, position) in [(0, 10), (1, 11), (3, 13)] {
            routes.receive(place, position, route(position));
        }
        routes.receive(0, 10, route(20));
        assert_eq!(routes.at(10), Some(route(20)));
        assert_eq!(routes.at(11), Some(route(11)), "not known to be gone yet");
        routes.receive(3, 13, route(13));
        assert_eq!(routes.at(11), None);
        assert_eq!(routes.at(13), Some(route(13)));

        routes.receive(0, 12, route(12));
        assert_eq!(routes.at(10), None, "replaced");
        assert_eq!(routes.at(12), Some(route(12)));
    }

    /// The null sink belongs to no card: its level is the node's own.
    #[test]
    fn the_volume_of_the_default_sink_is_followed_and_changed() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let graph = PipeWire::start(dir.path())?;
        let socket = dir.path().join("pipewire-0");
        let (volume, volumes) = channel();
        let (report, reports) = mpsc::channel();
        let served = thread::spawn(move || {
            let mixer = Mixer::shared(move |event| {
                if let Event::Volume(volume) = event {
                    // The test may have ended.
                    let _ = report.send(volume);
                }
            });
            serve(socket.to_str(), volumes, &mixer).1
        });
        assert_eq!(reports.recv_timeout(TIMEOUT)?, Some(heard(100)));
        let quiet = Volume {
            percent: 40,
            muted: true,
        };
        for asked in [heard(40), quiet, heard(45)] {
            volume
                .send(asked)
                .map_err(|_| anyhow!("the audio thread ended"))?;
            assert_eq!(reports.recv_timeout(TIMEOUT)?, Some(asked));
        }
        drop(graph);
        assert_eq!(reports.recv_timeout(TIMEOUT)?, None, "the server is gone");
        served
            .join()
            .map_err(|_| anyhow!("the audio thread panicked"))?
    }

    #[test]
    fn the_volume_follows_the_output_in_use_and_the_next_server() -> Result<()> {
        const OTHER_SINK: &str = "other-sink";
        let (first_dir, second_dir) = (tempfile::tempdir()?, tempfile::tempdir()?);
        let first = PipeWire::start(first_dir.path())?;
        let _second = PipeWire::start(second_dir.path())?;
        let sockets = [&first_dir, &second_dir].map(|dir| dir.path().join("pipewire-0"));
        let (volume, mut volumes) = channel();
        let (report, reports) = mpsc::channel();
        let (output_report, outputs) = mpsc::channel();
        thread::spawn(move || {
            let mixer = Mixer::shared(move |event| {
                // The test may have ended.
                let _ = match event {
                    Event::Volume(volume) => report.send(volume).is_ok(),
                    Event::Output(output) => output_report.send(output).is_ok(),
                };
            });
            for socket in sockets {
                (volumes, _) = serve(socket.to_str(), volumes, &mixer);
            }
        });
        assert_eq!(reports.recv_timeout(TIMEOUT)?, Some(heard(100)));
        let ask = |asked| {
            volume
                .send(asked)
                .map_err(|_| anyhow!("the audio thread ended"))
        };
        ask(heard(40))?;
        assert_eq!(reports.recv_timeout(TIMEOUT)?, Some(heard(40)));

        let output = |name: &str| SoundOutput::Device(name.to_owned());
        assert_eq!(outputs.recv_timeout(TIMEOUT)?, output("Hearth test sink"));

        // None is reported until the level of the new output is known.
        first.add_sink(OTHER_SINK)?;
        while reports.recv_timeout(TIMEOUT)? != Some(heard(100)) {}
        assert_eq!(outputs.recv_timeout(TIMEOUT)?, output(OTHER_SINK));
        ask(heard(60))?;
        assert_eq!(reports.recv_timeout(TIMEOUT)?, Some(heard(60)));

        first.remove_sink(OTHER_SINK)?;
        while reports.recv_timeout(TIMEOUT)? != Some(heard(40)) {}
        assert_eq!(outputs.recv_timeout(TIMEOUT)?, output("Hearth test sink"));

        drop(first);
        assert_eq!(reports.recv_timeout(TIMEOUT)?, None);
        assert_eq!(reports.recv_timeout(TIMEOUT)?, Some(heard(100)));
        Ok(())
    }
}
