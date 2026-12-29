use super::*;

const AT: i64 = 1_800_000_000;
const WEEK: i64 = 7 * 86_400;

fn planned() -> Change {
    Change {
        id: 1,
        version: "21.2".to_owned(),
        at: AT,
        ..Change::default()
    }
}

fn closing() -> Change {
    Change {
        closing_at: Some(AT),
        ..planned()
    }
}

fn backing_up() -> Change {
    Change {
        closed_at: Some(AT + 100),
        ..closing()
    }
}

fn open() -> Change {
    Change {
        opened_at: Some(AT + 200),
        ..backing_up()
    }
}

fn upgrading() -> Change {
    Change {
        upgrader: Some(7),
        upgrading_at: Some(AT + 300),
        ..open()
    }
}

fn done() -> Change {
    Change {
        upgraded_at: Some(AT + 400),
        ..upgrading()
    }
}

fn cancelled(change: Change) -> Change {
    Change {
        cancelled_at: Some(AT),
        ..change
    }
}

fn world(now: i64) -> World {
    World {
        now,
        library: true,
        missing: None,
        in_use: false,
    }
}

fn manifest(resolve: Option<&str>, next: Option<(&str, i64)>) -> Manifest {
    Manifest {
        version: 1,
        resolve: resolve.map(version),
        resolve_next: next.map(|(next, at)| NextResolve {
            at,
            resolve: version(next),
        }),
        packages: Vec::new(),
        limits: Default::default(),
    }
}

fn dated() -> Manifest {
    manifest(Some("21.1"), Some(("21.2", AT)))
}

#[test]
fn the_steps_follow_from_the_facts() {
    for (change, step) in [
        (planned(), Step::Planned),
        (closing(), Step::Closing),
        (backing_up(), Step::BackingUp),
        (open(), Step::Open),
        (upgrading(), Step::Upgrading),
        (done(), Step::Done),
        (cancelled(open()), Step::Cancelled),
    ] {
        assert_eq!(change.step(), step);
        let undone = !matches!(step, Step::Upgrading | Step::Done | Step::Cancelled);
        assert_eq!(change.can_be_undone(), undone, "{step:?}");
    }
}

#[test]
fn nothing_begins_before_the_date() {
    assert_eq!(next(&planned(), world(AT - 1)), None);
    assert_eq!(next(&planned(), world(AT)), Some(Move::Close));
    let postponed = Change {
        postponed_to: Some(AT + 3600),
        ..planned()
    };
    assert_eq!(next(&postponed, world(AT + 3599)), None);
    assert_eq!(next(&postponed, world(AT + 3600)), Some(Move::Close));
    // Never earlier than what the admin signed.
    let earlier = Change {
        postponed_to: Some(1),
        ..planned()
    };
    assert_eq!(earlier.starts_at(), AT);
}

#[test]
fn nobody_is_asked_to_quit_when_no_backup_is_possible() {
    for missing in [Failure::NoAdminKey, Failure::NoDepot, Failure::DepotOffline] {
        let without = World {
            missing: Some(missing),
            ..world(AT + WEEK)
        };
        assert_eq!(next(&planned(), without), None, "{missing:?}");
        // The depot goes away while people close: they work meanwhile.
        assert_eq!(next(&closing(), without), Some(Move::StepBack));
        // The library is closed already: the backup is tried again.
        let closed = World {
            now: AT + 200,
            ..without
        };
        assert_eq!(next(&backing_up(), closed), None);
    }
}

#[test]
fn a_person_who_does_not_close_holds_the_change_back() {
    let used = World {
        in_use: true,
        ..world(AT + WEEK)
    };
    assert_eq!(next(&closing(), used), None, "no limit of time");
    assert_eq!(next(&closing(), world(AT + WEEK)), Some(Move::Shut));
}

#[test]
fn a_backup_that_never_comes_opens_the_library_again() {
    let closed = AT + 100;
    assert_eq!(next(&backing_up(), world(closed + PATIENCE - 1)), None);
    assert_eq!(
        next(&backing_up(), world(closed + PATIENCE)),
        Some(Move::GiveUp)
    );
    // Then a person decides: people are not sent away in a loop.
    let failed = Change {
        failure: Some(Failure::TimedOut),
        ..planned()
    };
    assert_eq!(next(&failed, world(AT + WEEK)), None);
}

#[test]
fn a_clock_set_back_dates_the_closing_again() {
    // Else, no backup would ever be later than the closing.
    assert_eq!(
        next(&backing_up(), world(AT - 86_400)),
        Some(Move::ShutAgain)
    );
    assert_eq!(next(&backing_up(), world(AT + 90)), None, "a few seconds");
    // Before the date again: the people who are out come back.
    assert_eq!(next(&planned(), world(AT - 86_400)), None);
}

#[test]
fn a_team_without_a_library_has_nothing_to_wait_for() {
    let alone = |now| World {
        library: false,
        missing: Some(Failure::NoDepot),
        ..world(now)
    };
    assert_eq!(next(&planned(), alone(AT - 1)), None);
    assert_eq!(next(&planned(), alone(AT)), Some(Move::OpenAtOnce));
}

#[test]
fn what_is_over_does_not_move() {
    for change in [open(), upgrading(), done(), cancelled(closing())] {
        for now in [AT - WEEK, AT, AT + WEEK] {
            assert_eq!(next(&change, world(now)), None, "{:?}", change.step());
        }
    }
}

fn gate(change: &Change, installed: Option<&str>, inside: bool) -> Gate {
    let caller = Caller {
        machine: 1,
        installed,
        inside,
    };
    admit(change, Some(&dated()), caller, false)
}

