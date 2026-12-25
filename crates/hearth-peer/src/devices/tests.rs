use super::*;
use crate::key::KeyError;
use crate::message::REQUEST_LIMIT;

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// A device with its keys and its list.
struct Member {
    key: SecretKey,
    device: Device,
    list: DeviceList,
}

impl Member {
    fn new(name: &str, kind: DeviceKind) -> Result<Self, KeyError> {
        let key = SecretKey::generate()?;
        let device = Device {
            key: key.public(),
            transport: SecretKey::generate()?.public(),
            kind,
            name: name.to_owned(),
            version: 1,
        };
        let list = DeviceList::new(key.public());
        Ok(Self { key, device, list })
    }

    fn console(name: &str) -> Result<Self, KeyError> {
        Self::new(name, DeviceKind::Console)
    }

    fn id(&self) -> PublicKey {
        self.device.key
    }

    fn add(&mut self, other: &Self) -> Result<Device, ListError> {
        self.list.add(&self.key, &other.device)
    }

    fn remove(&mut self, other: PublicKey) -> Result<(), ListError> {
        self.list.remove(&self.key, &other)
    }

    fn keep(&mut self, other: PublicKey) -> Result<Device, ListError> {
        self.list.keep(&self.key, &other)
    }

    fn hear(&mut self, other: &Self) -> Changes {
        self.list.merge(&other.list.statements())
    }

    fn accepts(&self, other: &Self) -> bool {
        self.list.device(&other.id()).is_some()
    }

    /// The names of the other devices in, in order.
    fn names(&self) -> Vec<&str> {
        let mut names: Vec<_> = self.list.devices().map(|d| d.name.as_str()).collect();
        names.sort_unstable();
        names
    }

    /// The names of those set aside, in order.
    fn asked(&self) -> Vec<&str> {
        let mut names: Vec<_> = self
            .list
            .undecided()
            .map(|(device, _)| device.name.as_str())
            .collect();
        names.sort_unstable();
        names
    }
}

fn pair(one: &mut Member, other: &mut Member) -> Result<(), ListError> {
    one.add(other)?;
    other.add(one)?;
    Ok(())
}

/// Both give each other their lists.
fn meet(one: &mut Member, other: &mut Member) {
    one.hear(other);
    other.hear(one);
}

#[test]
fn a_console_learns_of_a_device_through_another() -> TestResult {
    let mut a = Member::console("A")?;
    let mut b = Member::console("B")?;
    let mut c = Member::console("C")?;
    pair(&mut a, &mut b)?;
    pair(&mut b, &mut c)?;
    let changes = a.hear(&b);
    assert_eq!(changes.added, [c.device.clone()]);
    assert!(changes.removed.is_empty() && changes.changed);
    assert_eq!(a.names(), ["B", "C"]);
    assert_eq!(a.hear(&b), Changes::default());
    c.hear(&b);
    assert_eq!(c.names(), ["A", "B"]);
    assert_eq!(a.list.by_transport(&c.device.transport), Some(&c.device));
    Ok(())
}

#[test]
fn an_entry_can_lead_to_the_signer_of_one_before_it() -> TestResult {
    let mut chain = Vec::new();
    for number in 0..8 {
        chain.push(Member::console(&number.to_string())?);
    }
    let mut held = Statements::default();
    for number in 0..7 {
        let next = chain[number + 1].device.clone();
        let member = &mut chain[number];
        member.list.add(&member.key, &next)?;
        held.entries
            .insert(0, member.list.statements().entries.remove(0));
    }
    chain[0].list.merge(&held);
    assert_eq!(chain[0].names(), ["1", "2", "3", "4", "5", "6", "7"]);
    Ok(())
}

