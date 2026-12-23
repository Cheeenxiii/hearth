//! What the client decides: it takes in the commands, what BlueZ says and the time, and gives
//! the effects to carry out.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Instant;

use async_channel::Sender;
use tracing::{info, warn};
use zbus::OwnedObjectPath;
use zbus::fdo::ManagedObjects;

use super::agent::{AgentCall, Question, digits};
use super::objects::{AdapterObject, DeviceObject, Objects, Signal, Switch, short};
use super::{Adapter, Code, Command, Delays, Device, DeviceId, Event, Failure, Kind};
use crate::names::clean;

/// What the state wants done. A `serial` comes back with the end of the work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    Report(Event),
    StartSearch {
        serial: u64,
        adapter: OwnedObjectPath,
    },
    StopSearch {
        serial: u64,
        adapter: OwnedObjectPath,
    },
    Set {
        adapter: OwnedObjectPath,
        switch: Switch,
        on: bool,
    },
    Pair {
        serial: u64,
        device: OwnedObjectPath,
        trust: bool,
    },
    CancelPairing,
    Trust {
        device: OwnedObjectPath,
    },
    Remove {
        device: OwnedObjectPath,
        removal: Removal,
    },
}

/// Why a device is removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Removal {
    Forget(DeviceId),
    /// To pair it anew, in the pairing of this serial.
    Repair(u64),
    /// Its pairing was given up just as it succeeded.
    GivenUp,
    /// It was paired automatically, and nobody uses it.
    Unused(OwnedObjectPath),
}

/// A switch of an adapter, on its way to where it is wanted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Switching {
    Asked,
    /// BlueZ refused; it is asked again then.
    Again(Instant),
}

/// A gamepad that automatic pairing paired.
#[derive(Debug)]
struct Claim {
    /// It is known to one adapter: another may hold a pairing of its own.
    device: OwnedObjectPath,
    fate: Fate,
}

/// Whether a gamepad that automatic pairing paired is of use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fate {
    /// Until it is kept or forgotten.
    Open,
    /// It lasts once BlueZ trusts it.
    Kept,
    /// It is to be removed, even if BlueZ came to trust it.
    Forgotten,
}

/// The trust or the removal of a gamepad paired automatically.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Settlement {
    Asked,
    /// It is asked again then, if there is still a reason to.
    Again(Instant),
}

/// The last search that could not start on an adapter.
#[derive(Debug)]
struct SearchFailure {
    serial: u64,
    failure: Failure,
}

/// The search as BlueZ carries it out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Search {
    Off,
    Starting,
    On,
    Stopping,
    /// It failed or stopped by itself; it starts again then.
    Again(Instant),
}

#[derive(Debug)]
struct Pairing {
    id: DeviceId,
    kind: Kind,
    serial: u64,
    automatic: bool,
    phase: Phase,
    question: Option<Asked>,
    started: Instant,
    /// A code was shown, so that it waits for the player.
    with_code: bool,
    /// Why it was given up, whatever BlueZ calls its end.
    given_up: Option<Failure>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Until BlueZ knows the device, unpaired.
    Finding {
        until: Instant,
    },
    Running,
}

/// A code the player was told of.
#[derive(Debug)]
struct Asked {
    code: Code,
    /// None for a code that calls for no answer.
    reply: Option<Sender<bool>>,
}

/// The attempts of automatic pairing at a gamepad that led to nothing.
#[derive(Debug, Clone, Copy)]
struct Attempts {
    count: u32,
    again: Instant,
}

/// A gamepad that automatic pairing may take.
struct Candidate {
    id: DeviceId,
    passed_over: u32,
    attempts: u32,
    seen: Instant,
    rssi: Option<i16>,
    ready: Instant,
}

impl Candidate {
    /// Those tried least go first, but nobody waits for ever: each time another one is chosen
    /// counts more.
    fn priority(&self) -> (u32, Reverse<u32>) {
        (self.passed_over, Reverse(self.attempts))
    }
}

/// The lists last reported.
#[derive(Debug, Default)]
struct Reported {
    adapter: Option<Adapter>,
    paired: Vec<Device>,
    found: Vec<Device>,
}

#[derive(Debug)]
pub struct State {
    delays: Delays,
    /// None while BlueZ is away.
    objects: Option<Objects>,
    /// The one in use.
    adapter: Option<OwnedObjectPath>,
    /// Whether the adapters are to be on; none before that is known.
    power: Option<bool>,
    search_asked: bool,
    automatic_asked: bool,
    /// Whether a search was wanted when last looked at.
    searching: bool,
    search: Search,
    search_serial: u64,
    /// The failure last reported, while no adapter can search.
    search_failure: Option<Failure>,
    /// The adapters whose last search could not start.
    failures: HashMap<OwnedObjectPath, SearchFailure>,
    /// The switches of the adapters that are to change.
    switching: HashMap<(OwnedObjectPath, Switch), Switching>,
    found: Vec<Device>,
    /// The devices found whose pairing failed. BlueZ may drop them, but the player is told to
    /// try them again.
    failed: HashSet<DeviceId>,
    pairing: Option<Pairing>,
    attempts: HashMap<DeviceId, Attempts>,
    /// The gamepads that automatic pairing pairs or paired. One that BlueZ knows paired but not
    /// trusted, and that is not here, is of no use to anybody.
    claims: HashMap<DeviceId, Claim>,
    settlements: HashMap<OwnedObjectPath, Settlement>,
    /// How often automatic pairing chose another gamepad while one waited. BlueZ may drop it
    /// meanwhile: it keeps its turn for when it is found again.
    passed_over: HashMap<DeviceId, u32>,
    /// When automatic pairing last chose among the gamepads found.
    compared_at: Option<Instant>,
    serial: u64,
    reported: Reported,
    effects: Vec<Effect>,
    wake: Option<Instant>,
}

impl State {
    pub fn new(delays: Delays) -> State {
        State {
            delays,
            objects: None,
            adapter: None,
            power: None,
            search_asked: false,
            automatic_asked: false,
            searching: false,
            search: Search::Off,
            search_serial: 0,
            search_failure: None,
            failures: HashMap::new(),
            switching: HashMap::new(),
            found: Vec::new(),
            failed: HashSet::new(),
            pairing: None,
            attempts: HashMap::new(),
            claims: HashMap::new(),
            settlements: HashMap::new(),
            passed_over: HashMap::new(),
            compared_at: None,
            serial: 0,
            reported: Reported::default(),
            effects: Vec::new(),
            wake: None,
        }
    }

    pub fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    /// When [`State::tick`] is due, if nothing happens before.
    pub fn wake(&self) -> Option<Instant> {
        self.wake
    }

    pub fn tick(&mut self, now: Instant) {
        self.settle(now);
    }

    /// BlueZ is there, with `objects`.
    pub fn attach(&mut self, objects: ManagedObjects, now: Instant) {
        // Three sightings at least before a gamepad is paired anew.
        self.objects = Some(Objects::new(objects, self.delays.repair / 2));
        self.settle(now);
    }

    /// BlueZ is away, and all that was asked of it.
    pub fn detach(&mut self, now: Instant) {
        self.objects = None;
        self.settlements.clear();
        self.settle(now);
    }

    pub fn signal(&mut self, signal: Signal, now: Instant) {
        if let Some(objects) = &mut self.objects {
            let discovering = |objects: &Objects| {
                let adapter = self.adapter.as_ref();
                adapter
                    .and_then(|path| objects.adapter(path))
                    .is_some_and(|adapter| adapter.powered && adapter.discovering)
            };
            let before = discovering(objects);
            objects.apply(signal, self.searching, now);
            if before && !discovering(objects) && self.search == Search::On {
                self.search = Search::Again(now + self.delays.search);
            }
        }
        self.settle(now);
    }

