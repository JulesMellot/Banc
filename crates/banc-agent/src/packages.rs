//! Compares what is on this workstation with what the manifest asks for.
//!
//! Pure decisions, without touching the machine: the heart of the product,
//! so every rule has its test. Banc only ever removes what it installed
//! itself.
//!
//! A package can also carry detection rules, which say how to recognize it
//! when someone else installed it. Who is believed, in this order:
//! 1. the record of what Banc installed;
//! 2. the detection rules, when this version understands all of them;
//! 3. the word of the person who confirmed a manual package.
//!
//! Rules only ever hold work back: a package that is not found as asked for
//! is handled as if it had none. `copy` then still refuses to replace what
//! Banc did not install.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use banc_platform::detect::Found as OnDisk;
use banc_proto::detect::{accepts_version, usable_rules, DetectRule};
use banc_proto::machine::Os;
use banc_proto::manifest::{Manifest, Package, PackageBuild, PackageKind};
use banc_proto::packages::{Found, PackageReport, PackageState, WorkstationReport};
use serde::{Deserialize, Serialize};

/// A package present on this workstation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalPackage {
    pub version: String,
    /// BLAKE3 of the file Banc installed it from. `None` when the package
    /// was found on the machine, installed by someone else.
    pub installed_from: Option<String>,
    /// How Banc installed it.
    #[serde(default)]
    pub kind: Option<PackageKind>,
    /// What Banc put on the machine for it, to take away on removal. Empty
    /// for an installer: only its vendor knows what it wrote.
    #[serde(default)]
    pub files: Vec<PathBuf>,
}

impl LocalPackage {
    fn installed_by_banc(&self) -> bool {
        self.installed_from.is_some()
    }

    /// Whether this is what the build asks for. A package installed by
    /// someone else has no hash to compare: its version decides.
    fn matches(&self, package: &Package, build: &PackageBuild) -> bool {
        if self.version != package.version {
            return false;
        }
        match (&self.installed_from, &build.file) {
            (Some(hash), Some(file)) => *hash == file.blake3,
            _ => true,
        }
    }
}

/// The workstation's packages, by identifier.
pub type LocalState = BTreeMap<String, LocalPackage>;

/// What the detection rules say of the packages that Banc did not install,
/// by identifier.
pub type Detections = BTreeMap<String, Found>;

/// The packages to look for on this machine, with their rules: those that
/// Banc did not install itself, and whose rules are all understood.
pub fn to_detect(
    manifest: &Manifest,
    os: Os,
    arch: &str,
    local: &LocalState,
) -> Vec<(String, Vec<DetectRule>)> {
    manifest
        .packages
        .iter()
        .filter(|package| {
            !local
                .get(&package.id)
                .is_some_and(|l| l.installed_by_banc())
        })
        .filter_map(|package| {
            let rules = usable_rules(os, &package.build_for(os, arch)?.detect)?;
            Some((package.id.clone(), rules.into_iter().cloned().collect()))
        })
        .collect()
}

/// What one rule says, from what is on the disk.
pub fn judge(rule: &DetectRule, on_disk: &OnDisk) -> Found {
    match (rule.version(), on_disk) {
        (_, OnDisk::Missing) => Found::Missing,
        (None, OnDisk::Present | OnDisk::Version(_)) => Found::Right,
        (Some(wanted), OnDisk::Version(version)) if accepts_version(wanted, version) => {
            Found::Right
        }
        (Some(_), OnDisk::Version(_)) => Found::OtherVersion,
        (Some(_), OnDisk::Present) | (_, OnDisk::Unreadable) => Found::Unreadable,
    }
}

/// What all the rules of a package say together. It is there only when every
/// one of them holds.
pub fn combine(rules: &[Found]) -> Found {
    let all = |wanted| rules.iter().all(|found| *found == wanted);
    if rules.is_empty() || all(Found::Missing) {
        Found::Missing
    } else if all(Found::Right) {
        Found::Right
    } else if rules.contains(&Found::Missing) {
        Found::Partial
    } else if rules.contains(&Found::OtherVersion) {
        Found::OtherVersion
    } else {
        Found::Unreadable
    }
}

