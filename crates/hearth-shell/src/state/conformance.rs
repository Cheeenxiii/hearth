//! Conformance of the state machine to the navigation graph,
//! `docs/design/navigation.toml` ([ADR 0025](../../../../docs/adr/0025-navigation-graph-tooling.md)).
//!
//! Each state of the shell maps to a node of the graph ([`view`]). A walk
//! visits every state the shell reaches from home through the inputs it
//! takes: the buttons, the passage of time, and what the supervisor, the
//! compositor and logind report, each where it can happen. It follows the
//! graph's navigation stack along, and checks every step against it: the
//! node the shell shows exists; A, B and HOME lead where the node's
//! actions, `back` and `home` say; a system event leads where an `event:`
//! action of a node on the stack or a global event says, and nowhere
//! without one; and focus lands on the node's `entry.fresh` on a fresh
//! entry and on its `entry.return` on a return. Nodes the shell does not
//! implement yet are never reached, and are not failures.
//!
//! The walk stops at a number of inputs other than moves, which it takes
//! in any number: the combinations of a session, the order of the recent
//! row and the focus have no practical bound.

use std::collections::{HashMap, HashSet, VecDeque};

use std::time::{Duration, SystemTime};

use hearth_games::{Exit, InvalidGameId};

use super::*;
use crate::library::Library;
use crate::library::tests::library;

const GRAPH: &str = include_str!("../../../../docs/design/navigation.toml");
/// A walk that reaches more states than this has lost its bounds.
const MAX_STATES: usize = 500_000;
const COLUMNS: usize = 6;
/// Libraries walked, and the inputs other than moves of each walk: empty
/// slots, and the Library tile with its library.
const WALKS: [(usize, usize); 2] = [(3, 12), (ROW_SLOTS + 1, 6)];

type Error = Box<dyn std::error::Error>;

/// The parts of the graph the walk reads.
struct Graph {
    root: String,
    home_menu: String,
    playing: String,
    nodes: HashMap<String, Node>,
    globals: Vec<Global>,
}

struct Node {
    kind: String,
    phases: Vec<String>,
    back: String,
    home: String,
    home_else: Option<String>,
    fresh: String,
    back_to: String,
    actions: Vec<Edge>,
}

struct Edge {
    button: String,
    on: Option<String>,
    target: Option<String>,
    clears_stack: bool,
    closes_layers: bool,
}

struct Global {
    event: String,
    phases: Vec<String>,
    target: Option<String>,
    over_menu_if_playing: bool,
    closes_layers: bool,
}

fn string(table: &toml::Table, key: &str) -> Option<String> {
    table
        .get(key)
        .and_then(toml::Value::as_str)
        .map(str::to_owned)
}

fn required(table: &toml::Table, key: &str) -> Result<String, Error> {
    string(table, key).ok_or_else(|| format!("no `{key}` in {table:?}").into())
}

fn flag(table: &toml::Table, key: &str) -> bool {
    table
        .get(key)
        .and_then(toml::Value::as_bool)
        .unwrap_or(false)
}

fn strings(value: Option<&toml::Value>) -> Vec<String> {
    match value {
        Some(toml::Value::String(one)) => vec![one.clone()],
        Some(toml::Value::Array(many)) => many
            .iter()
            .filter_map(|value| value.as_str().map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    }
}

fn tables<'a>(table: &'a toml::Table, key: &str) -> impl Iterator<Item = &'a toml::Table> {
    table
        .get(key)
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(toml::Value::as_table)
}