    pub fn command(&mut self, command: Command, now: Instant) {
        match command {
            Command::SetPower(on) => self.set_power(on, now),
            Command::StartSearch => self.search_asked = true,
            Command::StopSearch => self.search_asked = false,
            Command::StartAutomaticPairing => {
                if !self.automatic_asked {
                    self.attempts.clear();
                    self.passed_over.clear();
                }
                self.automatic_asked = true;
            }
            Command::StopAutomaticPairing => self.automatic_asked = false,
            Command::Pair(id) => self.pair(id, now),
            Command::Confirm(id) => {
                if let Some(pairing) = self.pairing.as_mut().filter(|pairing| pairing.id == id)
                    && let Some(asked) = pairing.question.take_if(|asked| asked.reply.is_some())
                {
                    asked.answer(true);
                }
            }
            Command::CancelPairing(id) => {
                if self.is_being_paired(&id) {
                    self.give_up(Failure::Cancelled, now);
                }
            }
            Command::Keep(id) => {
                if let Some(claim) = self.claims.get_mut(&id) {
                    claim.fate = Fate::Kept;
                }
            }
            Command::Release(id) => self.release(id, now),
            Command::Forget(id) => {
                self.forget(&id);
                self.release(id, now);
            }
        }
        self.settle(now);
    }

    fn set_power(&mut self, on: bool, now: Instant) {
        self.power = Some(on);
        if !on {
            self.give_up(Failure::Unavailable, now);
        }
    }

    fn pair(&mut self, id: DeviceId, now: Instant) {
        if let Some(pairing) = &mut self.pairing {
            if pairing.id == id && pairing.given_up.is_none() {
                pairing.automatic = false;
            } else {
                self.report(Event::PairingEnded {
                    device: id,
                    result: Err(Failure::Busy),
                });
            }
            return;
        }
        match self.found.iter().find(|device| device.id == id) {
            Some(device) => self.begin(id, device.kind, false, now),
            None => self.report(Event::PairingEnded {
                device: id,
                result: Err(Failure::NoAnswer),
            }),
        }
    }

    fn begin(&mut self, id: DeviceId, kind: Kind, automatic: bool, now: Instant) {
        self.serial += 1;
        info!(device = short(&id.0), ?kind, automatic, "pairing");
        self.report(Event::PairingStarted(id.clone()));
        if automatic && let Some(device) = self.device_path(&id) {
            let fate = Fate::Open;
            self.claims.insert(id.clone(), Claim { device, fate });
        } else {
            self.claims.remove(&id);
        }
        // Paired, but seen in pairing mode: it has lost its side of the pairing.
        if let Some(path) = self.device_path(&id)
            && self.device(&path).is_some_and(|device| device.paired)
        {
            self.effects.push(Effect::Remove {
                device: path,
                removal: Removal::Repair(self.serial),
            });
        }
        self.pairing = Some(Pairing {
            id,
            kind,
            serial: self.serial,
            automatic,
            phase: Phase::Finding {
                until: now + self.delays.rediscovery,
            },
            question: None,
            started: now,
            with_code: false,
            given_up: None,
        });
    }

    /// Ends the pairing under way with `failure`.
    fn give_up(&mut self, failure: Failure, now: Instant) {
        let Some(pairing) = self.pairing.as_mut().filter(|it| it.given_up.is_none()) else {
            return;
        };
        pairing.given_up = Some(failure);
        let phase = pairing.phase;
        if let Some(asked) = pairing.question.take() {
            asked.answer(false);
            self.report(Event::CodeWithdrawn);
        }
        match phase {
            Phase::Finding { .. } => self.conclude(Err(failure), now),
            Phase::Running => self.effects.push(Effect::CancelPairing),
        }
    }

    /// Gives up what automatic pairing did of a gamepad.
    fn release(&mut self, id: DeviceId, now: Instant) {
        if let Some(claim) = self.claims.get_mut(&id) {
            claim.fate = Fate::Forgotten;
            if self.is_being_paired(&id) {
                self.give_up(Failure::Cancelled, now);
            }
        }
        self.note_attempt(id, now + self.delays.release);
    }

    /// Removes every pairing of a device but the one of automatic pairing, which is released.
    fn forget(&mut self, id: &DeviceId) {
        let claim = self.claims.get(id).map(|claim| &claim.device);
        let failure = if claim.is_none() && self.is_being_paired(id) {
            Failure::Busy
        } else if let (Some(objects), true) = (&self.objects, self.adapter.is_some()) {
            let pairings = objects.paired().into_iter();
            self.effects.extend(
                pairings
                    .filter(|(path, of, ..)| of == id && Some(*path) != claim)
                    .map(|(device, ..)| Effect::Remove {
                        device: device.clone(),
                        removal: Removal::Forget(id.clone()),
                    }),
            );
            return;
        } else {
            Failure::Unavailable
        };
        self.report(Event::ForgetFailed {
            device: id.clone(),
            failure,
        });
    }

    pub fn search_started(&mut self, serial: u64, result: Result<(), Failure>, now: Instant) {
        if serial != self.search_serial {
            return;
        }
        match result {
            Ok(()) => {
                self.search = Search::On;
                if self.search_failure.take().is_some() {
                    self.report(Event::SearchRecovered);
                }
                self.failures
                    .retain(|path, _| Some(path) != self.adapter.as_ref());
            }
            Err(failure) => self.search_failed(SearchFailure { serial, failure }, now),
        }
        self.settle(now);
    }

    /// Goes on with an adapter that has not failed yet, or tells that there is none.
    fn search_failed(&mut self, failure: SearchFailure, now: Instant) {
        let (Some(objects), Some(adapter)) = (&self.objects, &self.adapter) else {
            return;
        };
        self.failures.insert(adapter.clone(), failure);
        let failures: Option<Vec<Failure>> = objects
            .adapters()
            .iter()
            .map(|(path, _)| Some(self.failures.get(*path)?.failure))
            .collect();
        let can_change = failures.is_none() && self.pairing.is_none();
        self.search = Search::Again(match can_change {
            true => now,
            false => now + self.delays.search,
        });
        let failure = failures.and_then(|failures| failures.first().copied());
        if let Some(failure) = failure.filter(|_| self.searching)
            && self.search_failure.replace(failure) != Some(failure)
        {
            warn!(%failure, "cannot search for devices");
            self.report(Event::SearchFailed(failure));
        }
    }

    pub fn search_stopped(&mut self, serial: u64, now: Instant) {
        if serial == self.search_serial {
            self.search = Search::Off;
            self.settle(now);
        }
    }

    pub fn switch_set(
        &mut self,
        adapter: OwnedObjectPath,
        switch: Switch,
        on: bool,
        result: Result<(), Failure>,
        now: Instant,
    ) {
        if let (Ok(()), Some(objects)) = (result, &mut self.objects) {
            objects.set_switch(&adapter, switch, on);
        }
        self.switching.remove(&(adapter.clone(), switch));
        if result.is_err() {
            let again = Switching::Again(now + self.delays.adapter);
            self.switching.insert((adapter, switch), again);
        }
        self.settle(now);
    }

    pub fn paired(&mut self, serial: u64, result: Result<(), Failure>, now: Instant) {
        if self
            .pairing
            .as_ref()
            .is_some_and(|pairing| pairing.serial == serial)
        {
            self.conclude(result, now);
            self.settle(now);
        }
    }

    fn conclude(&mut self, result: Result<(), Failure>, now: Instant) {
        let Some(pairing) = &self.pairing else {
            return;
        };
        let (id, automatic, given_up) = (pairing.id.clone(), pairing.automatic, pairing.given_up);
        if result.is_ok()
            && let Some(device) = self.device_path(&id)
        {
            if given_up.is_some() && !self.claims.contains_key(&id) {
                self.effects.push(Effect::Remove {
                    device,
                    removal: Removal::GivenUp,
                });
            } else if given_up.is_none()
                && let Some(objects) = &mut self.objects
            {
                objects.forget_sighting(&device);
            }
        }
        let result = given_up.map_or(result, Err);
        if automatic && result.is_err() {
            self.note_attempt(id, now + self.delays.attempt);
        } else if result.is_ok()
            && !automatic
            && let Some(claim) = self.claims.get_mut(&id)
        {
            // The player chose it while it was being paired automatically.
            claim.fate = Fate::Kept;
        }
        self.end_pairing(result);
    }