#[test]
fn a_removed_device_never_comes_back_from_an_old_copy() -> TestResult {
    let mut a = Member::console("A")?;
    let mut b = Member::console("B")?;
    let mut c = Member::console("C")?;
    pair(&mut a, &mut b)?;
    pair(&mut a, &mut c)?;
    meet(&mut a, &mut b);
    let old = a.list.statements();
    let old_b = b.list.statements();

    a.remove(c.id())?;
    let changes = b.hear(&a);
    assert_eq!(changes.removed, [c.device.clone()]);
    for list in [&mut a.list, &mut b.list] {
        assert_eq!(list.merge(&old), Changes::default());
        assert!(list.device(&c.id()).is_none() && list.is_removed(&c.id()));
        assert_eq!(
            list.removed_transports().collect::<Vec<_>>(),
            [c.device.transport]
        );
    }
    assert_eq!(a.add(&c), Err(ListError::Removed));
    let same_transport = Device {
        key: SecretKey::generate()?.public(),
        ..c.device.clone()
    };
    assert_eq!(a.list.add(&a.key, &same_transport), Err(ListError::Removed));

    // The console restored from an old disk hears of the removal again.
    b.list = DeviceList::restore(b.id(), old_b);
    assert!(b.accepts(&c));
    b.hear(&a);
    assert_eq!(b.names(), ["A"]);
    // So it is once stored.
    b.list = DeviceList::restore(b.id(), b.list.statements());
    assert_eq!(b.names(), ["A"]);
    Ok(())
}

#[test]
fn two_consoles_that_removed_each_other_are_both_out() -> TestResult {
    let mut a = Member::console("A")?;
    let mut b = Member::console("B")?;
    let mut hub = Member::console("Hub")?;
    let mut late = Member::console("Late")?;
    for other in [&mut a, &mut b, &mut late] {
        pair(&mut hub, other)?;
    }
    for other in [&mut a, &mut b, &mut late] {
        meet(&mut hub, other);
    }
    a.remove(b.id())?;
    b.remove(a.id())?;
    hub.hear(&a);
    hub.hear(&b);
    late.hear(&b);
    late.hear(&a);
    assert_eq!(hub.names(), ["Late"]);
    assert_eq!(late.names(), ["Hub"]);
    assert_eq!(hub.list.statements(), late.list.statements());
    // One comes back with a new key alone.
    assert_eq!(hub.add(&a), Err(ListError::Removed));
    let mut again = Member::console("A")?;
    pair(&mut hub, &mut again)?;
    assert_eq!(hub.names(), ["A", "Late"]);
    Ok(())
}

#[test]
fn what_a_removed_device_signs_afterwards_brings_nobody_in() -> TestResult {
    let mut a = Member::console("A")?;
    let mut b = Member::console("B")?;
    let mut thief = Member::console("Thief")?;
    pair(&mut a, &mut b)?;
    pair(&mut a, &mut thief)?;
    meet(&mut a, &mut b);
    a.remove(thief.id())?;

    let mut accomplice = Member::console("Accomplice")?;
    pair(&mut thief, &mut accomplice)?;
    let mut other = Member::console("Other")?;
    pair(&mut accomplice, &mut other)?;
    thief.hear(&accomplice);
    let changes = a.hear(&thief);
    assert!(changes.added.is_empty());
    assert_eq!(a.names(), ["B"]);
    // One that had not heard of the removal lets them in until it does.
    b.hear(&thief);
    assert_eq!(b.names(), ["A", "Accomplice", "Other", "Thief"]);
    b.hear(&a);
    assert_eq!(b.names(), ["A"]);
    a.hear(&b);
    assert_eq!(a.names(), ["B"]);
    assert_eq!(a.asked(), b.asked());
    // Nor does it change what a device in is.
    let forged = Device {
        name: "Forged".to_owned(),
        transport: thief.device.transport,
        version: 1000,
        ..b.device.clone()
    };
    thief.list.add(&thief.key, &forged)?;
    accomplice.list.add(&accomplice.key, &forged)?;
    a.hear(&thief);
    a.hear(&accomplice);
    assert_eq!(a.list.device(&b.id()), Some(&b.device));
    Ok(())
}