/// One thing to do on this workstation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Installs a package that Banc does not manage yet.
    Install { id: String },
    /// Replaces a version that Banc installed.
    Upgrade { id: String, from: String },
    /// Removes a package that Banc installed and the manifest dropped.
    Remove { id: String },
    /// A person has to install it: Banc shows the instructions.
    Manual { id: String },
}

impl Action {
    pub fn id(&self) -> &str {
        match self {
            Self::Install { id }
            | Self::Upgrade { id, .. }
            | Self::Remove { id }
            | Self::Manual { id } => id,
        }
    }

    /// Whether doing it changes files that Resolve may be using.
    fn needs_resolve_closed(&self) -> bool {
        !matches!(self, Self::Manual { .. })
    }
}

/// What the manifest means for this workstation.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Plan {
    /// Removals first, then the manifest's order.
    pub actions: Vec<Action>,
    /// Required packages without a build for this machine.
    pub unavailable: Vec<String>,
    /// The Resolve version is not the required one: projects stay closed.
    pub resolve_mismatch: bool,
}

impl Plan {
    /// What can be done now. Nothing is installed while Resolve is open.
    pub fn runnable(&self, resolve_open: bool) -> Vec<&Action> {
        self.actions
            .iter()
            .filter(|action| !resolve_open || !action.needs_resolve_closed())
            .collect()
    }
}

/// The machine the plan is for.
#[derive(Debug, Clone, Copy)]
pub struct Machine<'a> {
    pub os: Os,
    pub arch: &'a str,
    /// The installed Resolve version, if any.
    pub resolve: Option<&'a str>,
    /// What the detection rules found.
    pub found: &'a Detections,
}

impl Machine<'_> {
    /// What the rules say of this package. `None` when they have no say.
    fn found(&self, package: &Package, local: &LocalState) -> Option<Found> {
        let by_banc = local
            .get(&package.id)
            .is_some_and(|l| l.installed_by_banc());
        self.found.get(&package.id).copied().filter(|_| !by_banc)
    }
}

/// Decides what to do for `manifest` on this machine.
pub fn plan(manifest: &Manifest, machine: Machine<'_>, local: &LocalState) -> Plan {
    let mut plan = Plan {
        resolve_mismatch: manifest.resolve.as_ref().is_some_and(|required| {
            !machine
                .resolve
                .is_some_and(|installed| required.accepts(installed))
        }),
        ..Plan::default()
    };
    for (id, package) in local {
        let listed = manifest.packages.iter().any(|wanted| wanted.id == *id);
        if !listed && package.installed_by_banc() {
            plan.actions.push(Action::Remove { id: id.clone() });
        }
    }
    for package in &manifest.packages {
        match package.build_for(machine.os, machine.arch) {
            Some(build) => {
                let found = machine.found(package, local);
                plan.actions
                    .extend(action_for(package, build, local, found));
            }
            None if package.required => plan.unavailable.push(package.id.clone()),
            None => {}
        }
    }
    plan
}