    pub fn removed(&mut self, removal: Removal, result: Result<(), Failure>, now: Instant) {
        match (removal, result) {
            (Removal::Forget(device), Err(failure)) => {
                self.report(Event::ForgetFailed { device, failure });
            }
            // Its object goes a little later, if all went well.
            (Removal::Unused(path), result) => {
                if result.is_ok() && self.fate(&path) == Some(Fate::Forgotten) {
                    self.claims.remove(&DeviceId::of(&path));
                }
                self.settle_again(path, now);
                self.settle(now);
            }
            (Removal::Repair(serial), Err(_)) => self.paired(serial, result, now),
            (Removal::GivenUp, Err(_)) | (_, Ok(())) => {}
        }
    }

    pub fn trusted(&mut self, device: &OwnedObjectPath, result: Result<(), Failure>, now: Instant) {
        if let (Ok(()), Some(objects)) = (result, &mut self.objects) {
            objects.set_trusted(device);
            info!(device = short(device), "gamepad kept");
            self.settlements.remove(device);
        } else {
            self.settle_again(device.clone(), now);
        }
        self.settle(now);
    }

    fn settle_again(&mut self, device: OwnedObjectPath, now: Instant) {
        let again = Settlement::Again(now + self.delays.settlement);
        self.settlements.insert(device, again);
    }

    pub fn agent(&mut self, call: AgentCall, now: Instant) {
        match call {
            AgentCall::Cancel => self.withdraw(),
            AgentCall::Ask {
                device,
                question,
                reply,
            } => self.ask(&device, question, reply, now),
        }
        self.settle(now);
    }

    fn ask(
        &mut self,
        path: &OwnedObjectPath,
        question: Question,
        reply: Sender<bool>,
        now: Instant,
    ) {
        let device = self
            .objects
            .as_ref()
            .and_then(|objects| objects.device(path));
        let pairing_here = self.adapter.as_ref().is_some_and(|adapter| {
            self.pairing.as_ref().is_some_and(|pairing| {
                pairing.phase == Phase::Running && pairing.id.path(adapter).as_ref() == Some(path)
            })
        });
        let (Some(device), Some(pairing), true) = (device, &mut self.pairing, pairing_here) else {
            let trusted = question == Question::Service
                && device.is_some_and(|device| {
                    let fate = self.fate(path);
                    fate.map_or(device.trusted, |fate| fate != Fate::Forgotten)
                });
            info!(
                device = short(path),
                trusted, "a device that is not being paired asks"
            );
            answer(&reply, trusted);
            return;
        };
        let (code, reply) = match question {
            Question::Service => {
                return answer(
                    &reply,
                    device.trusted || self.claims.contains_key(&pairing.id),
                );
            }
            Question::PinCode | Question::Pairing => return answer(&reply, true),
            // A question never stands between a player and a controller.
            Question::Confirm(_) if pairing.kind == Kind::Gamepad => return answer(&reply, true),
            // It has nothing to type a code with.
            Question::Show(_) if pairing.kind == Kind::Gamepad => {
                answer(&reply, false);
                return self.give_up(Failure::Refused, now);
            }
            Question::Confirm(passkey) => (digits(passkey), Some(reply)),
            Question::Show(code) => {
                answer(&reply, true);
                (clean(&code), None)
            }
        };
        let code = Code::new(code);
        // BlueZ shows the same code again at each key typed.
        if reply.is_none()
            && pairing
                .question
                .as_ref()
                .is_some_and(|asked| asked.code == code)
        {
            return;
        }
        let device = device.describe(&pairing.id, pairing.kind);
        let event = match reply {
            Some(_) => Event::Confirm {
                device,
                code: code.clone(),
            },
            None => Event::ShowCode {
                device,
                code: code.clone(),
            },
        };
        pairing.question = Some(Asked { code, reply });
        pairing.with_code = true;
        self.report(event);
    }

    /// The code last reported is of no more use.
    fn withdraw(&mut self) {
        if let Some(pairing) = &mut self.pairing
            && pairing.question.take().is_some()
        {
            self.report(Event::CodeWithdrawn);
        }
    }

    fn end_pairing(&mut self, result: Result<(), Failure>) {
        self.withdraw();
        let Some(pairing) = self.pairing.take() else {
            return;
        };
        info!(device = short(&pairing.id.0), ?result, "pairing ended");
        if result.is_err() {
            let fate = self.fate_of(&pairing.id);
            if fate == Some(Fate::Open) {
                self.claims.remove(&pairing.id);
            }
            if fate != Some(Fate::Kept) {
                self.failed.insert(pairing.id.clone());
            }
        } else {
            self.failed.remove(&pairing.id);
        }
        self.report_devices();
        self.report(Event::PairingEnded {
            device: pairing.id,
            result,
        });
    }

    fn note_attempt(&mut self, id: DeviceId, again: Instant) {
        let count = self.attempts.get(&id).map_or(0, |attempts| attempts.count) + 1;
        self.attempts.insert(id, Attempts { count, again });
    }

    fn report(&mut self, event: Event) {
        self.effects.push(Effect::Report(event));
    }

    fn device(&self, path: &OwnedObjectPath) -> Option<&DeviceObject> {
        self.objects.as_ref()?.device(path)
    }

    /// What becomes of the gamepad that automatic pairing pairs or paired last under `id`.
    fn fate_of(&self, id: &DeviceId) -> Option<Fate> {
        self.claims.get(id).map(|claim| claim.fate)
    }

    /// What becomes of the gamepad at `device`, if automatic pairing paired it.
    fn fate(&self, device: &OwnedObjectPath) -> Option<Fate> {
        self.claims
            .get(&DeviceId::of(device))
            .filter(|claim| claim.device == *device)
            .map(|claim| claim.fate)
    }

    fn device_path(&self, id: &DeviceId) -> Option<OwnedObjectPath> {
        id.path(self.adapter.as_ref()?)
    }

    /// Whether `at` has come; if not, the state is to be woken then.
    fn due(&mut self, at: Instant, now: Instant) -> bool {
        if at <= now {
            return true;
        }
        self.wake = Some(self.wake.map_or(at, |wake| wake.min(at)));
        false
    }

    /// Brings everything in line with what is asked and what BlueZ says.
    fn settle(&mut self, now: Instant) {
        self.wake = None;
        self.follow_adapter(now);
        self.follow_wishes(now);
        self.advance_pairing(now);
        self.pair_automatically(now);
        self.follow_wishes(now);
        self.advance_search(now);
        self.follow_switches(now);
        self.follow_claims(now);
        self.report_devices();
    }

    /// The adapter to use. The one in use stays until its search fails or ends; then the one
    /// whose last failure is the oldest comes, those without a failure first, and those that
    /// are on before the others.
    fn choose_adapter(&self, now: Instant) -> Option<OwnedObjectPath> {
        let objects = self.objects.as_ref()?;
        let busy = self.pairing.is_some()
            || match self.search {
                Search::Off => false,
                Search::Again(at) => at > now,
                Search::Starting | Search::On | Search::Stopping => true,
            };
        let current = self
            .adapter
            .as_ref()
            .filter(|path| objects.adapter(path).is_some());
        if let Some(current) = current.filter(|_| busy) {
            return Some(current.clone());
        }
        objects
            .adapters()
            .into_iter()
            .min_by_key(|(path, adapter)| {
                let failed = self.failures.get(*path).map(|failure| failure.serial);
                (failed, !adapter.powered)
            })
            .map(|(path, _)| path.clone())
    }