#[test]
fn the_devices_that_a_removed_one_added_wait_until_they_are_kept() -> TestResult {
    let mut a = Member::console("A")?;
    let mut b = Member::console("B")?;
    let mut hub = Member::console("Hub")?;
    let mut phone = Member::new("Phone", DeviceKind::Application)?;
    let mut tablet = Member::new("Tablet", DeviceKind::Application)?;
    pair(&mut a, &mut b)?;
    pair(&mut a, &mut hub)?;
    pair(&mut hub, &mut phone)?;
    pair(&mut hub, &mut tablet)?;
    a.hear(&hub);
    b.hear(&a);
    assert_eq!(a.names(), ["B", "Hub", "Phone", "Tablet"]);
    let mut depending: Vec<_> = a.list.depending_on(&hub.id()).map(|d| &d.name).collect();
    depending.sort_unstable();
    assert_eq!(depending, ["Phone", "Tablet"]);

    a.remove(hub.id())?;
    assert_eq!(a.names(), ["B"]);
    assert_eq!(a.asked(), ["Phone", "Tablet"]);
    for (_, by) in a.list.undecided() {
        assert_eq!(by, [&hub.device]);
    }
    a.keep(phone.id())?;
    a.remove(tablet.id())?;
    assert_eq!(a.names(), ["B", "Phone"]);
    assert!(a.asked().is_empty());
    // The answer spreads with the removal.
    let changes = b.hear(&a);
    assert_eq!(b.names(), ["A", "Phone"]);
    assert!(b.asked().is_empty());
    assert_eq!(changes.removed.len(), 2);
    assert_eq!(
        a.keep(SecretKey::generate()?.public()),
        Err(ListError::Unknown)
    );
    Ok(())
}

#[test]
fn a_console_that_removes_the_one_that_added_it_stays() -> TestResult {
    let mut hub = Member::console("Hub")?;
    let mut a = Member::console("A")?;
    let mut b = Member::console("B")?;
    pair(&mut hub, &mut a)?;
    pair(&mut hub, &mut b)?;
    meet(&mut hub, &mut a);
    meet(&mut hub, &mut b);
    a.remove(hub.id())?;
    a.keep(b.id())?;
    b.hear(&a);
    assert_eq!(b.names(), ["A"]);
    assert_eq!(a.names(), ["B"]);
    Ok(())
}

#[test]
fn a_stolen_console_keeps_no_device_in_through_a_removal_it_signs() -> TestResult {
    let mut a = Member::console("A")?;
    let mut b = Member::console("B")?;
    let mut thief = Member::console("Thief")?;
    pair(&mut a, &mut b)?;
    pair(&mut a, &mut thief)?;
    let mut first = Member::console("First")?;
    let mut second = Member::console("Second")?;
    pair(&mut thief, &mut first)?;
    pair(&mut first, &mut second)?;
    meet(&mut thief, &mut first);
    // Each removes the one that had added it, to take its place.
    second.hear(&first);
    second.remove(first.id())?;
    first.remove(thief.id())?;
    thief.hear(&second);
    thief.hear(&first);

    a.remove(thief.id())?;
    for list in [&first, &second, &thief] {
        a.hear(list);
        b.hear(list);
    }
    assert_eq!(a.names(), ["B"]);
    b.hear(&a);
    assert_eq!(b.names(), ["A"]);
    // Without the removal of the first, neither.
    let mut late = Member::console("Late")?;
    pair(&mut a, &mut late)?;
    late.hear(&a);
    late.hear(&second);
    assert_eq!(late.names(), ["A", "B"]);
    Ok(())
}

#[test]
fn a_home_service_removes_and_adds_nothing() -> TestResult {
    let mut a = Member::console("A")?;
    let mut b = Member::console("B")?;
    let mut service = Member::new("Service", DeviceKind::HomeService)?;
    let mut phone = Member::new("Phone", DeviceKind::Application)?;
    pair(&mut a, &mut b)?;
    pair(&mut a, &mut service)?;
    // It knows the console it was paired with from the start, and the others from it.
    assert_eq!(service.names(), ["A"]);
    service.hear(&a);
    assert_eq!(service.names(), ["A", "B"]);

    service.add(&phone)?;
    a.hear(&service);
    assert_eq!(a.names(), ["B", "Service"]);
    assert!(a.asked().is_empty());
    service.remove(b.id())?;
    a.hear(&service);
    assert_eq!(a.names(), ["Service"]);

    // An application does neither, but it may leave.
    pair(&mut a, &mut phone)?;
    phone.hear(&a);
    phone.remove(service.id())?;
    phone.add(&Member::console("C")?)?;
    a.hear(&phone);
    assert_eq!(a.names(), ["Phone", "Service"]);
    phone.remove(phone.id())?;
    a.hear(&phone);
    assert_eq!(a.names(), ["Service"]);
    Ok(())
}