impl Graph {
    fn parse(text: &str) -> Result<Self, Error> {
        let file: toml::Table = text.parse()?;
        let meta = file
            .get("meta")
            .and_then(toml::Value::as_table)
            .ok_or("no [meta]")?;
        let mut nodes = HashMap::new();
        for node in tables(&file, "node") {
            let entry = node
                .get("entry")
                .and_then(toml::Value::as_table)
                .ok_or("a node without entry")?;
            let mut phases = strings(node.get("phase"));
            if phases.is_empty() {
                phases.push("shell".into());
            }
            let actions = tables(node, "action")
                .map(|action| {
                    Ok(Edge {
                        button: required(action, "button")?,
                        on: string(action, "on"),
                        target: string(action, "target"),
                        clears_stack: flag(action, "clears_stack"),
                        closes_layers: flag(action, "closes_layers"),
                    })
                })
                .collect::<Result<_, Error>>()?;
            nodes.insert(
                required(node, "id")?,
                Node {
                    kind: required(node, "kind")?,
                    phases,
                    back: string(node, "back").unwrap_or_default(),
                    home: string(node, "home").unwrap_or_default(),
                    home_else: string(node, "home_else"),
                    fresh: required(entry, "fresh")?,
                    back_to: required(entry, "return")?,
                    actions,
                },
            );
        }
        let globals = tables(&file, "global_event")
            .map(|global| {
                Ok(Global {
                    event: required(global, "event")?,
                    phases: strings(global.get("phases")),
                    target: string(global, "target"),
                    over_menu_if_playing: string(global, "over").as_deref()
                        == Some("home-menu-if-playing"),
                    closes_layers: flag(global, "closes_layers"),
                })
            })
            .collect::<Result<_, Error>>()?;
        Ok(Self {
            root: required(meta, "root")?,
            home_menu: required(meta, "home_menu")?,
            playing: required(meta, "playing")?,
            nodes,
            globals,
        })
    }

    fn node(&self, id: &str) -> Result<&Node, String> {
        self.nodes
            .get(id)
            .ok_or_else(|| format!("`{id}` is not a node of the graph"))
    }

    /// Whether a node stays over a node whose event replaces it: the HOME
    /// menu, and the nodes of system events.
    fn stays(&self, id: &str) -> bool {
        id == self.home_menu
            || self
                .globals
                .iter()
                .any(|global| global.target.as_deref() == Some(id))
    }

    fn is_layer(&self, id: &str) -> bool {
        self.nodes.get(id).is_some_and(|node| node.kind == "layer")
    }
}

/// A focusable element, as an `on` value names it, and its stable id.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Element {
    kind: &'static str,
    name: Option<&'static str>,
    id: String,
}

impl Element {
    fn game(game: usize) -> Self {
        Self {
            kind: "game",
            name: None,
            id: format!("game:{game}"),
        }
    }

    fn named(kind: &'static str, name: &'static str) -> Self {
        Self {
            kind,
            name: Some(name),
            id: format!("{kind}:{name}"),
        }
    }

    /// Whether an action's `on` value accepts the element: the kind alone,
    /// or the kind and the name.
    fn accepted_by(&self, on: &str) -> bool {
        on == self.kind
            || self
                .name
                .is_some_and(|name| on == format!("{}:{name}", self.kind))
    }
}

/// What the shell shows, as the graph names it.
struct View {
    node: &'static str,
    elements: Vec<Element>,
    focus: Option<Element>,
}

/// The node of the graph the shell shows, its elements and its focus.
fn view(shell: &Shell) -> View {
    if shell.sleep == Sleep::Asleep {
        return View {
            node: "Asleep",
            elements: Vec::new(),
            focus: None,
        };
    }
    let dialog = |dialog: &Dialog| {
        let (node, confirm) = match dialog.confirm {
            Confirm::Switch { .. } => ("Confirm (switch)", "Close and play"),
            Confirm::Close => ("Confirm (close)", "Close"),
        };
        let elements = vec![
            Element::named("button", "Cancel"),
            Element::named("button", confirm),
        ];
        let focus = elements[usize::from(dialog.focus == DialogButton::Confirm)].clone();
        View {
            node,
            elements,
            focus: Some(focus),
        }
    };
    match &shell.screen {
        Screen::Home {
            dialog: Some(shown),
        }
        | Screen::HomeMenu {
            dialog: Some(shown),
            ..
        } => dialog(shown),
        Screen::Home { dialog: None } => {
            let (node, elements, focus) = home_elements(shell);
            View {
                node,
                focus: elements.get(focus).cloned(),
                elements,
            }
        }
        Screen::Launching { game, spinner, .. } => {
            let (_, elements, focus) = home_elements(shell);
            View {
                node: if *spinner {
                    "Launching (spinner)"
                } else {
                    "Launching"
                },
                elements: vec![Element::game(*game)],
                focus: elements.get(focus).cloned(),
            }
        }
        Screen::Playing => View {
            node: "Playing",
            elements: Vec::new(),
            focus: None,
        },
        Screen::HomeMenu { dialog: None, .. } => {
            let entry = |entry| match entry {
                MenuEntry::Resume => Element::named("entry", "Resume"),
                MenuEntry::Home => Element::named("entry", "Home"),
                MenuEntry::CloseGame => Element::named("entry", "Close game"),
            };
            View {
                node: "HOME menu",
                elements: shell.menu_entries().into_iter().map(entry).collect(),
                focus: shell.menu_entry().map(entry),
            }
        }
    }
}