    /// Starts anew when the adapter in use changes.
    fn follow_adapter(&mut self, now: Instant) {
        let objects = self.objects.as_ref();
        let adapters = objects.map(Objects::adapters).unwrap_or_default();
        let reported = if adapters.is_empty() {
            Adapter::Absent
        } else if adapters.iter().any(|(_, adapter)| adapter.powered) {
            Adapter::On
        } else {
            Adapter::Off
        };
        let is_there =
            |path: &OwnedObjectPath| objects.is_some_and(|it| it.adapter(path).is_some());
        self.failures.retain(|path, _| is_there(path));
        self.switching.retain(|(path, _), _| is_there(path));
        let path = self.choose_adapter(now);
        if path != self.adapter {
            // Once none can search, they take turns.
            if self.search_failure.is_none() {
                info!(
                    adapter = path.as_ref().map(|path| path.as_str()),
                    "Bluetooth adapter"
                );
            }
            if self.pairing.is_some() {
                self.effects.push(Effect::CancelPairing);
                self.end_pairing(Err(Failure::Unavailable));
            }
            self.adapter = path;
            // The search under way there ends with another serial.
            self.search_serial += 1;
            self.search = Search::Off;
            self.end_lists();
            self.searching = false;
        }
        if self.reported.adapter != Some(reported) {
            self.reported.adapter = Some(reported);
            self.report(Event::Adapter(reported));
        }
    }

    /// Starts and ends the list of the devices found with the wish for a search.
    fn follow_wishes(&mut self, now: Instant) {
        let finding = self
            .pairing
            .as_ref()
            .is_some_and(|pairing| matches!(pairing.phase, Phase::Finding { .. }));
        let wanted = self.adapter.is_some()
            && self.power != Some(false)
            && (self.search_asked || self.automatic_asked || finding);
        if !wanted && self.search_failure.take().is_some() {
            self.report(Event::SearchRecovered);
        }
        if wanted == self.searching {
            return;
        }
        self.searching = wanted;
        self.end_lists();
        if let Some(objects) = &mut self.objects {
            objects.forget_sightings(now);
        }
    }

    /// Drops what belongs to one search.
    fn end_lists(&mut self) {
        self.found.clear();
        self.failed.clear();
    }

    /// Turns the adapters on or off, and lets the one in use take part in new pairings during a
    /// search or a pairing only: BlueZ makes every adapter pairable by itself when an agent
    /// registers.
    fn follow_switches(&mut self, now: Instant) {
        let pairs = self.searching || self.pairing.is_some();
        let wanted = |path: &OwnedObjectPath, adapter: &AdapterObject| {
            let power = self.power.filter(|_| !adapter.blocked);
            let pairable = pairs && self.adapter.as_ref() == Some(path);
            [
                (
                    Switch::Power,
                    adapter.powered,
                    power.unwrap_or(adapter.powered),
                ),
                (Switch::Pairable, adapter.pairable, pairable),
            ]
        };
        let adapters = self.objects.as_ref().map(Objects::adapters);
        let changes: Vec<_> = adapters
            .unwrap_or_default()
            .into_iter()
            .flat_map(|(path, adapter)| {
                let changes = wanted(path, adapter).into_iter();
                changes
                    .filter(|(_, is, on)| is != on)
                    .map(|(switch, _, on)| (path.clone(), switch, on))
            })
            .collect();
        for (adapter, switch, on) in changes {
            let key = (adapter.clone(), switch);
            match self.switching.get(&key).copied() {
                Some(Switching::Asked) => continue,
                Some(Switching::Again(at)) if !self.due(at, now) => continue,
                Some(Switching::Again(_)) | None => {}
            }
            self.switching.insert(key, Switching::Asked);
            self.effects.push(Effect::Set {
                adapter,
                switch,
                on,
            });
        }
    }

    /// Has BlueZ trust the gamepads kept, and remove those paired for nobody: forgotten, or left
    /// by a client that ended before it was told. An adapter that is off is left so meanwhile.
    fn follow_claims(&mut self, now: Instant) {
        let Some(objects) = &self.objects else {
            return;
        };
        self.settlements
            .retain(|path, _| objects.device(path).is_some());
        let pairing = self.pairing.as_ref().map(|pairing| &pairing.id);
        self.claims.retain(|id, claim| {
            let is_paired = || objects.device(&claim.device).is_some_and(|it| it.paired);
            claim.fate != Fate::Forgotten
                || pairing == Some(id)
                || is_paired()
                || !objects.is_on(&claim.device)
        });
        let mut unsettled = Vec::new();
        for (path, id, kind, device) in objects.paired() {
            if kind != Kind::Gamepad {
                continue;
            }
            let being_paired = self.is_being_paired(&id);
            let fate = self.fate(path);
            let keep = match fate {
                Some(Fate::Open) => continue,
                Some(Fate::Kept) => true,
                Some(Fate::Forgotten) => false,
                None if being_paired => continue,
                None => device.trusted,
            };
            if keep && device.trusted {
                // Its claim still guards the pairing that BlueZ has not ended.
                if fate.is_some() && !being_paired {
                    self.claims.remove(&id);
                }
            } else if (keep || !being_paired) && objects.is_on(path) {
                unsettled.push((path.clone(), keep));
            }
        }
        for (device, keep) in unsettled {
            match self.settlements.get(&device).copied() {
                Some(Settlement::Asked) => continue,
                Some(Settlement::Again(at)) if !self.due(at, now) => continue,
                Some(Settlement::Again(_)) | None => {}
            }
            self.settlements.insert(device.clone(), Settlement::Asked);
            self.effects.push(if keep {
                Effect::Trust { device }
            } else {
                Effect::Remove {
                    removal: Removal::Unused(device.clone()),
                    device,
                }
            });
        }
    }

    /// Pairs a device as soon as BlueZ knows it unpaired, and gives up a pairing that takes
    /// too long.
    fn advance_pairing(&mut self, now: Instant) {
        let Some(pairing) = self.pairing.as_ref().filter(|it| it.given_up.is_none()) else {
            return;
        };
        let limit = match pairing.with_code {
            true => self.delays.code,
            false => self.delays.pairing,
        };
        let (id, phase, limit) = (pairing.id.clone(), pairing.phase, pairing.started + limit);
        let until = match phase {
            Phase::Finding { until } => until,
            Phase::Running => {
                let device = self.device_path(&id).and_then(|path| self.device(&path));
                let is_used = self.fate_of(&id) == Some(Fate::Kept)
                    && device.is_some_and(|device| device.connected);
                let failure = match device.is_some_and(|device| device.paired) {
                    true => Failure::NotConnected,
                    false => Failure::NoAnswer,
                };
                if !is_used && self.due(limit, now) {
                    self.give_up(failure, now);
                }
                return;
            }
        };
        let device = self
            .device_path(&id)
            .filter(|path| self.device(path).is_some_and(|device| !device.paired));
        if let (Some(device), Some(pairing)) = (device, &mut self.pairing) {
            pairing.phase = Phase::Running;
            self.effects.push(Effect::Pair {
                serial: pairing.serial,
                device,
                trust: !pairing.automatic,
            });
            self.due(limit, now);
        } else if self.due(until, now) {
            self.conclude(Err(Failure::NoAnswer), now);
        }
    }

    /// Picks a gamepad in pairing mode: of those whose turn it is, the one with the strongest
    /// signal, the nearest as a rule.
    fn pair_automatically(&mut self, now: Instant) {
        if !self.automatic_asked || self.pairing.is_some() || self.search != Search::On {
            return;
        }
        let mut ready = self.candidates();
        ready.retain(|candidate| self.due(candidate.ready, now));
        let first = ready.iter().map(Candidate::priority).max();
        let next = || ready.iter().filter(|it| Some(it.priority()) == first);
        // Those that are found together are compared.
        let Some(first) = next().map(|candidate| candidate.seen).min() else {
            return;
        };
        let compared = self.compared_at.is_some_and(|at| first <= at);
        if !compared && !self.due(first + self.delays.gather, now) {
            return;
        }
        self.compared_at = Some(now);
        let nearest = next()
            .max_by_key(|candidate| (candidate.rssi, Reverse(candidate.seen)))
            .map(|candidate| candidate.id.clone());
        for candidate in &ready {
            if Some(&candidate.id) == nearest.as_ref() {
                self.passed_over.remove(&candidate.id);
            } else {
                *self.passed_over.entry(candidate.id.clone()).or_default() += 1;
            }
        }
        if let Some(id) = nearest {
            self.begin(id, Kind::Gamepad, true, now);
            self.advance_pairing(now);
        }
    }