#[test]
fn an_application_is_told_of_consoles_and_home_services_alone() -> TestResult {
    let mut a = Member::console("A")?;
    let mut b = Member::console("B")?;
    let mut gone = Member::console("Gone")?;
    let mut phone = Member::new("Phone", DeviceKind::Application)?;
    let mut tablet = Member::new("Tablet", DeviceKind::Application)?;
    let mut service = Member::new("Service", DeviceKind::HomeService)?;
    for other in [&mut b, &mut gone, &mut phone, &mut tablet, &mut service] {
        pair(&mut a, other)?;
    }
    phone.list.merge(&a.list.statements_for_applications());
    assert_eq!(phone.names(), ["A", "B", "Gone", "Service"]);
    a.remove(gone.id())?;
    a.remove(tablet.id())?;
    let told = a.list.statements_for_applications();
    assert_eq!(told.removals.len(), 1);
    phone.list.merge(&told);
    assert_eq!(phone.names(), ["A", "B", "Service"]);
    Ok(())
}

#[test]
fn a_new_name_reaches_every_console() -> TestResult {
    let mut a = Member::console("A")?;
    let mut b = Member::console("B")?;
    let mut c = Member::console("C")?;
    pair(&mut a, &mut b)?;
    pair(&mut a, &mut c)?;
    meet(&mut a, &mut b);
    meet(&mut a, &mut c);
    let old = b.list.statements();
    c.device.name = "Living room".to_owned();
    let renamed = b.add(&c)?;
    assert_eq!(renamed.version, 2);
    let changes = a.hear(&b);
    assert!(changes.changed && changes.added.is_empty() && changes.removed.is_empty());
    assert_eq!(a.names(), ["B", "Living room"]);
    // An older name does not come back.
    a.list.merge(&old);
    assert_eq!(a.names(), ["B", "Living room"]);
    // The device hears what it is called, and lists itself nowhere.
    c.hear(&a);
    assert_eq!(c.names(), ["A", "B"]);
    assert_eq!(c.list.statements(), a.list.statements());
    for wrong in ["", " A", "a\nb", "a\u{202e}b", &"x".repeat(33)] {
        c.device.name = wrong.to_owned();
        assert_eq!(a.add(&c), Err(ListError::Invalid), "{wrong:?}");
    }
    Ok(())
}

#[test]
fn damaged_forged_and_oversized_statements_count_for_nothing() -> TestResult {
    let mut a = Member::console("A")?;
    let mut b = Member::console("B")?;
    let c = Member::console("C")?;
    let stranger = Member::console("Stranger")?;
    pair(&mut a, &mut b)?;
    b.add(&c)?;
    let sound = b
        .list
        .statements()
        .entries
        .into_iter()
        .find(|statement| statement.body.contains(&c.id().to_string()))
        .ok_or("no entry of C")?;

    let signed = |key: &SecretKey, context: &str, body: String| Statement {
        by: key.public(),
        signature: key.sign(context, body.as_bytes()),
        body,
    };
    let padded = |body: &str, size: usize| {
        body.replacen('{', &format!("{{\"new\":\"{}\",", "x".repeat(size)), 1)
    };
    let mut wrong = vec![
        Statement {
            body: sound.body.replace("\"C\"", "\"D\""),
            ..sound.clone()
        },
        Statement {
            by: a.id(),
            ..sound.clone()
        },
        signed(&stranger.key, ENTRY, sound.body.clone()),
        signed(&b.key, REMOVAL, sound.body.clone()),
        signed(&b.key, ENTRY, "{}".to_owned()),
        signed(&b.key, ENTRY, "[".repeat(1000)),
        signed(&b.key, ENTRY, padded(&sound.body, MAX_ENTRY)),
        signed(
            &b.key,
            ENTRY,
            sound
                .body
                .replace(&c.device.transport.to_string(), &c.id().to_string()),
        ),
    ];
    wrong.push(Statement {
        by: stranger.id(),
        ..sound.clone()
    });
    let removal = |of: &Member| serde_json::to_string(&RemovedDevice { key: of.id() });
    let removals = vec![
        signed(&stranger.key, REMOVAL, removal(&b)?),
        signed(&b.key, ENTRY, removal(&b)?),
        signed(&b.key, REMOVAL, padded(&removal(&b)?, MAX_REMOVAL)),
        // Of a device that never was: it would take room for nothing.
        signed(&b.key, REMOVAL, removal(&stranger)?),
        Statement {
            by: b.id(),
            ..signed(&stranger.key, REMOVAL, removal(&b)?)
        },
    ];
    let forged = Statements {
        entries: wrong,
        removals,
    };
    assert_eq!(a.list.merge(&forged), Changes::default());
    assert_eq!(a.names(), ["B"]);
    // The part of a list that is sound is taken, and what a newer version says is passed on.
    let newer = signed(&b.key, ENTRY, padded(&sound.body, 100));
    let changes = a.list.merge(&Statements {
        entries: [forged.entries, vec![newer.clone()]].concat(),
        removals: forged.removals,
    });
    assert_eq!(changes.added.len(), 1);
    assert!(a.list.statements().entries.contains(&newer));
    // Stored, it is checked again.
    let mut stored = a.list.statements();
    for statement in &mut stored.entries {
        statement.body.push(' ');
    }
    assert_eq!(DeviceList::restore(a.id(), stored).devices().count(), 0);
    Ok(())
}