#[test]
fn who_gets_into_the_library() {
    const OLD: Option<&str> = Some("21.1.3");
    const NEW: Option<&str> = Some("21.2");
    for (change, installed, inside, expected) in [
        (planned(), OLD, false, Gate::In),
        (planned(), None, false, Gate::In),
        (planned(), Some("20.3"), false, Gate::In),
        // Installed by hand: it would upgrade the library with no backup.
        (planned(), NEW, false, Gate::TooEarly),
        (planned(), NEW, true, Gate::TooEarly),
        (cancelled(open()), NEW, false, Gate::TooEarly),
        (cancelled(open()), OLD, false, Gate::In),
        (closing(), OLD, false, Gate::Closed),
        (closing(), OLD, true, Gate::In),
        (closing(), NEW, true, Gate::TooEarly),
        (backing_up(), OLD, true, Gate::Closed),
        (backing_up(), NEW, false, Gate::Closed),
        (open(), OLD, false, Gate::Outdated),
        (open(), None, false, Gate::Outdated),
        (open(), NEW, false, Gate::InToUpgrade),
        (upgrading(), NEW, false, Gate::WaitForTurn),
        (upgrading(), OLD, false, Gate::Outdated),
        (done(), NEW, false, Gate::In),
        // It was off, and comes back a week later. An older agent too.
        (done(), OLD, false, Gate::Outdated),
        (done(), None, false, Gate::Outdated),
    ] {
        let step = change.step();
        assert_eq!(
            gate(&change, installed, inside),
            expected,
            "{step:?} {installed:?}"
        );
    }
}

#[test]
fn only_one_workstation_upgrades_the_library() {
    let caller = |machine| Caller {
        machine,
        installed: Some("21.2.1"),
        inside: false,
    };
    let manifest = dated();
    let at = |machine, lost| admit(&upgrading(), Some(&manifest), caller(machine), lost);
    assert_eq!(at(7, false), Gate::In, "its other connections");
    assert_eq!(at(8, false), Gate::WaitForTurn);
    assert_eq!(at(8, true), Gate::InToUpgrade, "the first one went away");
    assert_eq!(at(7, true), Gate::In, "and came back before another");
}

#[test]
fn after_the_change_the_manifest_in_force_decides() {
    let caller = |installed| Caller {
        machine: 1,
        installed: Some(installed),
        inside: false,
    };
    let last = manifest(Some("21.2.1"), None);
    assert_eq!(
        admit(&done(), Some(&last), caller("21.2.1"), false),
        Gate::In
    );
    assert_eq!(
        admit(&done(), Some(&last), caller("21.1"), false),
        Gate::Outdated
    );
    let free = manifest(None, None);
    assert_eq!(admit(&done(), Some(&free), caller("21.1"), false), Gate::In);
}

#[test]
fn a_library_never_changes_version_without_a_switchover() {
    let old = manifest(Some("21.1"), None);
    let refused = Err(Refused::NeedsSwitchover);
    let check = |change: Option<&Change>, old: &Manifest, new: &Manifest| {
        may_publish(true, change, Some(old), new)
    };
    assert_eq!(check(None, &old, &manifest(Some("21.2"), None)), refused);
    assert_eq!(check(None, &old, &manifest(Some("21.1.2"), None)), Ok(()));
    assert_eq!(check(None, &old, &dated()), Ok(()));
    assert_eq!(check(None, &old, &manifest(None, None)), Ok(()));
    let new = manifest(Some("21.2"), None);
    assert_eq!(may_publish(true, None, None, &new), Ok(()), "the first one");
    assert_eq!(may_publish(false, None, Some(&old), &new), Ok(()));

    // Under way: an open change is no reason to jump over the turn.
    for change in [planned(), closing(), backing_up(), open()] {
        assert_eq!(check(Some(&change), &dated(), &new), refused);
        assert_eq!(check(Some(&change), &dated(), &old), Ok(()), "dropped");
        assert_eq!(check(Some(&change), &dated(), &dated()), Ok(()));
    }
    let running = Err(Refused::Running);
    assert_eq!(check(Some(&upgrading()), &dated(), &old), running);
    assert_eq!(check(Some(&upgrading()), &dated(), &new), running);
    assert_eq!(check(Some(&upgrading()), &dated(), &dated()), Ok(()));
    // Over: the new version is the one in force, and the old one is not.
    assert_eq!(check(Some(&done()), &dated(), &new), Ok(()));
    assert_eq!(check(Some(&done()), &dated(), &dated()), Ok(()));
    assert_eq!(check(Some(&done()), &dated(), &old), refused);
    let back = manifest(Some("21.2"), Some(("21.1", AT + WEEK)));
    assert_eq!(check(Some(&done()), &dated(), &back), Ok(()), "going back");
    let gone = cancelled(planned());
    assert_eq!(
        check(Some(&gone), &dated(), &dated()),
        Err(Refused::Cancelled)
    );
    let moved = manifest(Some("21.1"), Some(("21.2", AT + WEEK)));
    assert_eq!(check(Some(&gone), &dated(), &moved), Ok(()));
}

#[test]
fn a_change_that_is_over_tidies_the_next_manifest() {
    let after = |change: &Change| {
        let mut next = dated();
        settle(Some(change), &mut next);
        next
    };
    assert_eq!(after(&done()), manifest(Some("21.2"), None));
    assert_eq!(after(&cancelled(open())), manifest(Some("21.1"), None));
    for change in [planned(), open(), upgrading()] {
        assert_eq!(after(&change), dated());
    }
    let mut other = manifest(Some("21.2"), Some(("21.3", AT + WEEK)));
    settle(Some(&done()), &mut other);
    assert!(other.resolve_next.is_some(), "another change");
}