/// Where the workstation stands, for the admin and the window. `failures`
/// are the errors of the last attempts, by package.
pub fn report(
    manifest: &Manifest,
    machine: Machine<'_>,
    local: &LocalState,
    failures: &HashMap<String, String>,
) -> WorkstationReport {
    let planned = plan(manifest, machine, local);
    let mut packages = Vec::new();
    for package in &manifest.packages {
        let id = &package.id;
        let found = machine.found(package, local);
        let version = match found {
            None => local.get(id).map(|found| found.version.clone()),
            Some(Found::Right) => Some(package.version.clone()),
            // What was read on the disk stays on this machine.
            Some(_) => None,
        };
        let build = package.build_for(machine.os, machine.arch);
        let action = planned.actions.iter().find(|action| action.id() == id);
        let (state, error, instructions) = match (build, action) {
            (None, _) if package.required => (PackageState::Unavailable, None, None),
            (None, _) => continue,
            (Some(build), Some(Action::Manual { .. })) => {
                (PackageState::Manual, None, build.instructions.clone())
            }
            (Some(_), Some(_)) => match failures.get(id) {
                Some(error) => (
                    PackageState::Failed,
                    Some(banc_proto::packages::short_error(error)),
                    None,
                ),
                None => (PackageState::Pending, None, None),
            },
            (Some(_), None) if version.is_some() => (PackageState::Installed, None, None),
            // Optional, and nobody installed it here.
            (Some(_), None) if matches!(found, None | Some(Found::Missing)) => continue,
            // Optional, and not as the team wants it: only said.
            (Some(_), None) => (PackageState::Unavailable, None, None),
        };
        packages.push(PackageReport {
            id: id.clone(),
            version,
            state,
            error,
            instructions,
            required: package.required,
            found,
        });
    }
    WorkstationReport {
        manifest_version: Some(manifest.version),
        refused: None,
        resolve_mismatch: planned.resolve_mismatch,
        resolve_required: manifest.resolve.as_ref().map(|r| r.version.clone()),
        consolidation_ask_above: Some(manifest.limits.consolidation_ask_above()),
        frees_archived: manifest.limits.free_archived,
        resolve_installer: None,
        switchover: None,
        packages,
    }
}

fn action_for(
    package: &Package,
    build: &PackageBuild,
    local: &LocalState,
    found: Option<Found>,
) -> Option<Action> {
    let id = package.id.clone();
    let present = match found {
        None => local.get(&package.id),
        Some(Found::Right) => return None,
        // The disk is believed before the person who confirmed the package.
        Some(_) => None,
    };
    if present.is_some_and(|found| found.matches(package, build)) {
        return None;
    }
    // An optional package is never imposed, only kept up to date.
    if present.is_none() && !package.required {
        return None;
    }
    if build.kind == PackageKind::Manual {
        return Some(Action::Manual { id });
    }
    Some(match present {
        Some(found) if found.installed_by_banc() => Action::Upgrade {
            id,
            from: found.version.clone(),
        },
        // Someone else's install is left in place: only its owner removes it.
        _ => Action::Install { id },
    })
}

#[cfg(test)]
mod tests {
    use banc_proto::detect::DetectEntry;
    use banc_proto::manifest::{PackageFile, RequiredResolve};

    use super::*;