    fn candidates(&self) -> Vec<Candidate> {
        let (Some(objects), Some(adapter)) = (&self.objects, &self.adapter) else {
            return Vec::new();
        };
        objects
            .devices(adapter)
            .filter(|(_, kind, device)| {
                *kind == Kind::Gamepad
                    && device.name().is_some()
                    && device.in_pairing_mode()
                    && !(device.paired && device.connected)
                    && (!device.paired || device.pairing_mode_for >= self.delays.repair)
            })
            .filter_map(|(id, _, device)| {
                let seen = device.seen?;
                let attempts = self.attempts.get(&id);
                Some(Candidate {
                    attempts: attempts.map_or(0, |attempts| attempts.count),
                    ready: attempts.map_or(seen, |attempts| attempts.again.max(seen)),
                    passed_over: self.passed_over.get(&id).copied().unwrap_or_default(),
                    seen,
                    rssi: device.rssi,
                    id,
                })
            })
            .collect()
    }

    fn advance_search(&mut self, now: Instant) {
        let Some(adapter) = self.adapter.clone() else {
            return;
        };
        let search = self.search;
        match search {
            Search::Again(_) if !self.searching => self.search = Search::Off,
            Search::Again(at) if !self.due(at, now) => {}
            Search::Off | Search::Again(_) if self.searching => {
                self.search_serial += 1;
                self.search = Search::Starting;
                self.effects.push(Effect::StartSearch {
                    serial: self.search_serial,
                    adapter,
                });
            }
            Search::On if !self.searching => {
                self.search_serial += 1;
                self.search = Search::Stopping;
                self.effects.push(Effect::StopSearch {
                    serial: self.search_serial,
                    adapter,
                });
            }
            _ => {}
        }
    }

    /// Reports the lists that changed.
    fn report_devices(&mut self) {
        self.follow_found();
        let found = self.found.clone();
        let paired = self.list_paired();
        if self.reported.paired != paired {
            self.reported.paired.clone_from(&paired);
            self.report(Event::Paired(paired));
        }
        if self.reported.found != found {
            self.reported.found.clone_from(&found);
            self.report(Event::Found(found));
        }
    }

    fn is_being_paired(&self, id: &DeviceId) -> bool {
        self.pairing
            .as_ref()
            .is_some_and(|pairing| pairing.id == *id)
    }

    fn list_paired(&self) -> Vec<Device> {
        let Some(objects) = &self.objects else {
            return Vec::new();
        };
        let mut paired = BTreeMap::<DeviceId, Device>::new();
        for (path, id, kind, device) in objects.paired() {
            // A failed pairing is undone, which BlueZ may announce late.
            let unfinished = self.device_path(&id).as_ref() == Some(path)
                && (self.is_being_paired(&id) || !device.connected && self.failed.contains(&id));
            let better = |known: &Device| device.connected && !known.connected;
            if !unfinished && paired.get(&id).is_none_or(better) {
                paired.insert(id.clone(), device.describe(&id, kind));
            }
        }
        let mut paired: Vec<Device> = paired.into_values().collect();
        paired.sort_by_cached_key(|device| (device.name.to_lowercase(), device.id.clone()));
        paired
    }

    /// Keeps the devices found in their place, and appends the new ones.
    fn follow_found(&mut self) {
        if !self.searching {
            return;
        }
        let mut found = std::mem::take(&mut self.found);
        found.retain_mut(|entry| {
            let path = self.device_path(&entry.id);
            let device = path.and_then(|path| self.device(&path));
            if let Some(device) = device {
                entry.connected = device.connected;
                if let Some(name) = device.name() {
                    name.clone_into(&mut entry.name);
                }
            }
            let failed = self.failed.contains(&entry.id)
                && !device.is_some_and(|device| device.paired && device.connected);
            failed || self.is_being_paired(&entry.id) || device.is_some_and(can_be_paired)
        });
        if let (Some(objects), Some(adapter)) = (&self.objects, &self.adapter) {
            let mut new: Vec<_> = objects
                .devices(adapter)
                .filter(|(id, _, device)| {
                    device.name().is_some()
                        && can_be_paired(device)
                        && !found.iter().any(|entry| entry.id == *id)
                })
                .filter_map(|(id, kind, device)| Some((device.seen?, device.describe(&id, kind))))
                .collect();
            new.sort_by_key(|(seen, _)| *seen);
            found.extend(new.into_iter().map(|(_, device)| device));
        }
        self.found = found;
    }
}

impl Asked {
    fn answer(self, accept: bool) {
        if let Some(reply) = self.reply {
            answer(&reply, accept);
        }
    }
}

/// BlueZ may have stopped waiting.
fn answer(reply: &Sender<bool>, accept: bool) {
    let _ = reply.try_send(accept);
}