/// Home's node, its elements and the position of its focus.
fn home_elements(shell: &Shell) -> (&'static str, Vec<Element>, usize) {
    match shell.home.view {
        HomeView::Recent => {
            let row = shell.recent();
            let elements = (0..row.elements())
                .filter_map(|index| row.slot(index).map(|slot| (index, slot)))
                .map(|(index, slot)| match slot {
                    Slot::Game(game) => Element::game(game),
                    Slot::Empty => Element {
                        kind: "slot",
                        name: None,
                        id: format!("slot:{index}"),
                    },
                    Slot::Library => Element::named("tile", "Library"),
                })
                .collect();
            ("Home Recent", elements, shell.home.recent_focus)
        }
        HomeView::Library => (
            "Home Library",
            (0..shell.library.len()).map(Element::game).collect(),
            shell.home.library_focus,
        ),
    }
}

/// An entry of the graph's navigation stack, with the focus it had when a
/// node opened over it.
#[derive(Debug, Clone)]
struct Entry {
    node: String,
    focus: Option<String>,
    /// Shown again after the stack was cleared to it: its fresh rule
    /// applies.
    cleared: bool,
}

impl Entry {
    fn new(node: &str) -> Self {
        Self {
            node: node.to_owned(),
            focus: None,
            cleared: false,
        }
    }
}

/// Clears the stack to its root, which shows by its fresh rule.
fn clear(stack: &mut Vec<Entry>) {
    stack.truncate(1);
    if let Some(root) = stack.first_mut() {
        root.focus = None;
        root.cleared = true;
    }
}

/// How the node on top of the stack was reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Entered {
    Fresh,
    Return,
    /// The node on top did not change.
    Same,
}

/// A place the graph allows after an input.
#[derive(Debug, Clone)]
struct Outcome {
    stack: Vec<Entry>,
    entered: Entered,
    home_pending: bool,
}

/// What the graph allows after an input, from the stack `stack`.
struct Expect<'a> {
    graph: &'a Graph,
    stack: &'a [Entry],
    home_pending: bool,
}

