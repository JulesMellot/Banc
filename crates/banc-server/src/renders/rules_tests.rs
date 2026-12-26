use banc_proto::packages::PackageReport;

use super::*;

#[test]
fn every_step_from_every_state() {
    use State::{Cancelled, Done, Failed, Running, Waiting};
    let steps = [
        Step::Take,
        Step::Return,
        Step::Finish,
        Step::Fail,
        Step::Cancel,
    ];
    let table = [
        (
            Waiting,
            [Some(Running), None, None, Some(Failed), Some(Cancelled)],
        ),
        (
            Running,
            [
                None,
                Some(Waiting),
                Some(Done),
                Some(Failed),
                Some(Cancelled),
            ],
        ),
        (Done, [None; 5]),
        (Failed, [None; 5]),
        (Cancelled, [None; 5]),
    ];
    assert_eq!(table.map(|(state, _)| state), State::ALL);
    for (state, expected) in table {
        assert_eq!(steps.map(|step| step.from(state)), expected, "{state}");
        assert_eq!(state.is_over(), expected == [None; 5]);
    }
}

const PAUL: i64 = 1;
const MANIFEST: u64 = 4;

fn wanted() -> Wanted<'static> {
    Wanted {
        asker: PAUL,
        own_only: false,
        resolve: Some("21.1"),
        manifest: MANIFEST,
        held: false,
        numbered: false,
    }
}

fn package(required: bool, state: PackageState) -> PackageReport {
    PackageReport {
        id: "glow".to_owned(),
        version: None,
        state,
        error: None,
        instructions: None,
        required,
        found: None,
    }
}

/// An idle machine that can take anything.
fn machine(id: i64) -> Candidate {
    Candidate {
        id,
        dedicated: false,
        connected: true,
        offer: Some(Offer {
            idle: true,
            for_others: true,
        }),
        rendering: false,
        resolve: Some("21.1.0".to_owned()),
        report: Some(WorkstationReport {
            manifest_version: Some(MANIFEST),
            resolve_required: Some("21.1".to_owned()),
            packages: vec![package(true, PackageState::Installed)],
            ..WorkstationReport::default()
        }),
        numbered: true,
    }
}

fn with(id: i64, change: impl FnOnce(&mut Candidate)) -> Candidate {
    let mut machine = machine(id);
    change(&mut machine);
    machine
}

fn offer(machine: &mut Candidate, idle: bool, for_others: bool) {
    machine.offer = Some(Offer { idle, for_others });
}

#[test]
fn dedicated_then_volunteer_then_the_asker() {
    let farm = with(9, |m| m.dedicated = true);
    let all = [machine(PAUL), machine(2), machine(3), farm.clone()];
    assert_eq!(choose(&wanted(), &all), Some(9));

    let mut busy = farm;
    busy.rendering = true;
    let all = [machine(PAUL), machine(3), machine(2), busy.clone()];
    assert_eq!(choose(&wanted(), &all), Some(2), "whatever the order");

    let in_use = with(2, |m| offer(m, false, true));
    assert_eq!(
        choose(&wanted(), &[in_use.clone(), machine(PAUL), busy.clone()]),
        Some(PAUL)
    );
    let working = with(PAUL, |m| offer(m, false, true));
    assert_eq!(choose(&wanted(), &[in_use, working, busy]), None);
    assert_eq!(choose(&wanted(), &[]), None);
}

#[test]
fn a_render_kept_at_home_goes_nowhere_else() {
    let own = Wanted {
        own_only: true,
        ..wanted()
    };
    let farm = with(9, |m| m.dedicated = true);
    assert_eq!(choose(&own, &[farm.clone(), machine(PAUL)]), Some(PAUL));
    assert_eq!(choose(&own, &[farm, machine(2)]), None);
}