/// Unpaired, or paired but back in pairing mode.
fn can_be_paired(device: &DeviceObject) -> bool {
    !device.paired || !device.connected && device.in_pairing_mode()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use zbus::names::OwnedInterfaceName;
    use zbus::{Message, OwnedVariant, Variant};

    use super::super::DELAYS;
    use super::super::objects::{ADAPTER, DEVICE};
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;
    type Properties<'a> = &'a [(&'a str, Variant<'a>)];

    const PAD: &str = "dev_AA_00_00_00_00_01";
    const OTHER_PAD: &str = "dev_AA_00_00_00_00_02";

    /// BlueZ's listing of objects, each with its path, interface and properties.
    fn listing(objects: &[(&str, &str, Properties<'_>)]) -> Outcome<ManagedObjects> {
        let mut listing = ManagedObjects::new();
        for (path, interface, properties) in objects {
            let mut values = HashMap::new();
            for (name, value) in *properties {
                values.insert(
                    (*name).to_owned(),
                    OwnedVariant::try_from(value.try_clone()?)?,
                );
            }
            listing
                .entry(OwnedObjectPath::try_from(*path)?)
                .or_default()
                .insert(OwnedInterfaceName::try_from(*interface)?, values);
        }
        Ok(listing)
    }

    type Outcome<T> = Result<T, Box<dyn std::error::Error>>;

    /// A low energy gamepad in range, with its advertising flags.
    fn pad(paired: bool, flags: u8) -> [(&'static str, Variant<'static>); 5] {
        [
            ("Alias", Variant::from("Pad")),
            ("Icon", Variant::from("input-gaming")),
            ("Paired", Variant::from(paired)),
            ("RSSI", Variant::from(-50_i16)),
            ("AdvertisingFlags", Variant::from(vec![flags])),
        ]
    }

    /// The state once automatic pairing searches with `pad` in range.
    fn searching(pad: Properties<'_>, now: Instant) -> Outcome<State> {
        let device = format!("/org/bluez/hci0/{PAD}");
        let on = [("Powered", Variant::from(true))];
        let mut state = State::new(DELAYS);
        state.command(Command::StartAutomaticPairing, now);
        state.attach(
            listing(&[("/org/bluez/hci0", ADAPTER, &on), (&device, DEVICE, pad)])?,
            now,
        );
        state.take_effects();
        let adapter = OwnedObjectPath::try_from("/org/bluez/hci0")?;
        state.switch_set(adapter.clone(), Switch::Pairable, true, Ok(()), now);
        state.search_started(state.search_serial, Ok(()), now);
        Ok(state)
    }

    /// Those whose pairing starts.
    fn started(effects: &[Effect]) -> Vec<&str> {
        effects
            .iter()
            .filter_map(|effect| match effect {
                Effect::Report(Event::PairingStarted(id)) => Some(id.0.as_str()),
                _ => None,
            })
            .collect()
    }

    /// BlueZ finds another gamepad, with this signal.
    fn find(state: &mut State, device: &str, rssi: i16, now: Instant) -> TestResult {
        let path = OwnedObjectPath::try_from(format!("/org/bluez/hci0/{device}"))?;
        let mut pad = pad(false, 0b10);
        pad[3].1 = rssi.into();
        let mut interfaces = listing(&[(path.as_str(), DEVICE, &pad)])?;
        let interfaces = interfaces.remove(&path).ok_or("no device")?;
        let signal = Message::signal("/", "org.freedesktop.DBus.ObjectManager", "InterfacesAdded")
            .sender(":1.1")
            .build(&(path, interfaces))?;
        state.signal(Signal::read(&signal).ok_or("no signal")?, now);
        Ok(())
    }

    fn drop_device(state: &mut State, device: &str, now: Instant) -> TestResult {
        let path = OwnedObjectPath::try_from(format!("/org/bluez/hci0/{device}"))?;
        let signal = Message::signal(
            "/",
            "org.freedesktop.DBus.ObjectManager",
            "InterfacesRemoved",
        )
        .sender(":1.1")
        .build(&(path, vec![DEVICE]))?;
        state.signal(Signal::read(&signal).ok_or("no signal")?, now);
        Ok(())
    }

    #[test]
    fn automatic_pairing_leaves_a_gamepad_that_is_not_in_pairing_mode() -> TestResult {
        let now = Instant::now();
        for (flags, expected) in [(0b10, vec![PAD]), (0b100, vec![])] {
            let mut state = searching(&pad(false, flags), now)?;
            state.tick(now + DELAYS.gather);
            assert_eq!(started(&state.take_effects()), expected);
        }
        Ok(())
    }

    #[test]
    fn the_nearest_of_the_gamepads_found_together_is_paired_first() -> TestResult {
        for (rssi, first, second) in [(-40, OTHER_PAD, PAD), (-60, PAD, OTHER_PAD)] {
            let now = Instant::now();
            let mut state = searching(&pad(false, 0b10), now)?;
            let later = now + DELAYS.gather - Duration::from_millis(1);
            find(&mut state, OTHER_PAD, rssi, later)?;
            assert_eq!(started(&state.take_effects()), [""; 0]);
            assert_eq!(state.wake(), Some(now + DELAYS.gather));
            let now = now + DELAYS.gather;
            state.tick(now);
            assert_eq!(started(&state.take_effects()), [first]);
            // The other one follows at once, although the first waits for its press.
            state.paired(state.serial, Ok(()), now);
            assert_eq!(started(&state.take_effects()), [second]);
        }
        Ok(())
    }

    /// The gamepads whose removal is asked, as of no use to anybody.
    fn unused(state: &mut State) -> Vec<Removal> {
        let effects = state.take_effects();
        effects
            .into_iter()
            .filter_map(|effect| match effect {
                Effect::Remove { removal, .. } => Some(removal),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_pairing_left_unused_is_removed_until_that_succeeds() -> TestResult {
        let now = Instant::now();
        let path = OwnedObjectPath::try_from(format!("/org/bluez/hci0/{PAD}"))?;
        let removal = Removal::Unused(path);
        let left = || listed(&pad(true, 0b10));
        let mut state = State::new(DELAYS);
        state.attach(left()?, now);
        assert_eq!(unused(&mut state), std::slice::from_ref(&removal));
        state.tick(now);
        assert_eq!(unused(&mut state), []);

        state.removed(removal.clone(), Err(Failure::Other), now);
        assert_eq!(unused(&mut state), []);
        let now = now + DELAYS.settlement;
        assert_eq!(state.wake(), Some(now));
        state.tick(now);
        assert_eq!(unused(&mut state), std::slice::from_ref(&removal));

        // What was asked of a BlueZ that went is asked of the next one.
        state.detach(now);
        state.attach(left()?, now);
        assert_eq!(unused(&mut state), [removal]);
        Ok(())
    }

    /// What BlueZ lists with this gamepad connected.
    fn listed(pad: Properties<'_>) -> Outcome<ManagedObjects> {
        let pad = [pad, &[("Connected", Variant::from(true))]].concat();
        let on = [("Powered", Variant::from(true))];
        let device = format!("/org/bluez/hci0/{PAD}");
        listing(&[("/org/bluez/hci0", ADAPTER, &on), (&device, DEVICE, &pad)])
    }

    /// The state once BlueZ has paired a gamepad that it is still connecting.
    fn connecting(now: Instant) -> Outcome<State> {
        let mut state = searching(&pad(false, 0b10), now)?;
        let now = now + DELAYS.gather;
        state.tick(now);
        state.objects = Some(Objects::new(listed(&pad(true, 0b10))?, DELAYS.repair));
        state.tick(now);
        state.take_effects();
        Ok(state)
    }

    #[test]
    fn a_gamepad_kept_while_it_is_being_paired_stays_whatever_comes_next() -> TestResult {
        let device = OwnedObjectPath::try_from(format!("/org/bluez/hci0/{PAD}"))?;
        let trust = Effect::Trust {
            device: device.clone(),
        };
        for trusted in [false, true] {
            let mut now = Instant::now();
            let mut state = connecting(now)?;
            state.command(Command::Keep(DeviceId(PAD.to_owned())), now);
            assert!(state.take_effects().contains(&trust));
            let result = trusted.then_some(()).ok_or(Failure::Other);
            state.trusted(&device, result, now);
            now += DELAYS.pairing * 2;
            state.tick(now);
            state.paired(state.serial, Err(Failure::NotConnected), now);
            let effects = state.take_effects();
            assert_eq!(effects.contains(&trust), !trusted, "it is asked again");
            for effect in effects {
                assert!(!matches!(
                    effect,
                    Effect::CancelPairing | Effect::Remove { .. }
                ));
            }
        }
        Ok(())
    }

    #[test]
    fn a_gamepad_chosen_while_it_is_paired_automatically_is_paired_as_chosen() -> TestResult {
        let device = OwnedObjectPath::try_from(format!("/org/bluez/hci0/{PAD}"))?;
        let now = Instant::now();
        for result in [Ok(()), Err(Failure::NotConnected)] {
            let mut state = connecting(now)?;
            state.command(Command::Pair(DeviceId(PAD.to_owned())), now);
            state.paired(state.serial, result, now);
            let expected = match result {
                Ok(()) => Effect::Trust {
                    device: device.clone(),
                },
                Err(_) => Effect::Remove {
                    device: device.clone(),
                    removal: Removal::Unused(device.clone()),
                },
            };
            assert!(state.take_effects().contains(&expected), "{result:?}");
        }
        Ok(())
    }

    #[test]
    fn a_gamepad_forgotten_while_it_is_paired_is_removed_though_trusted() -> TestResult {
        let now = Instant::now();
        let device = OwnedObjectPath::try_from(format!("/org/bluez/hci0/{PAD}"))?;
        let mut state = connecting(now)?;
        state.command(Command::Keep(DeviceId(PAD.to_owned())), now);
        state.trusted(&device, Ok(()), now);
        state.command(Command::Release(DeviceId(PAD.to_owned())), now);
        assert!(state.take_effects().contains(&Effect::CancelPairing));
        state.paired(state.serial, Err(Failure::Cancelled), now);
        assert_eq!(unused(&mut state), [Removal::Unused(device)]);
        Ok(())
    }

    /// The gamepad is paired with hci1, and trusted by hci0 since long ago.
    #[test]
    fn a_pairing_of_another_adapter_is_left_alone() -> TestResult {
        let now = Instant::now();
        let on = [("Powered", Variant::from(true))];
        let old = [pad(true, 0b10).as_slice(), &[("Trusted", true.into())]].concat();
        let new = pad(true, 0b10);
        let device = |adapter: &str| format!("/org/bluez/{adapter}/{PAD}");
        let both = || {
            listing(&[
                ("/org/bluez/hci0", ADAPTER, &on),
                ("/org/bluez/hci1", ADAPTER, &on),
                (&device("hci0"), DEVICE, &old),
                (&device("hci1"), DEVICE, &new),
            ])
        };
        let path = OwnedObjectPath::try_from(device("hci1"))?;
        let trust = Effect::Trust {
            device: path.clone(),
        };
        let remove = Effect::Remove {
            device: path.clone(),
            removal: Removal::Unused(path.clone()),
        };
        for (fate, expected) in [(Fate::Kept, trust), (Fate::Forgotten, remove)] {
            let mut state = State::new(DELAYS);
            let claim = Claim {
                device: path.clone(),
                fate,
            };
            state.claims.insert(DeviceId(PAD.to_owned()), claim);
            state.attach(both()?, now);
            let effects = state.take_effects().into_iter();
            let settling: Vec<_> = effects
                .filter(|effect| matches!(effect, Effect::Trust { .. } | Effect::Remove { .. }))
                .collect();
            assert_eq!(settling, [expected]);
        }
        Ok(())
    }

    /// It is paired with both adapters, and was found by hci1 without another controller.
    #[test]
    fn a_gamepad_the_player_forgets_goes_from_every_adapter() -> TestResult {
        let now = Instant::now();
        let on = [("Powered", Variant::from(true))];
        let trusted = [pad(true, 0b10).as_slice(), &[("Trusted", true.into())]].concat();
        let device = |adapter: &str| format!("/org/bluez/{adapter}/{PAD}");
        let claimed = OwnedObjectPath::try_from(device("hci1"))?;
        let other = OwnedObjectPath::try_from(device("hci0"))?;
        let mut state = State::new(DELAYS);
        let claim = Claim {
            device: claimed.clone(),
            fate: Fate::Kept,
        };
        let id = DeviceId(PAD.to_owned());
        state.claims.insert(id.clone(), claim);
        state.attach(
            listing(&[
                ("/org/bluez/hci0", ADAPTER, &on),
                ("/org/bluez/hci1", ADAPTER, &on),
                (other.as_str(), DEVICE, &trusted),
                (claimed.as_str(), DEVICE, &pad(true, 0b10)),
            ])?,
            now,
        );
        state.trusted(&claimed, Err(Failure::Other), now);
        state.take_effects();
        state.command(Command::Forget(id.clone()), now);
        let effects = state.take_effects();
        assert!(effects.contains(&Effect::Remove {
            device: other,
            removal: Removal::Forget(id),
        }));
        state.tick(now + DELAYS.settlement);
        assert_eq!(unused(&mut state), [Removal::Unused(claimed)]);
        Ok(())
    }

    #[test]
    fn a_gamepad_is_removed_once_its_adapter_is_on() -> TestResult {
        let now = Instant::now();
        let off = [("Powered", Variant::from(false))];
        let device = format!("/org/bluez/hci0/{PAD}");
        let pad = pad(true, 0b10);
        let mut state = State::new(DELAYS);
        state.attach(
            listing(&[("/org/bluez/hci0", ADAPTER, &off), (&device, DEVICE, &pad)])?,
            now,
        );
        assert_eq!(unused(&mut state), []);
        let adapter = OwnedObjectPath::try_from("/org/bluez/hci0")?;
        state.signal(change(&adapter, ADAPTER, ("Powered", true.into()))?, now);
        assert_eq!(unused(&mut state).len(), 1);
        Ok(())
    }

    #[test]
    fn a_pairing_cut_short_by_the_end_of_bluez_is_removed() -> TestResult {
        let now = Instant::now();
        let mut state = connecting(now)?;
        state.detach(now);
        state.attach(listed(&pad(true, 0b10))?, now);
        assert_eq!(unused(&mut state).len(), 1);
        Ok(())
    }

    #[test]
    fn a_gamepad_forgotten_just_as_it_was_trusted_is_removed() -> TestResult {
        let now = Instant::now();
        let device = OwnedObjectPath::try_from(format!("/org/bluez/hci0/{PAD}"))?;
        let mut state = connecting(now)?;
        state.paired(state.serial, Ok(()), now);
        state.command(Command::Keep(DeviceId(PAD.to_owned())), now);
        state.command(Command::Release(DeviceId(PAD.to_owned())), now);
        state.trusted(&device, Ok(()), now);
        assert_eq!(unused(&mut state), [Removal::Unused(device)]);
        Ok(())
    }

    #[test]
    fn a_gamepad_forgotten_waits_behind_the_others() -> TestResult {
        let mut now = Instant::now();
        let mut state = searching(&pad(false, 0b10), now)?;
        now += DELAYS.gather;
        state.tick(now);
        state.paired(state.serial, Ok(()), now);
        state.command(Command::Release(DeviceId(PAD.to_owned())), now);
        find(&mut state, PAD, -30, now)?;
        state.take_effects();
        assert_eq!(state.wake(), Some(now + DELAYS.release));

        now += DELAYS.release;
        find(&mut state, OTHER_PAD, -80, now)?;
        now += DELAYS.gather;
        state.tick(now);
        assert_eq!(started(&state.take_effects()), [OTHER_PAD]);
        state.paired(state.serial, Err(Failure::Refused), now);
        assert_eq!(started(&state.take_effects()), [PAD]);
        Ok(())
    }

    #[test]
    fn a_pairing_has_a_limit_which_a_code_extends() -> TestResult {
        for (icon, question, limit) in [
            ("input-keyboard", None, DELAYS.pairing),
            ("audio-headset", None, DELAYS.pairing),
            (
                "input-keyboard",
                Some(Question::Show("1".into())),
                DELAYS.code,
            ),
            ("input-gaming", Some(Question::Confirm(1)), DELAYS.pairing),
            (
                "input-gaming",
                Some(Question::Show("1".into())),
                Duration::ZERO,
            ),
        ] {
            let now = Instant::now();
            let mut device = pad(false, 0b10);
            device[1].1 = icon.into();
            let mut state = searching(&device, now)?;
            state.command(Command::Pair(DeviceId(PAD.to_owned())), now);
            if let Some(question) = question {
                let call = AgentCall::Ask {
                    device: OwnedObjectPath::try_from(format!("/org/bluez/hci0/{PAD}"))?,
                    question,
                    reply: async_channel::bounded(1).0,
                };
                state.agent(call, now);
            }
            if !limit.is_zero() {
                state.tick(now + limit - Duration::from_millis(1));
                assert!(!state.take_effects().contains(&Effect::CancelPairing));
                state.tick(now + limit);
            }
            assert!(state.take_effects().contains(&Effect::CancelPairing));
        }
        Ok(())
    }

    #[test]
    fn a_pairing_that_succeeds_as_it_is_cancelled_is_undone() -> TestResult {
        let now = Instant::now();
        let id = DeviceId(PAD.to_owned());
        let mut state = searching(&pad(false, 0b10), now)?;
        state.command(Command::Pair(id.clone()), now);
        state.command(Command::CancelPairing(id.clone()), now);
        state.take_effects();
        state.paired(state.serial, Ok(()), now);
        let effects = state.take_effects();
        assert!(effects.iter().any(|effect| matches!(
            effect,
            Effect::Remove {
                removal: Removal::GivenUp,
                ..
            }
        )));
        assert!(effects.contains(&Effect::Report(Event::PairingEnded {
            device: id,
            result: Err(Failure::Cancelled),
        })));
        Ok(())
    }

    #[test]
    fn a_refused_change_of_the_adapter_is_asked_again_later() -> TestResult {
        let now = Instant::now();
        let adapter = OwnedObjectPath::try_from("/org/bluez/hci0")?;
        let on = [("Pairable", Variant::from(true))];
        let mut state = State::new(DELAYS);
        state.attach(listing(&[(adapter.as_str(), ADAPTER, &on)])?, now);
        let off = Effect::Set {
            adapter: adapter.clone(),
            switch: Switch::Pairable,
            on: false,
        };
        assert!(state.take_effects().contains(&off));
        state.switch_set(
            adapter.clone(),
            Switch::Pairable,
            false,
            Err(Failure::Other),
            now,
        );
        assert!(!state.take_effects().contains(&off));
        assert_eq!(state.wake(), Some(now + DELAYS.adapter));
        state.tick(now + DELAYS.adapter);
        assert!(state.take_effects().contains(&off));
        state.switch_set(adapter, Switch::Pairable, false, Ok(()), now);
        assert!(!state.take_effects().contains(&off));
        Ok(())
    }

    /// A signal of BlueZ about a property.
    fn change(path: &str, interface: &str, property: (&str, Variant<'_>)) -> Outcome<Signal> {
        let changed = HashMap::from([property]);
        let body = (interface, changed, Vec::<&str>::new());
        let signal = Message::signal(path, "org.freedesktop.DBus.Properties", "PropertiesChanged")
            .sender(":1.1")
            .build(&body)?;
        Ok(Signal::read(&signal).ok_or("no signal")?)
    }

    fn removes(effects: &[Effect]) -> usize {
        let is_removal = |effect: &&Effect| matches!(effect, Effect::Remove { .. });
        effects.iter().filter(is_removal).count()
    }

    #[test]
    fn a_pairing_is_removed_unasked_only_for_a_gamepad_that_insists() -> TestResult {
        let second = Duration::from_secs(1);
        let path = format!("/org/bluez/hci0/{PAD}");
        // When it is seen in pairing mode, in seconds, and whether that is enough.
        for (sightings, enough) in [
            (vec![0], false),
            (vec![0, 1, 2, 3, 4, 5, 6], false),
            // Only announced twice, however far apart.
            (vec![0, 600], false),
            ((0..=20).collect(), true),
            // Two short moments of pairing mode.
            (vec![0, 8, 16, 300, 304], true),
        ] {
            let start = Instant::now();
            let mut state = searching(&pad(true, 0b10), start)?;
            let mut last = start;
            for at in &sightings {
                last = start + second * *at;
                state.signal(change(&path, DEVICE, ("RSSI", (-50_i16).into()))?, last);
            }
            state.tick(last + DELAYS.repair * 10);
            let effects = state.take_effects();
            assert_eq!(removes(&effects), usize::from(enough), "{sightings:?}");
            assert_eq!(started(&effects).len(), usize::from(enough));
        }
        Ok(())
    }

    #[test]
    fn a_gamepad_that_connects_does_not_insist() -> TestResult {
        let start = Instant::now();
        let path = format!("/org/bluez/hci0/{PAD}");
        let mut state = searching(&pad(true, 0b10), start)?;
        for second in 0..60 {
            let now = start + Duration::from_secs(second);
            state.signal(change(&path, DEVICE, ("RSSI", (-50_i16).into()))?, now);
            if second % 15 == 0 {
                for connected in [true, false] {
                    state.signal(change(&path, DEVICE, ("Connected", connected.into()))?, now);
                }
            }
        }
        assert_eq!(removes(&state.take_effects()), 0);
        Ok(())
    }

    #[test]
    fn the_player_chooses_a_paired_gamepad_without_a_wait() -> TestResult {
        let now = Instant::now();
        let mut state = searching(&pad(true, 0b10), now)?;
        state.command(Command::Pair(DeviceId(PAD.to_owned())), now);
        assert_eq!(removes(&state.take_effects()), 1);
        Ok(())
    }

    #[test]
    fn a_gamepad_has_its_turn_among_devices_that_change_address() -> TestResult {
        // It fails once, or is always the farthest, even dropped by BlueZ during each pairing.
        for (rssi, fails, dropped) in [
            (-30_i16, true, false),
            (-90, false, false),
            (-90, false, true),
        ] {
            let mut now = Instant::now();
            let mut gamepad = pad(false, 0b10);
            gamepad[3].1 = rssi.into();
            let mut state = searching(&gamepad, now)?;
            let mut tried = Vec::new();
            for index in 0..12 {
                let stranger = format!("dev_BB_00_00_00_00_{index:02}");
                find(&mut state, &stranger, -40, now)?;
                now += DELAYS.gather;
                state.tick(now);
                tried.extend(started(&state.take_effects()).iter().map(|id| *id == PAD));
                now += DELAYS.attempt;
                if dropped {
                    drop_device(&mut state, PAD, now)?;
                }
                state.paired(state.serial, Err(Failure::Refused), now);
                if dropped {
                    find(&mut state, PAD, rssi, now)?;
                }
                tried.extend(started(&state.take_effects()).iter().map(|id| *id == PAD));
            }
            let turns = tried.iter().filter(|gamepad| **gamepad).count();
            assert!(turns > usize::from(fails), "{tried:?}");
        }
        Ok(())
    }

    /// A state with two adapters, each on or not, and "Pad" paired on both.
    fn two_adapters(powered: [bool; 2]) -> Outcome<State> {
        let [first, second] = powered.map(|on| [("Powered", Variant::from(on))]);
        let [near, far] = [pad(true, 0b10), pad(true, 0b10)];
        let mut state = State::new(DELAYS);
        let objects = listing(&[
            ("/org/bluez/hci0", ADAPTER, &first),
            ("/org/bluez/hci1", ADAPTER, &second),
            (&format!("/org/bluez/hci0/{PAD}"), DEVICE, &near),
            (&format!("/org/bluez/hci1/{PAD}"), DEVICE, &far),
        ])?;
        state.attach(objects, Instant::now());
        Ok(state)
    }

    #[test]
    fn an_adapter_that_is_on_comes_first() -> TestResult {
        for (powered, expected) in [
            ([true, true], "/org/bluez/hci0"),
            ([false, true], "/org/bluez/hci1"),
            ([false, false], "/org/bluez/hci0"),
        ] {
            let mut state = two_adapters(powered)?;
            state.command(Command::StartSearch, Instant::now());
            let effects = state.take_effects();
            let searched = effects.iter().find_map(|effect| match effect {
                Effect::StartSearch { adapter, .. } => Some(adapter.as_str()),
                _ => None,
            });
            assert_eq!(searched, Some(expected));
        }
        Ok(())
    }

    #[test]
    fn a_device_paired_on_two_adapters_is_one_and_is_forgotten_on_both() -> TestResult {
        let now = Instant::now();
        let mut state = two_adapters([true, true])?;
        let far = format!("/org/bluez/hci1/{PAD}");
        state.signal(change(&far, DEVICE, ("Connected", true.into()))?, now);
        let effects = state.take_effects();
        let paired = effects.iter().rev().find_map(|effect| match effect {
            Effect::Report(Event::Paired(paired)) => Some(paired.as_slice()),
            _ => None,
        });
        assert!(matches!(paired, Some([pad]) if pad.connected), "{paired:?}");
        state.command(Command::Forget(DeviceId(PAD.to_owned())), now);
        assert_eq!(removes(&state.take_effects()), 2);
        Ok(())
    }

    #[test]
    fn a_device_paired_that_never_connects_says_so() -> TestResult {
        let now = Instant::now();
        let id = DeviceId(PAD.to_owned());
        let mut state = searching(&pad(false, 0b10), now)?;
        state.command(Command::Pair(id.clone()), now);
        let path = format!("/org/bluez/hci0/{PAD}");
        state.signal(change(&path, DEVICE, ("Paired", true.into()))?, now);
        state.tick(now + DELAYS.pairing);
        state.paired(state.serial, Err(Failure::Cancelled), now);
        let ended = Effect::Report(Event::PairingEnded {
            device: id,
            result: Err(Failure::NotConnected),
        });
        assert!(state.take_effects().contains(&ended));
        Ok(())
    }

    #[test]
    fn a_search_stopped_while_it_starts_is_stopped_after() -> TestResult {
        let now = Instant::now();
        let on = [("Powered", Variant::from(true))];
        let mut state = State::new(DELAYS);
        state.attach(listing(&[("/org/bluez/hci0", ADAPTER, &on)])?, now);
        state.command(Command::StartSearch, now);
        state.command(Command::StopSearch, now);
        let stops = |effects: Vec<Effect>| {
            effects
                .iter()
                .any(|effect| matches!(effect, Effect::StopSearch { .. }))
        };
        assert!(!stops(state.take_effects()));
        state.search_started(state.search_serial, Ok(()), now);
        assert!(stops(state.take_effects()));
        Ok(())
    }

    #[test]
    fn a_device_that_does_not_come_back_ends_its_pairing() -> TestResult {
        let now = Instant::now();
        let mut state = searching(&pad(true, 0b10), now)?;
        state.command(Command::Pair(DeviceId(PAD.to_owned())), now);
        state.take_effects();
        state.tick(now + DELAYS.rediscovery - Duration::from_millis(1));
        assert!(state.take_effects().is_empty());
        state.tick(now + DELAYS.rediscovery);
        assert!(
            state
                .take_effects()
                .contains(&Effect::Report(Event::PairingEnded {
                    device: DeviceId(PAD.to_owned()),
                    result: Err(Failure::NoAnswer),
                }))
        );
        Ok(())
    }
}