impl Expect<'_> {
    fn same(&self) -> Outcome {
        Outcome {
            stack: self.stack.to_vec(),
            entered: Entered::Same,
            home_pending: self.home_pending,
        }
    }

    fn top(&self) -> &str {
        self.stack.last().map_or("", |entry| entry.node.as_str())
    }

    fn with(&self, stack: Vec<Entry>, entered: Entered) -> Outcome {
        Outcome {
            stack,
            entered,
            home_pending: false,
        }
    }

    /// Pops the layers on top, but the HOME menu over a paused game when
    /// `keep_menu`.
    fn close_layers(&self, stack: &mut Vec<Entry>, keep_menu: bool) {
        while let Some(top) = stack.last() {
            let paused_menu = top.node == self.graph.home_menu
                && stack.len() >= 2
                && stack[stack.len() - 2].node == self.graph.playing;
            if !self.graph.is_layer(&top.node) || (keep_menu && paused_menu) {
                break;
            }
            stack.pop();
        }
    }

    /// Opens `target` from the top of the stack by an action.
    fn open(&self, edge: &Edge, target: &str) -> Outcome {
        let mut stack = self.stack.to_vec();
        match target {
            "pop" => {
                stack.pop();
                return self.with(stack, Entered::Return);
            }
            "pop-layers" => {
                self.close_layers(&mut stack, false);
                return self.with(stack, Entered::Return);
            }
            _ => {}
        }
        if edge.clears_stack {
            clear(&mut stack);
        } else if edge.closes_layers {
            self.close_layers(&mut stack, target != self.graph.playing);
        }
        if stack.last().is_none_or(|top| top.node != target) {
            stack.push(Entry::new(target));
        }
        self.with(stack, Entered::Fresh)
    }

    /// A on the focused element: an A action that accepts it leads to its
    /// target; with none, nothing changes.
    fn accept(&self, focus: Option<&Element>) -> Result<Vec<Outcome>, String> {
        let node = self.graph.node(self.top())?;
        let outcomes: Vec<Outcome> = node
            .actions
            .iter()
            .filter(|edge| edge.button == "A")
            .filter(|edge| match &edge.on {
                None => true,
                Some(on) => focus.is_some_and(|focus| focus.accepted_by(on)),
            })
            .filter_map(|edge| edge.target.as_deref().map(|target| self.open(edge, target)))
            .collect();
        Ok(if outcomes.is_empty() {
            vec![self.same()]
        } else {
            outcomes
        })
    }

    fn back(&self) -> Result<Outcome, String> {
        let node = self.graph.node(self.top())?;
        match node.back.as_str() {
            "pop" => {
                let mut stack = self.stack.to_vec();
                stack.pop();
                Ok(self.with(stack, Entered::Return))
            }
            "none" => Ok(self.same()),
            other => Err(format!("`back = {other}` is not walked yet")),
        }
    }

    fn home(&self) -> Result<Outcome, String> {
        self.home_on(self.stack.to_vec(), false)
    }

    /// HOME at the top of `stack`; `after_event` when a deferred HOME acts.
    fn home_on(&self, mut stack: Vec<Entry>, after_event: bool) -> Result<Outcome, String> {
        let top = stack
            .last()
            .map(|entry| entry.node.clone())
            .unwrap_or_default();
        let node = self.graph.node(&top)?;
        match node.home.as_str() {
            "menu" => {
                stack.push(Entry::new(&self.graph.home_menu));
                Ok(self.with(stack, Entered::Fresh))
            }
            "close" => {
                stack.pop();
                Ok(self.with(stack, Entered::Return))
            }
            "close-all" => {
                stack.pop();
                if stack
                    .last()
                    .is_some_and(|entry| entry.node == self.graph.home_menu)
                {
                    stack.pop();
                    Ok(self.with(stack, Entered::Return))
                } else if node.home_else.as_deref() == Some("menu") {
                    self.home_on(stack, after_event)
                } else {
                    Err(format!("`{top}` closes all without the HOME menu under it"))
                }
            }
            "deferred" if !after_event => Ok(Outcome {
                home_pending: !self.home_pending,
                ..self.same()
            }),
            "deferred" | "none" => Ok(self.with(stack, Entered::Same)),
            other => Err(format!("`home = {other}` is not walked yet")),
        }
    }

    /// A system event, by its names in the graph: the `event:` action of the
    /// topmost node on the stack that has one, otherwise a global event of
    /// the shell phase, otherwise nothing changes.
    fn event(&self, names: &[&str]) -> Result<Vec<Outcome>, String> {
        for position in (0..self.stack.len()).rev() {
            let node = self.graph.node(&self.stack[position].node)?;
            let outcomes: Vec<Outcome> = node
                .actions
                .iter()
                .filter(|edge| {
                    names
                        .iter()
                        .any(|name| edge.button.strip_prefix("event:") == Some(name))
                })
                .map(|edge| self.replace(position, edge))
                .collect::<Result<_, _>>()?;
            if !outcomes.is_empty() {
                return Ok(outcomes);
            }
        }
        let top = self.graph.node(self.top())?;
        let globals: Vec<&Global> = self
            .graph
            .globals
            .iter()
            .filter(|global| names.contains(&global.event.as_str()))
            .filter(|global| global.phases.iter().any(|phase| top.phases.contains(phase)))
            .filter(|global| {
                global
                    .target
                    .as_ref()
                    .is_none_or(|target| self.stack.iter().all(|entry| &entry.node != target))
            })
            .collect();
        if globals.is_empty() {
            return Ok(vec![self.same()]);
        }
        Ok(globals
            .into_iter()
            .map(|global| match &global.target {
                None => self.same(),
                Some(target) => {
                    let mut stack = self.stack.to_vec();
                    if global.over_menu_if_playing && self.top() == self.graph.playing {
                        stack.push(Entry::new(&self.graph.home_menu));
                    }
                    if global.closes_layers {
                        self.close_layers(&mut stack, true);
                    }
                    stack.push(Entry::new(target));
                    self.with(stack, Entered::Fresh)
                }
            })
            .collect())
    }

    /// The node at `position` acts on its event: the layers it opened close,
    /// the HOME menu stays over it, and its target replaces it.
    fn replace(&self, position: usize, edge: &Edge) -> Result<Outcome, String> {
        let mut stack = self.stack[..position].to_vec();
        let kept: Vec<Entry> = if edge.closes_layers {
            self.close_layers(&mut stack, true);
            Vec::new()
        } else {
            self.stack[position + 1..]
                .iter()
                .filter(|entry| self.graph.stays(&entry.node))
                .cloned()
                .collect()
        };
        let entered = match edge.target.as_deref() {
            None => return Ok(self.same()),
            Some("pop") => Entered::Return,
            Some(target) => {
                if edge.clears_stack {
                    clear(&mut stack);
                }
                if stack.last().is_none_or(|top| top.node != target) {
                    stack.push(Entry::new(target));
                }
                Entered::Fresh
            }
        };
        if !kept.is_empty() {
            stack.extend(kept);
            return Ok(Outcome {
                stack,
                entered: Entered::Same,
                home_pending: self.home_pending,
            });
        }
        // A HOME deferred on the node acts once its event leaves it.
        if self.home_pending && position + 1 == self.stack.len() {
            return self.home_on(stack, true);
        }
        Ok(self.with(stack, entered))
    }
}