    const HASH: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const OTHER_HASH: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    const MAC: Machine<'static> = Machine {
        os: Os::Macos,
        arch: "aarch64",
        resolve: Some("21.1.0"),
        found: &NOTHING,
    };
    static NOTHING: Detections = Detections::new();

    fn package(id: &str, kind: PackageKind) -> Package {
        Package {
            id: id.to_owned(),
            version: "2.0".to_owned(),
            required: true,
            builds: vec![PackageBuild {
                os: Os::Macos,
                arch: None,
                kind,
                file: Some(PackageFile {
                    blake3: HASH.to_owned(),
                    size: 1,
                    name: "file".to_owned(),
                }),
                place: None,
                args: Vec::new(),
                instructions: None,
                detect: Vec::new(),
            }],
        }
    }

    fn manifest(packages: Vec<Package>) -> Manifest {
        Manifest {
            version: 1,
            resolve: None,
            resolve_next: None,
            packages,
            limits: banc_proto::manifest::Limits::default(),
        }
    }

    fn by_banc(version: &str, hash: &str) -> LocalPackage {
        LocalPackage {
            version: version.to_owned(),
            installed_from: Some(hash.to_owned()),
            kind: Some(PackageKind::Font),
            files: Vec::new(),
        }
    }

    fn by_someone_else(version: &str) -> LocalPackage {
        LocalPackage {
            version: version.to_owned(),
            installed_from: None,
            kind: None,
            files: Vec::new(),
        }
    }

    fn local(packages: &[(&str, LocalPackage)]) -> LocalState {
        packages
            .iter()
            .map(|(id, package)| ((*id).to_owned(), package.clone()))
            .collect()
    }

    fn actions(manifest: &Manifest, state: &LocalState) -> Vec<Action> {
        plan(manifest, MAC, state).actions
    }

    fn install(id: &str) -> Action {
        Action::Install { id: id.to_owned() }
    }

    #[test]
    fn a_missing_required_package_is_installed() {
        let wanted = manifest(vec![package("font", PackageKind::Font)]);
        assert_eq!(actions(&wanted, &LocalState::new()), [install("font")]);
    }

    #[test]
    fn an_up_to_date_workstation_has_nothing_to_do() {
        let wanted = manifest(vec![package("font", PackageKind::Font)]);
        let state = local(&[("font", by_banc("2.0", HASH))]);
        assert_eq!(plan(&wanted, MAC, &state), Plan::default());
    }

    #[test]
    fn a_new_version_replaces_what_banc_installed() {
        let wanted = manifest(vec![package("font", PackageKind::Font)]);
        let state = local(&[("font", by_banc("1.0", OTHER_HASH))]);
        assert_eq!(
            actions(&wanted, &state),
            [Action::Upgrade {
                id: "font".to_owned(),
                from: "1.0".to_owned()
            }]
        );
    }

    #[test]
    fn the_same_version_from_another_file_is_replaced() {
        let wanted = manifest(vec![package("font", PackageKind::Font)]);
        let state = local(&[("font", by_banc("2.0", OTHER_HASH))]);
        assert!(matches!(
            actions(&wanted, &state)[..],
            [Action::Upgrade { .. }]
        ));
    }

    #[test]
    fn the_right_version_installed_by_someone_else_is_accepted() {
        let wanted = manifest(vec![package("font", PackageKind::Font)]);
        let state = local(&[("font", by_someone_else("2.0"))]);
        assert_eq!(actions(&wanted, &state), []);
    }

    #[test]
    fn an_old_version_from_someone_else_is_installed_over_never_upgraded() {
        let wanted = manifest(vec![package("font", PackageKind::Font)]);
        let state = local(&[("font", by_someone_else("1.0"))]);
        assert_eq!(actions(&wanted, &state), [install("font")]);
    }

    #[test]
    fn a_package_dropped_from_the_manifest_is_removed_if_banc_installed_it() {
        let state = local(&[("old", by_banc("1.0", HASH))]);
        assert_eq!(
            actions(&manifest(vec![]), &state),
            [Action::Remove {
                id: "old".to_owned()
            }]
        );
    }

    #[test]
    fn what_banc_did_not_install_is_never_removed() {
        let state = local(&[("theirs", by_someone_else("1.0"))]);
        assert_eq!(actions(&manifest(vec![]), &state), []);
    }

    #[test]
    fn removals_come_first_then_the_order_of_the_manifest() {
        let wanted = manifest(vec![
            package("zebra", PackageKind::Font),
            package("alpha", PackageKind::Font),
        ]);
        let state = local(&[("old", by_banc("1.0", HASH))]);
        assert_eq!(
            actions(&wanted, &state),
            [
                Action::Remove {
                    id: "old".to_owned()
                },
                install("zebra"),
                install("alpha"),
            ]
        );
    }

    #[test]
    fn an_optional_package_is_not_imposed_but_stays_up_to_date() {
        let mut optional = package("extra", PackageKind::Font);
        optional.required = false;
        let wanted = manifest(vec![optional]);
        assert_eq!(actions(&wanted, &LocalState::new()), []);
        let state = local(&[("extra", by_banc("1.0", OTHER_HASH))]);
        assert!(matches!(
            actions(&wanted, &state)[..],
            [Action::Upgrade { .. }]
        ));
    }

    #[test]
    fn a_manual_package_is_left_to_a_person() {
        let wanted = manifest(vec![package("licence", PackageKind::Manual)]);
        assert_eq!(
            actions(&wanted, &LocalState::new()),
            [Action::Manual {
                id: "licence".to_owned()
            }]
        );
    }

    #[test]
    fn a_required_package_without_a_build_here_is_reported() {
        let wanted = manifest(vec![package("mac-only", PackageKind::Font)]);
        let windows = Machine {
            os: Os::Windows,
            arch: "x86_64",
            resolve: None,
            found: &NOTHING,
        };
        let result = plan(&wanted, windows, &LocalState::new());
        assert_eq!(result.actions, []);
        assert_eq!(result.unavailable, ["mac-only"]);
    }

    #[test]
    fn an_optional_package_without_a_build_here_is_ignored() {
        let mut optional = package("mac-only", PackageKind::Font);
        optional.required = false;
        let windows = Machine {
            os: Os::Windows,
            arch: "x86_64",
            resolve: None,
            found: &NOTHING,
        };
        let result = plan(&manifest(vec![optional]), windows, &LocalState::new());
        assert_eq!(result, Plan::default());
    }

    #[test]
    fn nothing_is_installed_while_resolve_is_open() {
        let wanted = manifest(vec![
            package("font", PackageKind::Font),
            package("licence", PackageKind::Manual),
        ]);
        let state = local(&[("old", by_banc("1.0", HASH))]);
        let result = plan(&wanted, MAC, &state);
        assert_eq!(result.runnable(false).len(), 3);
        assert_eq!(
            result.runnable(true),
            [&Action::Manual {
                id: "licence".to_owned()
            }]
        );
    }

    fn states(wanted: &Manifest, state: &LocalState) -> Vec<(String, PackageState)> {
        report(wanted, MAC, state, &HashMap::new())
            .packages
            .into_iter()
            .map(|package| (package.id, package.state))
            .collect()
    }

    #[test]
    fn the_report_says_what_is_installed_and_what_is_coming() {
        let wanted = manifest(vec![
            package("done", PackageKind::Font),
            package("coming", PackageKind::Font),
        ]);
        let state = local(&[("done", by_banc("2.0", HASH))]);
        assert_eq!(
            states(&wanted, &state),
            [
                ("done".to_owned(), PackageState::Installed),
                ("coming".to_owned(), PackageState::Pending),
            ]
        );
    }

    #[test]
    fn the_report_carries_failures_and_instructions() {
        let mut manual = package("licence", PackageKind::Manual);
        manual.builds[0].file = None;
        manual.builds[0].instructions = Some("Call the admin".to_owned());
        let wanted = manifest(vec![package("font", PackageKind::Font), manual]);
        let failures = HashMap::from([("font".to_owned(), "x".repeat(500))]);
        let result = report(&wanted, MAC, &LocalState::new(), &failures);
        assert_eq!(result.manifest_version, Some(1));
        assert_eq!(result.packages[0].state, PackageState::Failed);
        assert!(result.packages[0].error.as_ref().unwrap().len() <= 160);
        assert_eq!(result.packages[1].state, PackageState::Manual);
        assert_eq!(
            result.packages[1].instructions.as_deref(),
            Some("Call the admin")
        );
    }

    #[test]
    fn the_report_leaves_out_what_does_not_concern_this_machine() {
        let mut optional = package("extra", PackageKind::Font);
        optional.required = false;
        let wanted = manifest(vec![optional, package("mac-only", PackageKind::Font)]);
        let windows = Machine {
            os: Os::Windows,
            arch: "x86_64",
            resolve: None,
            found: &NOTHING,
        };
        let result = report(&wanted, windows, &LocalState::new(), &HashMap::new());
        assert_eq!(result.packages.len(), 1);
        assert_eq!(result.packages[0].id, "mac-only");
        assert_eq!(result.packages[0].state, PackageState::Unavailable);
    }

    #[test]
    fn the_report_blocks_projects_on_the_wrong_resolve() {
        let mut wanted = manifest(vec![]);
        wanted.resolve = Some(RequiredResolve {
            version: "21.0".to_owned(),
            ..RequiredResolve::default()
        });
        let result = report(&wanted, MAC, &LocalState::new(), &HashMap::new());
        assert!(!result.can_open_projects());
        assert_eq!(result.resolve_required.as_deref(), Some("21.0"));
    }

    #[test]
    fn the_resolve_version_is_compared() {
        let mut wanted = manifest(vec![]);
        let check = |wanted: &Manifest, resolve| {
            let machine = Machine { resolve, ..MAC };
            plan(wanted, machine, &LocalState::new()).resolve_mismatch
        };
        assert!(!check(&wanted, None), "no version chosen by the team");

        wanted.resolve = Some(RequiredResolve {
            version: "21.1".to_owned(),
            ..RequiredResolve::default()
        });
        assert!(!check(&wanted, Some("21.1.0")));
        assert!(check(&wanted, Some("21.0.4")));
        assert!(check(&wanted, None), "Resolve is not installed");
    }

    // ------------------------------------------------------------ detection

    fn ofx(version: Option<&str>) -> DetectRule {
        DetectRule::OfxBundle {
            name: "Glow.ofx.bundle".to_owned(),
            version: version.map(str::to_owned),
        }
    }

    fn file(path: &str) -> DetectRule {
        DetectRule::FileExists {
            path: path.to_owned(),
        }
    }

    #[test]
    fn one_rule() {
        let version = |text: &str| OnDisk::Version(text.to_owned());
        for (wanted, on_disk, expected) in [
            (None, OnDisk::Missing, Found::Missing),
            (None, OnDisk::Present, Found::Right),
            (None, version("1.0"), Found::Right),
            (None, OnDisk::Unreadable, Found::Unreadable),
            (Some("2.0"), OnDisk::Missing, Found::Missing),
            (Some("2.0"), OnDisk::Present, Found::Unreadable),
            (Some("2.0"), OnDisk::Unreadable, Found::Unreadable),
            (Some("2.0"), version("2.0.1"), Found::Right),
            (Some("2.0"), version("3.0"), Found::OtherVersion),
            (Some("2.0"), version("2.0 beta"), Found::OtherVersion),
        ] {
            assert_eq!(judge(&ofx(wanted), &on_disk), expected, "{wanted:?}");
        }
    }

    #[test]
    fn every_rule_must_hold() {
        use Found::{Missing, OtherVersion, Partial, Right, Unreadable};
        for (rules, expected) in [
            (&[][..], Missing),
            (&[Right], Right),
            (&[Right, Right], Right),
            (&[Missing, Missing], Missing),
            (&[Right, Missing], Partial),
            (&[OtherVersion, Missing], Partial),
            (&[Unreadable, Missing], Partial),
            (&[Right, OtherVersion], OtherVersion),
            (&[Unreadable, OtherVersion], OtherVersion),
            (&[Right, Unreadable], Unreadable),
        ] {
            assert_eq!(combine(rules), expected, "{rules:?}");
        }
    }

    #[test]
    fn only_what_banc_did_not_install_and_understands_is_looked_for() {
        let with = |id: &str, detect| {
            let mut package = package(id, PackageKind::Copy);
            package.builds[0].detect = detect;
            package
        };
        let known = DetectEntry::Rule(file("/Library/Glow"));
        let later = DetectEntry::Unknown(serde_json::json!({ "type": "later" }));
        let wanted = manifest(vec![
            with("theirs", vec![known.clone()]),
            with("ours", vec![known.clone()]),
            with("confirmed", vec![known.clone()]),
            with("later", vec![known, later]),
            with("none", vec![]),
        ]);
        let state = local(&[
            ("ours", by_banc("2.0", HASH)),
            ("confirmed", by_someone_else("2.0")),
        ]);
        let ids = |os| -> Vec<String> {
            to_detect(&wanted, os, "aarch64", &state)
                .into_iter()
                .map(|(id, _)| id)
                .collect()
        };
        assert_eq!(ids(Os::Macos), ["theirs", "confirmed"]);
        assert_eq!(ids(Os::Windows), [""; 0], "no build there");
    }

    /// The only action and the only line of the report for one package, with
    /// what the rules found.
    fn with_found(
        kind: PackageKind,
        required: bool,
        state: &LocalState,
        found: Found,
    ) -> (Option<Action>, Option<PackageReport>, bool) {
        let mut package = package("glow", kind);
        package.required = required;
        let wanted = manifest(vec![package]);
        let detections = Detections::from([("glow".to_owned(), found)]);
        let machine = Machine {
            found: &detections,
            ..MAC
        };
        let report = report(&wanted, machine, state, &HashMap::new());
        let open = report.can_open_projects();
        (
            plan(&wanted, machine, state).actions.pop(),
            report.packages.into_iter().next(),
            open,
        )
    }

    const NOT_RIGHT: [Found; 4] = [
        Found::OtherVersion,
        Found::Unreadable,
        Found::Partial,
        Found::Missing,
    ];

    #[test]
    fn a_package_found_as_asked_for_is_installed_and_left_alone() {
        for kind in [PackageKind::Copy, PackageKind::Pkg, PackageKind::Manual] {
            for required in [true, false] {
                let (action, line, open) =
                    with_found(kind, required, &LocalState::new(), Found::Right);
                let line = line.unwrap();
                assert_eq!(action, None);
                assert!(open, "a required package that is there blocks nothing");
                assert_eq!(line.state, PackageState::Installed);
                assert_eq!(line.found, Some(Found::Right));
                assert_eq!(line.version.as_deref(), Some("2.0"));
            }
        }
        // Dropped from the manifest, it stays: Banc has no record of it.
        assert_eq!(actions(&manifest(vec![]), &LocalState::new()), []);
    }

    #[test]
    fn a_required_package_found_otherwise_is_never_fine() {
        for found in NOT_RIGHT {
            let (action, line, open) =
                with_found(PackageKind::Copy, true, &LocalState::new(), found);
            let line = line.unwrap();
            // As without rules. The copy then refuses to replace it.
            assert_eq!(action, Some(install("glow")));
            assert_eq!(line.state, PackageState::Pending);
            assert_eq!((line.found, line.version), (Some(found), None));
            assert!(!open);
        }
    }

    #[test]
    fn an_optional_package_found_otherwise_is_said_and_not_touched() {
        for found in NOT_RIGHT {
            let (action, line, open) =
                with_found(PackageKind::Copy, false, &LocalState::new(), found);
            assert_eq!(action, None);
            assert!(open);
            let line = line.map(|line| (line.state, line.found));
            let expected =
                (found != Found::Missing).then_some((PackageState::Unavailable, Some(found)));
            assert_eq!(line, expected);
        }
    }

    #[test]
    fn what_banc_installed_is_believed_before_the_rules() {
        let current = local(&[("glow", by_banc("2.0", HASH))]);
        let old = local(&[("glow", by_banc("1.0", OTHER_HASH))]);
        for found in [Found::Right, Found::OtherVersion, Found::Missing] {
            let (action, line, _) = with_found(PackageKind::Copy, true, &current, found);
            assert_eq!(action, None);
            let line = line.unwrap();
            assert_eq!((line.state, line.found), (PackageState::Installed, None));
            let (action, _, _) = with_found(PackageKind::Copy, true, &old, found);
            assert!(matches!(action, Some(Action::Upgrade { .. })));
        }
    }

    #[test]
    fn a_confirmed_manual_package_must_also_be_found() {
        let confirmed = local(&[("glow", by_someone_else("2.0"))]);
        for found in NOT_RIGHT {
            let (action, line, open) = with_found(PackageKind::Manual, true, &confirmed, found);
            assert!(matches!(action, Some(Action::Manual { .. })));
            let line = line.unwrap();
            assert_eq!((line.state, line.version), (PackageState::Manual, None));
            assert!(!open);
        }
        // Without usable rules, the word of the person is all there is.
        let wanted = manifest(vec![package("glow", PackageKind::Manual)]);
        assert_eq!(actions(&wanted, &confirmed), []);
    }
}