#[test]
fn a_full_list_still_removes_whoever_filled_it() -> TestResult {
    let mut a = Member::console("A")?;
    let mut b = Member::console("B")?;
    let mut thief = Member::console("Thief")?;
    pair(&mut a, &mut b)?;
    pair(&mut a, &mut thief)?;
    b.hear(&a);
    // Entries and removals as large as they can be, by as many as can sign some.
    let filler = "\\\"".repeat(150);
    let mut held = thief.list.statements();
    let mut accomplices = Vec::new();
    for number in 0..MAX_ENTRIES {
        let accomplice = Member::console(&number.to_string())?;
        let mut said = serde_json::to_value(&accomplice.device)?;
        said["new"] = filler.clone().into();
        held.entries
            .push(Statement::sign(&thief.key, ENTRY, &said)?);
        accomplices.push(accomplice);
    }
    for number in 0..MAX_ENTRIES {
        let removed = RemovedDevice {
            key: accomplices[number].id(),
        };
        for by in 0..MAX_REMOVERS + 1 {
            let by = &accomplices[(number + by) % MAX_ENTRIES].key;
            held.removals.push(Statement::sign(by, REMOVAL, &removed)?);
        }
    }
    let count = held.removals.len();
    held.removals.truncate(count / 2);
    a.list.merge(&held);
    b.list.merge(&held);
    let c = Member::console("C")?;
    assert_eq!(a.add(&c), Err(ListError::Full));
    assert_eq!(a.list.statements().entries.len(), MAX_ENTRIES);
    let size = serde_json::to_vec(&a.list.statements())?.len();
    assert!(size < REQUEST_LIMIT, "{size}");

    a.remove(thief.id())?;
    b.hear(&a);
    assert_eq!(b.names(), ["A"]);
    // Those set aside make room for the devices of the home.
    a.add(&c)?;
    b.hear(&a);
    assert_eq!(b.names(), ["A", "C"]);
    assert_eq!(b.list.statements().entries.len(), MAX_ENTRIES);
    Ok(())
}

#[test]
fn two_removals_of_one_signer_do_not_replace_each_other_for_ever() -> TestResult {
    let mut a = Member::console("A")?;
    let mut b = Member::console("B")?;
    let mut c = Member::console("C")?;
    pair(&mut a, &mut b)?;
    pair(&mut a, &mut c)?;
    meet(&mut a, &mut b);
    let removal = |note: u32| {
        let body = format!("{{\"key\":\"{}\",\"note\":{note}}}", c.id());
        Statement {
            by: a.key.public(),
            signature: a.key.sign(REMOVAL, body.as_bytes()),
            body,
        }
    };
    let of = |statement| Statements {
        removals: vec![statement],
        ..Statements::default()
    };
    let (one, other) = (of(removal(1)), of(removal(2)));
    b.list.merge(&one);
    b.list.merge(&other);
    a.list.merge(&other);
    a.list.merge(&one);
    assert_eq!(a.list.statements(), b.list.statements());
    assert!(!a.list.merge(&b.list.statements()).changed);
    Ok(())
}

/// Numbers that are the same at each run (SplitMix64).
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((mixed ^ (mixed >> 31)) % limit as u64) as usize
    }
}

/// Two different members of `members`.
fn two<'a>(members: &'a mut [Member], numbers: &mut Numbers) -> [&'a mut Member; 2] {
    let first = numbers.below(members.len() - 1);
    let (head, tail) = members.split_at_mut(first + 1);
    let second = numbers.below(tail.len());
    let pair = [&mut head[first], &mut tail[second]];
    if numbers.below(2) == 0 {
        pair
    } else {
        let [one, other] = pair;
        [other, one]
    }
}

