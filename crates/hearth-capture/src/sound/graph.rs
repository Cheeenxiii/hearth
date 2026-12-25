//! What of the sound server's graph is the game's, and the links and the target that go with it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use pipewire as pw;
use pw::core::CoreRc;
use pw::link::Link;
use pw::metadata::Metadata;
use pw::node::Node;
use pw::properties::properties;
use pw::registry::{GlobalObject, Listener, RegistryRc};
use pw::spa::utils::dict::DictRef;
use pw::types::ObjectType;
use tracing::{debug, warn};

use super::tap::{CENTER, INPUTS, LEFT, LOW, REAR, RIGHT, SURROUND_LEFT, SURROUND_RIGHT, Tap};
use super::{Error, Mode, unit};

/// The class of the nodes that WirePlumber links to the output in use.
const PLAYS: &str = "Stream/Output/Audio";
/// The class of a sink that WirePlumber never makes the default one.
const NOT_FOR_ALL: &str = "Audio/Sink/Internal";
/// The metadata key by which a stream is sent to a sink, given by its name.
const TARGET: &str = "target.object";

/// Follows the graph for as long as it lives.
pub(super) struct Graph {
    state: Rc<RefCell<State>>,
    _listener: Listener,
}

struct State {
    unit: String,
    core: CoreRc,
    tap: Tap,
    /// The ids of the tap's inputs, once they are announced.
    inputs: [Option<u32>; INPUTS.len()],
    /// Whether each client of the server is the game's.
    clients: HashMap<u32, bool>,
    /// The nodes that play, whoever they belong to.
    nodes: HashMap<u32, Playing>,
    /// The outputs of every node, by their ids.
    outputs: HashMap<u32, Output>,
    /// From an output to an input. They go with the connection, or with what they link.
    links: HashMap<(u32, u32), Link>,
    metadata: Option<(u32, Metadata)>,
    /// Where the game plays in [`Mode::Take`].
    silent: Option<Node>,
}

struct Playing {
    client: u32,
    /// Whether it was told to play to the silent sink.
    sent: bool,
}

struct Output {
    node: u32,
    /// Its place among those of the node.
    place: u32,
    channel: String,
}

impl Graph {
    pub(super) fn follow(unit: String, core: CoreRc, registry: &RegistryRc, tap: Tap) -> Graph {
        let state = Rc::new(RefCell::new(State {
            unit,
            core,
            tap,
            inputs: [None; INPUTS.len()],
            clients: HashMap::new(),
            nodes: HashMap::new(),
            outputs: HashMap::new(),
            links: HashMap::new(),
            metadata: None,
            silent: None,
        }));
        let listener = registry
            .add_listener_local()
            .global({
                let state = Rc::downgrade(&state);
                let registry = registry.clone();
                move |global| change(&state, |state| state.add(&registry, global))
            })
            .global_remove({
                let state = Rc::downgrade(&state);
                move |id| change(&state, |state| state.remove(id))
            })
            .register();
        Graph {
            state,
            _listener: listener,
        }
    }

    pub(super) fn set_mode(&self, mode: Mode) -> Result<(), Error> {
        self.state.borrow_mut().set_mode(mode)
    }
}

fn change(state: &Weak<RefCell<State>>, change: impl FnOnce(&mut State)) {
    if let Some(state) = state.upgrade() {
        let mut state = state.borrow_mut();
        change(&mut state);
        state.link();
        state.send();
    }
}

impl State {
    fn add(&mut self, registry: &RegistryRc, global: &GlobalObject<&DictRef>) {
        let Some(props) = global.props else {
            return;
        };
        let number = |key: &str| props.get(key).and_then(|value| value.parse::<u32>().ok());
        match global.type_ {
            // The server writes the process itself, from the socket, and lets no client change
            // it. The process may leave before its connection: it is looked up once, here.
            ObjectType::Client => {
                let of_game = props
                    .get("pipewire.sec.pid")
                    .is_some_and(|pid| unit::holds(&self.unit, pid));
                self.clients.insert(global.id, of_game);
            }
            // The server also writes which client a node is from.
            ObjectType::Node if props.get(*pw::keys::MEDIA_CLASS) == Some(PLAYS) => {
                if let Some(client) = number(*pw::keys::CLIENT_ID) {
                    let node = Playing {
                        client,
                        sent: false,
                    };
                    self.nodes.insert(global.id, node);
                }
            }
            ObjectType::Port => {
                let Some(node) = number(*pw::keys::NODE_ID) else {
                    return;
                };
                if props.get(*pw::keys::PORT_DIRECTION) == Some("out") {
                    let channel = props.get(*pw::keys::AUDIO_CHANNEL).unwrap_or_default();
                    let output = Output {
                        node,
                        place: number(*pw::keys::PORT_ID).unwrap_or_default(),
                        channel: channel.to_owned(),
                    };
                    self.outputs.insert(global.id, output);
                } else if self.tap.node() == Some(node) {
                    let name = props.get(*pw::keys::PORT_NAME);
                    if let Some(input) = INPUTS.iter().position(|input| name == Some(input.name)) {
                        self.inputs[input] = Some(global.id);
                    }
                }
            }
            ObjectType::Metadata if props.get("metadata.name") == Some("default") => {
                match registry.bind(global) {
                    Ok(metadata) => self.metadata = Some((global.id, metadata)),
                    Err(error) => warn!(%error, "the targets of the streams cannot be set"),
                }
                // A session manager that starts again knows of no target.
                self.forget_sent();
            }
            _ => {}
        }
    }