#[test]
fn nobody_renders_for_others_without_consent() {
    let shy = with(2, |m| offer(m, true, false));
    // Even a machine enrolled for this: the role is not a permission.
    let farm = with(9, |m| {
        m.dedicated = true;
        offer(m, true, false);
    });
    assert_eq!(obstacle(&wanted(), &shy), Some(Obstacle::NotAllowed));
    assert_eq!(obstacle(&wanted(), &farm), Some(Obstacle::NotAllowed));
    // One's own renders need no permission.
    let paul = with(PAUL, |m| offer(m, true, false));
    assert_eq!(choose(&wanted(), &[shy, farm, paul]), Some(PAUL));
}

#[test]
fn each_obstacle_has_its_name() {
    fn report(m: &mut Candidate) -> &mut WorkstationReport {
        m.report.as_mut().unwrap()
    }
    type Change = fn(&mut Candidate);
    let cases: [(Obstacle, Change); 13] = [
        (Obstacle::Offline, |m| m.connected = false),
        (Obstacle::NoResolve, |m| m.resolve = None),
        (Obstacle::ResolveVersion, |m| {
            report(m).resolve_mismatch = true;
        }),
        (Obstacle::ManifestBehind, |m| m.report = None),
        (Obstacle::ManifestBehind, |m| {
            report(m).manifest_version = Some(MANIFEST - 1);
        }),
        (Obstacle::ManifestBehind, |m| {
            report(m).refused = Some("bad signature".to_owned());
        }),
        (Obstacle::Packages, |m| {
            report(m).packages = vec![package(true, PackageState::Pending)];
        }),
        (Obstacle::Packages, |m| {
            report(m).packages = vec![package(true, PackageState::Unavailable)];
        }),
        (Obstacle::Silent, |m| m.offer = None),
        (Obstacle::NotAllowed, |m| offer(m, true, false)),
        (Obstacle::Rendering, |m| m.rendering = true),
        (Obstacle::InUse, |m| offer(m, false, true)),
        // What lasts is said before what passes.
        (Obstacle::Packages, |m| {
            m.offer = None;
            report(m).packages = vec![package(true, PackageState::Failed)];
        }),
    ];
    for (expected, change) in cases {
        let machine = with(2, change);
        assert_eq!(obstacle(&wanted(), &machine), Some(expected));
        assert_eq!(choose(&wanted(), &[machine]), None);
    }
    let optional = with(2, |m| {
        report(m).packages = vec![package(false, PackageState::Failed)];
    });
    assert_eq!(obstacle(&wanted(), &optional), None);
}

#[test]
fn nothing_renders_while_the_team_changes_its_version() {
    let held = Wanted {
        held: true,
        ..wanted()
    };
    let machines = [machine(PAUL), machine(2)];
    assert!(choose(&wanted(), &machines).is_some());
    assert_eq!(choose(&held, &machines), None);
    assert_eq!(obstacle(&held, &machines[1]), Some(Obstacle::Switchover));
    let away = with(2, |m| m.connected = false);
    assert_eq!(obstacle(&held, &away), Some(Obstacle::Offline));
}

#[test]
fn without_a_required_version_the_one_of_the_asker_counts() {
    let without = |manifest, resolve| Wanted {
        manifest,
        resolve,
        ..wanted()
    };
    let newer = with(2, |m| {
        m.resolve = Some("22.0".to_owned());
        m.report.as_mut().unwrap().resolve_required = None;
    });
    for manifest in [0, MANIFEST] {
        let found = |resolve| obstacle(&without(manifest, resolve), &newer);
        assert_eq!(found(Some("21.1")), Some(Obstacle::ResolveVersion));
        assert_eq!(found(None), Some(Obstacle::ResolveVersion));
        assert_eq!(found(Some("22.0")), None);
    }
    // Before the first manifest there is no report to wait for.
    let alone = with(2, |m| m.report = None);
    assert_eq!(obstacle(&without(0, Some("21.1")), &alone), None);
}

#[test]
fn a_banc_that_does_not_see_the_project_takes_no_job_of_it() {
    let older = with(2, |machine| machine.numbered = false);
    let job = Wanted {
        numbered: true,
        ..wanted()
    };
    assert_eq!(obstacle(&job, &older), Some(Obstacle::Silent));
    assert_eq!(obstacle(&wanted(), &older), None);
    assert_eq!(obstacle(&job, &machine(2)), None);
}