/// Whether focus follows the rule `rule` of `entry.fresh`.
fn check_fresh(rule: &str, view: &View) -> Result<(), String> {
    let focus = view.focus.as_ref().map(|focus| focus.id.as_str());
    let expected = if rule == "none" {
        None
    } else if rule == "first" {
        view.elements.first().map(|first| first.id.as_str())
    } else if rule == "safe-choice" {
        return match &view.focus {
            Some(Element {
                kind: "button",
                name: Some("Cancel" | "Keep"),
                ..
            }) => Ok(()),
            _ => Err(format!("focus on {focus:?}, not on the safe choice")),
        };
    } else if let Some(alternatives) = rule.strip_prefix("fixed:") {
        alternatives
            .split('|')
            .find_map(|on| view.elements.iter().find(|element| element.accepted_by(on)))
            .map(|element| element.id.as_str())
    } else {
        return Err(format!("the fresh rule `{rule}` is not walked yet"));
    };
    if focus == expected {
        Ok(())
    } else {
        Err(format!(
            "fresh entry `{rule}`: focus on {focus:?}, expected {expected:?}"
        ))
    }
}

/// Whether focus follows the rule `rule` of `entry.return`, `stored` being
/// the focus the node had when a node opened over it.
fn check_return(rule: &str, fresh: &str, view: &View, stored: Option<&str>) -> Result<(), String> {
    match rule {
        "opener" | "stable-id" => {
            let focus = view.focus.as_ref().map(|focus| focus.id.as_str());
            // When the element is gone, stable focus applies: not walked.
            match stored.filter(|id| view.elements.iter().any(|element| element.id == *id)) {
                Some(id) if focus != Some(id) => Err(format!(
                    "return `{rule}`: focus on {focus:?}, expected {id}"
                )),
                _ => Ok(()),
            }
        }
        "fresh" => check_fresh(fresh, view),
        other => Err(format!("the return rule `{other}` is not walked yet")),
    }
}

/// What the outside world knows of the game unit, as far as the walk
/// drives it.
#[derive(Debug, Clone, Default)]
struct World {
    /// Which of two names the next unit takes: a unit starts only once the
    /// one before it has ended.
    second: bool,
    unit: Option<Unit>,
    /// The foreground the shell asked for and the compositor has not
    /// reported yet.
    requested: Option<Option<String>>,
}

#[derive(Debug, Clone)]
struct Unit {
    name: String,
    started: bool,
    mapped: bool,
    stop_requested: bool,
}