    fn remove(&mut self, id: u32) {
        self.clients.remove(&id);
        self.nodes.remove(&id);
        self.outputs.remove(&id);
        self.links.retain(|(output, _), _| *output != id);
        self.metadata.take_if(|(bound, _)| *bound == id);
    }

    fn is_of_game(&self, node: u32) -> bool {
        self.nodes
            .get(&node)
            .and_then(|node| self.clients.get(&node.client))
            .is_some_and(|of_game| *of_game)
    }

    /// Links each output of the game to the tap. The session manager makes the outputs again
    /// when the sink that the game plays to has other channels, and the links with them.
    ///
    /// The links are active ones: with passive links, the game is often left without a sink when
    /// the output of the console changes (WirePlumber 0.5.21).
    fn link(&mut self) {
        for (&id, output) in &self.outputs {
            if !self.is_of_game(output.node) {
                continue;
            }
            for input in inputs_of(&output.channel) {
                let Some(input) = self.inputs[*input] else {
                    continue;
                };
                if self.links.contains_key(&(id, input)) {
                    continue;
                }
                let created = self.core.create_object::<Link>(
                    "link-factory",
                    &properties! {
                        *pw::keys::LINK_OUTPUT_PORT => id.to_string(),
                        *pw::keys::LINK_INPUT_PORT => input.to_string(),
                    },
                );
                match created {
                    Ok(link) => {
                        debug!(node = output.node, channel = output.channel, "listening");
                        self.links.insert((id, input), link);
                    }
                    Err(error) => warn!(%error, "an output of the game is not listened to"),
                }
            }
        }
    }

    fn set_mode(&mut self, mode: Mode) -> Result<(), Error> {
        match mode {
            Mode::Listen => {
                // Dropping it has the server remove the sink.
                self.silent = None;
                self.forget_sent();
            }
            Mode::Take if self.silent.is_none() => {
                self.silent = Some(self.core.create_object(
                    "adapter",
                    &properties! {
                        *pw::keys::FACTORY_NAME => "support.null-audio-sink",
                        *pw::keys::NODE_NAME => silent_sink(&self.unit),
                        *pw::keys::MEDIA_CLASS => NOT_FOR_ALL,
                        "audio.position" => self.channels(),
                        // Its volume is not for WirePlumber to keep.
                        "state.restore-props" => "false",
                    },
                )?);
                self.send();
            }
            Mode::Take => {}
        }
        Ok(())
    }

    /// The channels that the game plays in now, which are those of the console's output. The
    /// session manager then has no outputs of the game to make again, at which the game can be
    /// left without a sink (WirePlumber 0.5.21).
    fn channels(&self) -> String {
        let mut outputs: Vec<_> = self
            .outputs
            .values()
            .filter(|output| self.is_of_game(output.node))
            .collect();
        outputs.sort_unstable_by_key(|output| (output.node, output.place));
        let Some(first) = outputs.first() else {
            return "FL,FR".to_owned();
        };
        let channels: Vec<_> = outputs
            .iter()
            .take_while(|output| output.node == first.node)
            .map(|output| output.channel.as_str())
            .collect();
        channels.join(",")
    }

    /// Tells the session manager to play the game to the silent sink. What it is told stays
    /// with the nodes of the game, and means nothing once that sink is gone.
    fn send(&mut self) {
        let (Some((_, metadata)), Some(_)) = (&self.metadata, &self.silent) else {
            return;
        };
        for (&id, node) in &mut self.nodes {
            if !node.sent && self.clients.get(&node.client) == Some(&true) {
                metadata.set_property(id, TARGET, None, Some(&silent_sink(&self.unit)));
                node.sent = true;
            }
        }
    }

    fn forget_sent(&mut self) {
        for node in self.nodes.values_mut() {
            node.sent = false;
        }
    }
}

/// The name of the silent sink, of this game alone: a target that outlives its sink leads
/// nowhere else.
fn silent_sink(unit: &str) -> String {
    format!("hearth-silent-{unit}")
}

/// The inputs of the tap that a channel goes to.
fn inputs_of(channel: &str) -> &'static [usize] {
    match channel {
        "FL" | "FLC" | "AUX0" => &[LEFT],
        "FR" | "FRC" | "AUX1" => &[RIGHT],
        "FC" => &[CENTER],
        "SL" | "RL" | "RLC" => &[SURROUND_LEFT],
        "SR" | "RR" | "RRC" => &[SURROUND_RIGHT],
        "RC" => &[REAR],
        "LFE" | "LFE2" => &[LOW],
        // A single channel, or one without a place.
        _ => &[LEFT, RIGHT],
    }
}
