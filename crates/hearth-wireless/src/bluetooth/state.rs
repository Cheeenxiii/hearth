//! What the client decides: it takes in the commands, what BlueZ says and the time, and gives
//! the effects to carry out.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::time::Instant;

use async_channel::Sender;
use tracing::{info, warn};
use zbus::OwnedObjectPath;
use zbus::fdo::ManagedObjects;

use super::agent::{AgentCall, Question, digits};
use super::objects::{DeviceObject, Objects, Signal, clean};
use super::{Adapter, Code, Command, Delays, Device, DeviceId, Event, Failure, Kind};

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
    SetPairable {
        adapter: OwnedObjectPath,
        on: bool,
    },
    Pair {
        serial: u64,
        device: OwnedObjectPath,
    },
    CancelPairing,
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
}

/// The adapter's `Pairable` property, on its way to what the search and the pairing call for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pairable {
    Settled,
    Asked,
    /// BlueZ refused; it is asked again then.
    Again(Instant),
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
    attempts: u32,
    seen: Instant,
    rssi: Option<i16>,
    ready: Instant,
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
    adapter: Option<OwnedObjectPath>,
    search_asked: bool,
    automatic_asked: bool,
    /// Whether a search was wanted when last looked at.
    searching: bool,
    search: Search,
    search_serial: u64,
    search_failure: Option<Failure>,
    pairable: Pairable,
    found: Vec<Device>,
    /// The devices found whose pairing failed. BlueZ may drop them, but the player is told to
    /// try them again.
    failed: HashSet<DeviceId>,
    pairing: Option<Pairing>,
    attempts: HashMap<DeviceId, Attempts>,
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
            search_asked: false,
            automatic_asked: false,
            searching: false,
            search: Search::Off,
            search_serial: 0,
            search_failure: None,
            pairable: Pairable::Settled,
            found: Vec::new(),
            failed: HashSet::new(),
            pairing: None,
            attempts: HashMap::new(),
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
        self.objects = Some(Objects::new(objects));
        self.settle(now);
    }

    /// BlueZ is away, and all that was asked of it.
    pub fn detach(&mut self, now: Instant) {
        self.objects = None;
        self.settle(now);
    }

    pub fn signal(&mut self, signal: Signal, now: Instant) {
        if let Some(objects) = &mut self.objects {
            let discovering = |objects: &Objects| {
                let adapter = objects.adapter();
                adapter.is_some_and(|(_, adapter)| adapter.powered && adapter.discovering)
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
            Command::StartSearch => self.search_asked = true,
            Command::StopSearch => self.search_asked = false,
            Command::StartAutomaticPairing => {
                if !self.automatic_asked {
                    self.attempts.clear();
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
            Command::Forget(id) => self.forget(id, now),
        }
        self.settle(now);
    }

    fn pair(&mut self, id: DeviceId, now: Instant) {
        if let Some(pairing) = &self.pairing {
            if pairing.id != id {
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
        info!(device = %id.0, ?kind, automatic, "pairing");
        self.report(Event::PairingStarted(id.clone()));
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

    fn forget(&mut self, id: DeviceId, now: Instant) {
        let failure = if self.is_being_paired(&id) {
            Failure::Busy
        } else if let Some(device) = self.device_path(&id) {
            self.note_attempt(id.clone(), now + self.delays.release);
            self.effects.push(Effect::Remove {
                device,
                removal: Removal::Forget(id),
            });
            return;
        } else {
            Failure::Unavailable
        };
        self.report(Event::ForgetFailed {
            device: id,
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
                self.search_failure = None;
            }
            Err(failure) => {
                self.search = Search::Again(now + self.delays.search);
                if self.searching && self.search_failure.replace(failure) != Some(failure) {
                    warn!(%failure, "cannot search for devices");
                    self.report(Event::SearchFailed(failure));
                }
            }
        }
        self.settle(now);
    }

    pub fn search_stopped(&mut self, serial: u64, now: Instant) {
        if serial == self.search_serial {
            self.search = Search::Off;
            self.settle(now);
        }
    }

    pub fn pairable_set(
        &mut self,
        adapter: &OwnedObjectPath,
        on: bool,
        result: Result<(), Failure>,
        now: Instant,
    ) {
        if let (Ok(()), Some(objects)) = (result, &mut self.objects) {
            objects.set_pairable(adapter, on);
        }
        if self.adapter.as_ref() == Some(adapter) {
            self.pairable = match result {
                Ok(()) => Pairable::Settled,
                Err(_) => Pairable::Again(now + self.delays.pairable),
            };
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
            if given_up.is_some() {
                self.effects.push(Effect::Remove {
                    device,
                    removal: Removal::GivenUp,
                });
            } else if let Some(objects) = &mut self.objects {
                objects.forget_sighting(&device);
            }
        }
        let result = given_up.map_or(result, Err);
        if automatic && result.is_err() {
            self.note_attempt(id, now + self.delays.attempt);
        }
        self.end_pairing(result);
    }

    pub fn removed(&mut self, removal: Removal, result: Result<(), Failure>, now: Instant) {
        match (removal, result) {
            (Removal::Forget(device), Err(failure)) => {
                self.report(Event::ForgetFailed { device, failure });
            }
            (Removal::Repair(serial), Err(_)) => self.paired(serial, result, now),
            (Removal::GivenUp, Err(_)) | (_, Ok(())) => {}
        }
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
            let trusted = question == Question::Service && device.is_some_and(|d| d.trusted);
            info!(device = %path, trusted, "a device that is not being paired asks");
            answer(&reply, trusted);
            return;
        };
        let (code, reply) = match question {
            Question::Service => return answer(&reply, device.trusted),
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
        let code = Code(code);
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
        info!(device = %pairing.id.0, ?result, "pairing ended");
        if result.is_err() {
            self.failed.insert(pairing.id.clone());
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
        self.follow_adapter();
        self.follow_wishes(now);
        self.advance_pairing(now);
        self.pair_automatically(now);
        self.follow_wishes(now);
        self.advance_search(now);
        self.follow_pairable(now);
        self.report_devices();
    }

    /// Starts anew when the adapter in use changes.
    fn follow_adapter(&mut self) {
        let adapter = self.objects.as_ref().and_then(Objects::adapter);
        let path = adapter.map(|(path, _)| path.clone());
        let reported = match (&self.objects, adapter) {
            (_, Some((_, adapter))) if adapter.powered => Adapter::On,
            (_, Some(_)) => Adapter::Off,
            (_, None) => Adapter::Absent,
        };
        if path != self.adapter {
            info!(
                adapter = path.as_ref().map(|path| path.as_str()),
                "Bluetooth adapter"
            );
            if self.pairing.is_some() {
                self.effects.push(Effect::CancelPairing);
                self.end_pairing(Err(Failure::Unavailable));
            }
            if let Some(old) = self.adapter.take()
                && self
                    .objects
                    .as_ref()
                    .is_some_and(|objects| objects.has_adapter(&old))
                && matches!(self.search, Search::On | Search::Starting)
            {
                self.effects.push(Effect::StopSearch {
                    serial: self.search_serial,
                    adapter: old,
                });
            }
            self.adapter = path;
            // The search under way there ends with another serial.
            self.search_serial += 1;
            self.search = Search::Off;
            self.pairable = Pairable::Settled;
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
        let wanted =
            self.adapter.is_some() && (self.search_asked || self.automatic_asked || finding);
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
        self.search_failure = None;
        self.found.clear();
        self.failed.clear();
    }

    /// The adapter takes part in new pairings during a search or a pairing only. BlueZ makes it
    /// pairable by itself when an agent registers.
    fn follow_pairable(&mut self, now: Instant) {
        let on = self.searching || self.pairing.is_some();
        let Some((adapter, object)) = self.objects.as_ref().and_then(Objects::adapter) else {
            return;
        };
        if object.pairable == on {
            return;
        }
        let (adapter, pairable) = (adapter.clone(), self.pairable);
        match pairable {
            Pairable::Asked => return,
            Pairable::Again(at) if !self.due(at, now) => return,
            Pairable::Settled | Pairable::Again(_) => {}
        }
        self.pairable = Pairable::Asked;
        self.effects.push(Effect::SetPairable { adapter, on });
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
                if self.due(limit, now) {
                    self.give_up(Failure::NoAnswer, now);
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
            });
            self.due(limit, now);
        } else if self.due(until, now) {
            self.conclude(Err(Failure::NoAnswer), now);
        }
    }

    /// Picks a gamepad in pairing mode: of those tried least, the one with the strongest
    /// signal, the nearest as a rule.
    fn pair_automatically(&mut self, now: Instant) {
        if !self.automatic_asked || self.pairing.is_some() || self.search != Search::On {
            return;
        }
        let mut ready = self.candidates();
        ready.retain(|candidate| self.due(candidate.ready, now));
        let fewest = ready.iter().map(|candidate| candidate.attempts).min();
        ready.retain(|candidate| Some(candidate.attempts) == fewest);
        // Those that are found together are compared.
        let Some(first) = ready.iter().map(|candidate| candidate.seen).min() else {
            return;
        };
        let compared = self.compared_at.is_some_and(|at| first <= at);
        if !compared && !self.due(first + self.delays.gather, now) {
            return;
        }
        self.compared_at = Some(now);
        let nearest = ready
            .into_iter()
            .max_by_key(|candidate| (candidate.rssi, Reverse(candidate.seen)));
        if let Some(Candidate { id, .. }) = nearest {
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
            })
            .filter_map(|(id, _, device)| {
                let seen = device.seen?;
                let ready = if device.paired {
                    seen + self.delays.repair
                } else {
                    seen
                };
                let attempts = self.attempts.get(&id);
                Some(Candidate {
                    attempts: attempts.map_or(0, |attempts| attempts.count),
                    ready: attempts.map_or(ready, |attempts| attempts.again.max(ready)),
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
        let (Some(objects), Some(adapter)) = (&self.objects, &self.adapter) else {
            return Vec::new();
        };
        let mut paired: Vec<Device> = objects
            .devices(adapter)
            // A failed pairing is undone, which BlueZ may announce late.
            .filter(|(id, _, device)| {
                device.paired
                    && !self.is_being_paired(id)
                    && (device.connected || !self.failed.contains(id))
            })
            .map(|(id, kind, device)| device.describe(&id, kind))
            .collect();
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
        state.pairable_set(&adapter, true, Ok(()), now);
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

    #[test]
    fn a_gamepad_forgotten_waits_behind_the_others() -> TestResult {
        let mut now = Instant::now();
        let mut state = searching(&pad(false, 0b10), now)?;
        now += DELAYS.gather;
        state.tick(now);
        state.paired(state.serial, Ok(()), now);
        state.command(Command::Forget(DeviceId(PAD.to_owned())), now);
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
        let off = Effect::SetPairable {
            adapter: adapter.clone(),
            on: false,
        };
        assert!(state.take_effects().contains(&off));
        state.pairable_set(&adapter, false, Err(Failure::Other), now);
        assert!(!state.take_effects().contains(&off));
        assert_eq!(state.wake(), Some(now + DELAYS.pairable));
        state.tick(now + DELAYS.pairable);
        assert!(state.take_effects().contains(&off));
        state.pairable_set(&adapter, false, Ok(()), now);
        assert!(!state.take_effects().contains(&off));
        Ok(())
    }

    #[test]
    fn a_paired_gamepad_has_time_to_connect_before_it_is_paired_anew() -> TestResult {
        let now = Instant::now();
        let mut state = searching(&pad(true, 0b10), now)?;
        assert_eq!(started(&state.take_effects()), [""; 0]);
        let later = now + DELAYS.repair;
        assert_eq!(state.wake(), Some(later));
        state.tick(later);
        let effects = state.take_effects();
        assert_eq!(started(&effects), [PAD]);
        assert!(effects.iter().any(|effect| matches!(
            effect,
            Effect::Remove {
                removal: Removal::Repair(_),
                ..
            }
        )));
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