impl World {
    fn apply(&mut self, effects: &[Effect]) {
        for effect in effects {
            match effect {
                Effect::StartGame { .. } => {
                    self.second = !self.second;
                    self.unit = Some(Unit {
                        name: format!("hearth-game-{}.service", u8::from(self.second)),
                        started: false,
                        mapped: false,
                        stop_requested: false,
                    });
                }
                Effect::StopGame => {
                    if let Some(unit) = &mut self.unit {
                        unit.stop_requested = true;
                    }
                }
                Effect::ShowHome => self.requested = Some(None),
                Effect::ShowGame { instance } => self.requested = Some(Some(instance.clone())),
                _ => {}
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Symbol {
    A,
    B,
    Home,
    Move(Direction),
    Tick,
    Started,
    Mapped,
    StartFailed,
    Exited,
    PowerKey,
    Sleep,
    Wake,
}

const SYMBOLS: [Symbol; 15] = [
    Symbol::A,
    Symbol::B,
    Symbol::Home,
    Symbol::Move(Direction::Up),
    Symbol::Move(Direction::Down),
    Symbol::Move(Direction::Left),
    Symbol::Move(Direction::Right),
    Symbol::Tick,
    Symbol::Started,
    Symbol::Mapped,
    Symbol::StartFailed,
    Symbol::Exited,
    Symbol::PowerKey,
    Symbol::Sleep,
    Symbol::Wake,
];

/// A state of the walk: the shell, the world around it and the graph's
/// stack that follows it.
#[derive(Clone)]
struct State {
    shell: Shell,
    now: u64,
    /// Sessions recorded so far, the clock of `last_played`.
    sessions: u64,
    world: World,
    stack: Vec<Entry>,
    home_pending: bool,
}

impl State {
    /// A key that tells states apart, without the clock: every input of the
    /// walk but `Tick` happens at the same time, and `Tick` passes every
    /// deadline the state machine sets.
    fn key(&self) -> String {
        let mut shell = self.shell.clone();
        // The order of the games' last plays, not their times.
        let mut played: Vec<usize> = (0..shell.library.len())
            .filter(|&index| {
                shell
                    .library
                    .get(index)
                    .is_some_and(|game| game.last_played.is_some())
            })
            .collect();
        played.sort_by_key(|&index| shell.library.get(index).and_then(|game| game.last_played));
        shell.library = Library::default();
        shell.now_ms = 0;
        shell.notices = Notices::default();
        if let Screen::Launching { spinner_at, .. } = &mut shell.screen {
            *spinner_at = 0;
        }
        if let Some(shown) = &mut shell.spinner_shown {
            shown.since_ms = 0;
        }
        if let Sleep::Woken { swallow_until_ms } = &mut shell.sleep {
            *swallow_until_ms = 0;
        }
        format!(
            "{played:?}{shell:?}{:?}{:?}{}",
            self.world, self.stack, self.home_pending
        )
    }

    /// Hands `input` to the shell; the compositor reports at once the
    /// foreground the shell asks for.
    fn handle(&mut self, input: Input) {
        let effects = self.shell.handle(self.now, input);
        self.world.apply(&effects);
        if let Some(foreground) = self.world.requested.take() {
            self.handle(Input::Foreground(foreground));
        }
    }

    fn press(&mut self, action: Action) {
        self.handle(Input::Pressed(action));
        self.handle(Input::Released(action));
    }

    /// Feeds `symbol` to the shell, if it can happen now, and returns the
    /// names of the system event it is in the graph.
    fn feed(&mut self, symbol: Symbol) -> Option<Vec<&'static str>> {
        let asleep = self.shell.sleep == Sleep::Asleep;
        let unit = self.world.unit.clone();
        match symbol {
            Symbol::A => self.press(Action::Accept),
            Symbol::B => self.press(Action::Back),
            Symbol::Home => self.press(Action::Guide),
            Symbol::Move(direction) => self.press(match direction {
                Direction::Up => Action::Up,
                Direction::Down => Action::Down,
                Direction::Left => Action::Left,
                Direction::Right => Action::Right,
            }),
            Symbol::Tick => {
                self.shell.next_deadline_ms()?;
                self.now += SPINNER_AFTER_MS;
                self.handle(Input::Tick);
                return Some(vec!["one-second"]);
            }
            Symbol::Started => {
                let unit = unit.filter(|unit| !unit.started)?;
                if let Some(current) = &mut self.world.unit {
                    current.started = true;
                }
                self.handle(Input::GameStarted {
                    instance: unit.name,
                });
                // The launch's game maps once the shell knows its unit.
                return Some(if unit.mapped && !unit.stop_requested {
                    vec!["game-mapped"]
                } else {
                    Vec::new()
                });
            }
            Symbol::Mapped => {
                let unit = unit.filter(|unit| !unit.mapped)?;
                if let Some(current) = &mut self.world.unit {
                    current.mapped = true;
                }
                self.handle(Input::GameMapped(unit.name));
                // A game being stopped never comes to the front.
                return Some(if unit.stop_requested || !unit.started {
                    Vec::new()
                } else {
                    vec!["game-mapped"]
                });
            }
            Symbol::StartFailed => {
                let unit = unit.filter(|unit| !unit.started && !unit.mapped)?;
                self.world.unit = None;
                self.handle(Input::GameStartFailed(None));
                return Some(if unit.stop_requested {
                    Vec::new()
                } else {
                    vec!["game-failed"]
                });
            }
            Symbol::Exited => {
                let unit = unit.filter(|unit| unit.started)?;
                // The graph knows the end of a game by itself only while
                // it launches or plays: the end of a suspended game is
                // not one of its events.
                let in_graph = self.stack.iter().any(|entry| {
                    matches!(
                        entry.node.as_str(),
                        "Playing" | "Launching" | "Launching (spinner)"
                    )
                });
                if !unit.stop_requested && !in_graph {
                    return None;
                }
                self.world.unit = None;
                // The supervisor records a session that came to the front
                // before it reports the end.
                if let Some(record) = self
                    .shell
                    .session
                    .as_ref()
                    .filter(|session| session.shown)
                    .and_then(|session| self.shell.library.get(session.game))
                {
                    self.sessions += 1;
                    let record = hearth_library::Game {
                        last_played: Some(
                            SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000 + self.sessions),
                        ),
                        ..record.clone()
                    };
                    self.handle(Input::Played(record));
                }
                self.handle(Input::GameExited(Exit::Normal));
                if unit.mapped {
                    self.handle(Input::GameGone(unit.name));
                }
                return Some(if unit.stop_requested {
                    Vec::new()
                } else {
                    vec!["game-exited", "game-failed"]
                });
            }
            Symbol::PowerKey => {
                self.handle(Input::PowerKey { pressed: true });
                self.handle(Input::PowerKey { pressed: false });
                return Some(vec!["power-key-short"]);
            }
            Symbol::Sleep => {
                if asleep {
                    return None;
                }
                self.handle(Input::GoingToSleep);
                return Some(vec!["prepare-for-sleep"]);
            }
            Symbol::Wake => {
                if !asleep {
                    return None;
                }
                self.handle(Input::Woke);
                // The press that woke the console is past.
                self.now += WAKE_SWALLOW_MS;
                return Some(vec!["wake"]);
            }
        }
        Some(Vec::new())
    }
}

/// The result of a walk.
struct Walk {
    states: usize,
    nodes: HashSet<&'static str>,
    failures: Vec<String>,
}

/// Walks every state reachable from home with a library of `games`, in at
/// most `depth` inputs other than moves.
fn walk(graph: &Graph, games: usize, depth: usize) -> Result<Walk, InvalidGameId> {
    let mut shell = Shell::new(library(games)?);
    shell.handle(0, Input::LibraryColumns(COLUMNS));
    shell.handle(0, Input::Foreground(None));
    shell.handle(0, Input::Recovered(None));
    let start = State {
        stack: vec![Entry::new(&graph.root)],
        shell,
        now: 0,
        sessions: 0,
        world: World::default(),
        home_pending: false,
    };
    let mut result = Walk {
        states: 0,
        nodes: HashSet::new(),
        failures: Vec::new(),
    };
    let first = view(&start.shell);
    result.nodes.insert(first.node);
    if let Err(error) = graph
        .node(first.node)
        .and_then(|node| check_fresh(&node.fresh, &first))
    {
        result.failures.push(format!("at start: {error}"));
    }
    let mut seen = HashSet::from([start.key()]);
    let mut queue = VecDeque::from([(start, Vec::<Symbol>::new())]);
    while let Some((state, path)) = queue.pop_front() {
        result.states += 1;
        if result.states > MAX_STATES {
            result
                .failures
                .push(format!("more than {MAX_STATES} states"));
            break;
        }
        let deep = path
            .iter()
            .filter(|symbol| !matches!(symbol, Symbol::Move(_)))
            .count()
            >= depth;
        for symbol in SYMBOLS {
            if deep && !matches!(symbol, Symbol::Move(_)) {
                continue;
            }
            let mut next = state.clone();
            let before = view(&next.shell);
            let Some(events) = next.feed(symbol) else {
                continue;
            };
            let mut path = path.clone();
            path.push(symbol);
            match step(graph, &state, &before, &mut next, symbol, &events) {
                Ok(node) => {
                    result.nodes.insert(node);
                }
                Err(error) => {
                    result.failures.push(format!("{path:?}: {error}"));
                    continue;
                }
            }
            if seen.insert(next.key()) {
                queue.push_back((next, path));
            }
        }
    }
    Ok(result)
}

/// Checks one input against the graph and moves the graph's stack along;
/// returns the node the shell shows.
fn step(
    graph: &Graph,
    state: &State,
    before: &View,
    next: &mut State,
    symbol: Symbol,
    events: &[&str],
) -> Result<&'static str, String> {
    let expect = Expect {
        graph,
        stack: &state.stack,
        home_pending: state.home_pending,
    };
    if expect.top() != before.node {
        return Err(format!(
            "the shell shows `{}`, the graph's stack `{}`",
            before.node,
            expect.top()
        ));
    }
    let outcomes = match symbol {
        Symbol::A => expect.accept(before.focus.as_ref())?,
        Symbol::B => vec![expect.back()?],
        Symbol::Home => vec![expect.home()?],
        Symbol::Move(_) => vec![expect.same()],
        _ if events.is_empty() => vec![expect.same()],
        _ => expect.event(events)?,
    };
    let after = view(&next.shell);
    let node = graph.node(after.node)?;
    let reached: Vec<&Outcome> = outcomes
        .iter()
        .filter(|outcome| {
            outcome
                .stack
                .last()
                .is_some_and(|top| top.node == after.node)
        })
        .collect();
    if reached.is_empty() {
        let allowed: Vec<_> = outcomes
            .iter()
            .filter_map(|outcome| outcome.stack.last().map(|top| top.node.as_str()))
            .collect();
        return Err(format!(
            "{symbol:?} on `{}` led to `{}`; the graph allows {allowed:?}",
            before.node, after.node
        ));
    }
    // Actions whose conditions the walk does not evaluate may lead to the
    // same node: the focus of one of them must hold.
    let focus_holds = |outcome: &Outcome| {
        let top = outcome.stack.last();
        match outcome.entered {
            Entered::Fresh => check_fresh(&node.fresh, &after),
            Entered::Return if top.is_some_and(|top| top.cleared) => {
                check_fresh(&node.fresh, &after)
            }
            Entered::Return => check_return(
                &node.back_to,
                &node.fresh,
                &after,
                top.and_then(|top| top.focus.as_deref()),
            ),
            Entered::Same => Ok(()),
        }
    };
    let outcome = match reached.iter().find(|outcome| focus_holds(outcome).is_ok()) {
        Some(outcome) => *outcome,
        None => {
            let error = focus_holds(reached[0]).err().unwrap_or_default();
            return Err(format!("{symbol:?} to `{}`: {error}", after.node));
        }
    };
    let mut stack = outcome.stack.clone();
    let top = stack.len() - 1;
    stack[top].focus = after.focus.map(|focus| focus.id);
    stack[top].cleared = false;
    next.stack = stack;
    next.home_pending = outcome.home_pending;
    Ok(after.node)
}

#[test]
fn the_shell_follows_the_navigation_graph() -> Result<(), Error> {
    let graph = Graph::parse(GRAPH)?;
    let mut implemented = HashSet::new();
    let mut failures = Vec::new();
    for (games, depth) in WALKS {
        let walk = walk(&graph, games, depth)?;
        println!("{games} games: {} states", walk.states);
        implemented.extend(walk.nodes);
        failures.extend(
            walk.failures
                .into_iter()
                .map(|failure| format!("{games} games: {failure}")),
        );
    }
    let mut implemented: Vec<_> = implemented.into_iter().collect();
    implemented.sort_unstable();
    println!(
        "{} of {} nodes implemented: {}",
        implemented.len(),
        graph.nodes.len(),
        implemented.join(", ")
    );
    failures.sort();
    failures.dedup();
    assert!(
        failures.is_empty(),
        "{} departures from the graph, the first:\n{}",
        failures.len(),
        failures
            .iter()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
    Ok(())
}