/// What the consoles of a home hold in common: what others sign counts for themselves alone.
fn shared(member: &Member, members: &[Member]) -> Statements {
    let mut held = member.list.statements();
    held.entries.retain(|statement| {
        members
            .iter()
            .any(|other| other.id() == statement.by && other.device.kind == DeviceKind::Console)
    });
    held
}

/// A home whose devices add, remove, rename, keep and meet at random, then all meet.
fn live(seed: u64) -> Result<Vec<Member>, Box<dyn std::error::Error>> {
    let numbers = &mut Numbers(seed);
    let mut members = Vec::new();
    for number in 0..7 {
        let kind = if number == 6 {
            DeviceKind::HomeService
        } else {
            DeviceKind::Console
        };
        members.push(Member::new(&number.to_string(), kind)?);
    }
    for number in 1..members.len() {
        let (before, after) = members.split_at_mut(number);
        let first = numbers.below(number.min(6));
        pair(&mut before[first], &mut after[0])?;
    }
    let mut old: Vec<_> = members.iter().map(|m| m.list.statements()).collect();
    for step in 0..60 {
        let [one, other] = two(&mut members, numbers);
        match numbers.below(20) {
            0..=9 => meet(one, other),
            10 | 11 => {
                one.hear(other);
            }
            // Refused when one of them knows that the other was removed.
            12 | 13 => {
                let _known = pair(one, other);
            }
            14 | 15 => {
                other.device.name = format!("{} {step}", other.device.name.len());
                let _known = one.add(other);
            }
            16 => {
                let _known = one.remove(other.id());
            }
            17 => {
                let asked: Vec<_> = one.list.undecided().map(|(d, _)| d.key).collect();
                for device in asked {
                    if numbers.below(3) == 0 {
                        one.remove(device)?;
                    } else {
                        one.keep(device)?;
                    }
                }
            }
            18 => {
                let place = numbers.below(old.len());
                old[place] = members[place].list.statements();
            }
            _ => {
                let place = numbers.below(old.len());
                let id = members[place].id();
                members[place].list = DeviceList::restore(id, old[place].clone());
            }
        }
    }
    // Everyone meets everyone, in an order of its own, until nobody learns anything.
    for round in 0.. {
        assert!(round < 10, "they never agree, with the seed {seed}");
        let mut has_changed = false;
        for _ in 0..200 {
            let [one, other] = two(&mut members, numbers);
            has_changed |= one.hear(other).changed;
        }
        if !has_changed {
            break;
        }
    }
    Ok(members)
}

#[test]
fn the_same_list_follows_from_any_history() -> TestResult {
    let (mut removed, mut agreed) = (0, 0);
    for seed in 0..300 {
        let members = live(seed)?;
        let held = shared(&members[0], &members);
        for member in &members {
            assert_eq!(shared(member, &members), held, "seed {seed}");
            for device in member.list.devices() {
                assert!(!member.list.is_removed(&device.key), "seed {seed}");
            }
            removed += held.removals.len();
        }
        // Two consoles that accept each other have the same devices, under the same names.
        for (one, other) in members
            .iter()
            .flat_map(|one| members.iter().map(move |o| (one, o)))
        {
            let are_consoles = [one, other]
                .iter()
                .all(|member| member.device.kind == DeviceKind::Console);
            if one.id() == other.id() || !are_consoles || !one.accepts(other) || !other.accepts(one)
            {
                continue;
            }
            agreed += 1;
            let of = |list: &DeviceList| {
                let mut devices: Vec<_> = list
                    .devices()
                    .filter(|device| ![one.id(), other.id()].contains(&device.key))
                    .cloned()
                    .collect();
                devices.sort_unstable_by_key(|device| device.key);
                devices
            };
            assert_eq!(of(&one.list), of(&other.list), "seed {seed}");
            let asked = |member: &Member| -> Vec<_> {
                member.list.undecided().map(|(d, _)| d.key).collect()
            };
            assert_eq!(asked(one), asked(other), "seed {seed}");
        }
    }
    assert!(removed > 1000 && agreed > 1000, "{removed} {agreed}");
    Ok(())
}
