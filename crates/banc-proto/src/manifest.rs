//! The manifest: what every workstation of the team must have.
//!
//! The admin's application signs it with the admin key, which never leaves
//! the admin's workstation. The server stores and relays it without being
//! able to change it: an agent reads nothing of a manifest before checking
//! its signature against the key recorded at enrollment.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::detect::{self, DetectEntry};
use crate::keys::{self, PublicKey, SecretKey, Sig};
use crate::machine::Os;
use crate::text;

/// Domain of the manifest signature.
const MANIFEST_DOMAIN: &str = "banc/manifest/1";
/// Domain of the request that reads the draft with the admin key.
const DRAFT_DOMAIN: &str = "banc/manifest-draft/1";
/// How far a draft request's clock may be from the server's, in seconds.
const DRAFT_REQUEST_SKEW: u64 = 300;
/// Where the application reads the draft, with the admin key.
pub const DRAFT_PATH: &str = "/api/v1/manifest/draft";
/// Where the application publishes a signed manifest.
pub const PUBLISH_PATH: &str = "/api/v1/manifest";
/// Longest package identifier or version text.
const MAX_NAME: usize = 64;
/// Architectures a package can be built for.
const ARCHES: [&str; 2] = ["x86_64", "aarch64"];
/// Most packages in a manifest: a workstation's report must fit in one
/// control frame.
pub const MAX_PACKAGES: usize = 100;
/// Longest file name of a build.
const MAX_FILE_NAME: usize = 128;
/// Longest instructions of a manual package, in bytes.
pub const MAX_INSTRUCTIONS: usize = 300;
/// Most arguments of an installer, and the longest one.
const MAX_ARGS: usize = 16;
const MAX_ARG: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ManifestError {
    #[error("the manifest signature is not valid")]
    BadSignature,
    #[error("malformed manifest: {0}")]
    Malformed(String),
    #[error("manifest version {found} is older than version {current}, already applied")]
    Older { found: u64, current: u64 },
}

fn malformed<T>(message: impl Into<String>) -> Result<T, ManifestError> {
    Err(ManifestError::Malformed(message.into()))
}

/// How a package gets onto a workstation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PackageKind {
    Copy,
    Pkg,
    Msi,
    Exe,
    Deb,
    Rpm,
    Run,
    Font,
    /// Installed by a person, following the admin's instructions.
    Manual,
}

impl PackageKind {
    /// Whether this kind of installer exists on `os`.
    pub fn runs_on(self, os: Os) -> bool {
        match self {
            Self::Copy | Self::Font | Self::Manual => true,
            Self::Pkg => os == Os::Macos,
            Self::Msi | Self::Exe => os == Os::Windows,
            Self::Deb | Self::Rpm | Self::Run => os == Os::Linux,
        }
    }
}

/// Where a `copy` package goes. Each OS has its own folder for each place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// OFX plugins (`.ofx.bundle`).
    Ofx,
    Lut,
    /// Fusion templates and macros, for every user of the workstation.
    FusionTemplates,
    /// Resolve scripts, for every user of the workstation.
    Scripts,
}

/// The file of a build, identified by its content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageFile {
    /// BLAKE3 of the content, in hexadecimal.
    pub blake3: String,
    pub size: u64,
    /// Name given to the file on the workstation. A `.zip` is unpacked by
    /// `copy` and `font`.
    pub name: String,
}

/// One variant of a package, for an OS and possibly an architecture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageBuild {
    pub os: Os,
    /// `x86_64` or `aarch64`. `None`: any architecture of this OS.
    #[serde(default)]
    pub arch: Option<String>,
    pub kind: PackageKind,
    /// `None` only for a manual package.
    #[serde(default)]
    pub file: Option<PackageFile>,
    /// Where a `copy` package goes.
    #[serde(default)]
    pub place: Option<Place>,
    /// Arguments of an `exe` or `run` installer, for a silent installation.
    #[serde(default)]
    pub args: Vec<String>,
    /// What a person has to do, for a `manual` package.
    #[serde(default)]
    pub instructions: Option<String>,
    /// How to recognize this package when someone else installed it. Left
    /// out when empty, as in the manifests from before these rules.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub detect: Vec<DetectEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Package {
    pub id: String,
    pub version: String,
    /// A required package is installed on every workstation.
    pub required: bool,
    pub builds: Vec<PackageBuild>,
}

impl Package {
    /// The build for this machine: its exact architecture first, then a
    /// build for any architecture.
    pub fn build_for(&self, os: Os, arch: &str) -> Option<&PackageBuild> {
        build_for(&self.builds, os, arch)
    }

    fn check(&self) -> Result<(), ManifestError> {
        let id = &self.id;
        if !is_package_id(id) {
            return malformed(format!("package id `{id}`"));
        }
        if self.version.is_empty() || self.version.len() > MAX_NAME {
            return malformed(format!("version of package `{id}`"));
        }
        if self.builds.is_empty() {
            return malformed(format!("package `{id}` has no build"));
        }
        let mut seen = HashSet::new();
        for build in &self.builds {
            if !seen.insert((build.os, build.arch.as_deref())) {
                return malformed(format!("package `{id}` has the same build twice"));
            }
            check_build(id, build)?;
        }
        Ok(())
    }
}

fn build_for<'a>(builds: &'a [PackageBuild], os: Os, arch: &str) -> Option<&'a PackageBuild> {
    let of_os = || builds.iter().filter(|build| build.os == os);
    of_os()
        .find(|build| build.arch.as_deref() == Some(arch))
        .or_else(|| of_os().find(|build| build.arch.is_none()))
}

fn check_build(id: &str, build: &PackageBuild) -> Result<(), ManifestError> {
    if !build.kind.runs_on(build.os) {
        return malformed(format!(
            "package `{id}`: {:?} does not exist on {}",
            build.kind, build.os
        ));
    }
    if let Some(arch) = &build.arch {
        if !ARCHES.contains(&arch.as_str()) {
            return malformed(format!("package `{id}`: architecture `{arch}`"));
        }
    }
    if build.place.is_some() != (build.kind == PackageKind::Copy) {
        return malformed(format!("package `{id}`: place"));
    }
    let takes_args = matches!(build.kind, PackageKind::Exe | PackageKind::Run);
    let args_valid = build.args.len() <= MAX_ARGS
        && build
            .args
            .iter()
            .all(|arg| arg.len() <= MAX_ARG && !arg.contains('\0'));
    if !args_valid || (!takes_args && !build.args.is_empty()) {
        return malformed(format!("package `{id}`: arguments"));
    }
    let manual = build.kind == PackageKind::Manual;
    let instructions_valid = build
        .instructions
        .as_ref()
        .is_some_and(|text| !text.trim().is_empty() && text.len() <= MAX_INSTRUCTIONS);
    if manual != instructions_valid || (!manual && build.instructions.is_some()) {
        return malformed(format!("package `{id}`: instructions"));
    }
    match &build.file {
        Some(_) if manual => malformed(format!("package `{id}`: a manual package has no file")),
        Some(file) if text::hex_exact::<32>(&file.blake3).is_none() => {
            malformed(format!("package `{id}`: file hash"))
        }
        Some(file) if !is_file_name(&file.name) => malformed(format!("package `{id}`: file name")),
        None if !manual => malformed(format!("package `{id}`: file missing")),
        _ => Ok(()),
    }
}

/// A plain file name: it can never lead out of the folder it is written to.
pub fn is_file_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_FILE_NAME
        && !name.starts_with('.')
        && !name.ends_with(['.', ' '])
        && !name.chars().any(|c| {
            c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        })
}

/// Lowercase letters, digits and dashes.
fn is_package_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_NAME
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// The Resolve version every workstation must run, and how to get there.
///
/// Agents from before the installers skip the fields they do not know. A
/// version to switch to at a later date is therefore in a field of its own,
/// [`Manifest::resolve_next`]: an agent that skipped a date written here
/// would install at once.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequiredResolve {
    /// `21.1` accepts every `21.1.x`, `21.1.2` only that one.
    pub version: String,
    /// The installer of each system, uploaded by the admin. Empty: everyone
    /// installs Resolve by hand.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub builds: Vec<PackageBuild>,
    /// The admin wants this version even where a newer one is installed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_downgrade: bool,
}

impl RequiredResolve {
    /// The installer for this machine.
    pub fn build_for(&self, os: Os, arch: &str) -> Option<&PackageBuild> {
        build_for(&self.builds, os, arch)
    }

    /// Whether reaching the required version means going back. A version
    /// that cannot be read counts as newer: Banc then leaves it alone.
    pub fn is_older_than(&self, installed: &str) -> bool {
        let numbers = |text: &str| -> Option<Vec<u32>> {
            text.split('.').map(|part| part.parse().ok()).collect()
        };
        match (numbers(&self.version), numbers(installed)) {
            (Some(wanted), Some(mut found)) => {
                // `21.1` is no step back from `21.1.3`.
                found.resize(wanted.len(), 0);
                wanted < found
            }
            _ => true,
        }
    }

    /// Whether the installed version is the required one. A number missing
    /// from the installed version counts as 0.
    pub fn accepts(&self, installed: &str) -> bool {
        same_numbers(&self.version, installed)
    }

    /// Whether one of the two versions covers the other: going from one to
    /// the other is no change of version.
    pub fn same_as(&self, other: &Self) -> bool {
        self.accepts(&other.version) || other.accepts(&self.version)
    }

    fn check(&self) -> Result<(), ManifestError> {
        let parts: Vec<_> = self.version.split('.').collect();
        let valid = (2..=3).contains(&parts.len())
            && parts
                .iter()
                .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()));
        if !valid {
            return malformed(format!("Resolve version `{}`", self.version));
        }
        let mut seen = HashSet::new();
        for build in &self.builds {
            if !seen.insert((build.os, build.arch.as_deref())) {
                return malformed("Resolve has the same installer twice");
            }
            check_build("resolve", build)?;
            let named = build.file.as_ref().is_some_and(|file| {
                is_installer_name(build.kind, &file.name) || has_extension(&file.name, "zip")
            });
            let installs = !installer_extensions(build.kind).is_empty();
            if !installs || !named || !build.detect.is_empty() {
                return malformed("installer of Resolve");
            }
        }
        Ok(())
    }
}

/// How a Resolve installer of this kind is named. Blackmagic Design puts the
/// `.pkg` of macOS in a disk image. Empty: this kind cannot install Resolve.
fn installer_extensions(kind: PackageKind) -> &'static [&'static str] {
    match kind {
        PackageKind::Pkg => &["dmg", "pkg"],
        PackageKind::Msi => &["msi"],
        PackageKind::Exe => &["exe"],
        PackageKind::Run => &["run"],
        _ => &[],
    }
}

/// Whether this is the name of a Resolve installer of this kind.
pub fn is_installer_name(kind: PackageKind, name: &str) -> bool {
    installer_extensions(kind)
        .iter()
        .any(|extension| has_extension(name, extension))
}

fn has_extension(name: &str, extension: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(stem, found)| !stem.is_empty() && found.eq_ignore_ascii_case(extension))
}

/// Whether `found` starts with every number of `wanted`, 0 when it has less.
pub(crate) fn same_numbers(wanted: &str, found: &str) -> bool {
    let mut found = found.split('.');
    wanted
        .split('.')
        .all(|part| same_number(part, found.next().unwrap_or("0")))
}

fn same_number(a: &str, b: &str) -> bool {
    a.trim_start_matches('0') == b.trim_start_matches('0')
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// Grows with every publication.
    pub version: u64,
    /// `None`: the team has not chosen a version yet.
    #[serde(default)]
    pub resolve: Option<RequiredResolve>,
    /// The version that replaces `resolve`, and from when on. An agent from
    /// before this field stays on `resolve`: it never installs the next
    /// version early, and the server keeps it away from the shared library
    /// once the others have switched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolve_next: Option<NextResolve>,
    pub packages: Vec<Package>,
    #[serde(default, skip_serializing_if = "Limits::is_default")]
    pub limits: Limits,
}

/// A change of version prepared in advance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NextResolve {
    /// Unix time. No workstation installs this version before, whatever the
    /// server says. The server may hold it back for longer.
    pub at: i64,
    pub resolve: RequiredResolve,
}

/// What Banc does by itself, and from where on it asks. An older agent does
/// not read them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    /// Files brought into a project by consolidation, in GB. `None`:
    /// [`Limits::CONSOLIDATION_GB`]. With 0, it always asks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consolidation_ask_above_gb: Option<u32>,
    /// Workstations free by themselves the projects that are archived, with
    /// the same proofs as when a person asks. The server says which project
    /// is archived: only the admin key says that it may have this effect.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub free_archived: bool,
}

impl Limits {
    pub const CONSOLIDATION_GB: u32 = 5;

    fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// In bytes.
    pub fn consolidation_ask_above(&self) -> u64 {
        let gb = self.consolidation_ask_above_gb;
        u64::from(gb.unwrap_or(Self::CONSOLIDATION_GB)) * 1_000_000_000
    }
}

impl Manifest {
    /// The version of Resolve in force, then the next one.
    pub fn resolves(&self) -> impl Iterator<Item = &RequiredResolve> {
        let next = self.resolve_next.iter().map(|next| &next.resolve);
        self.resolve.iter().chain(next)
    }

    /// Every file the workstations may ask for.
    pub fn files(&self) -> impl Iterator<Item = &PackageFile> {
        self.packages
            .iter()
            .flat_map(|package| &package.builds)
            .chain(self.resolves().flat_map(|resolve| &resolve.builds))
            .filter_map(|build| build.file.as_ref())
    }

    /// Whether the manifest can be signed.
    pub fn check(&self) -> Result<(), ManifestError> {
        self.check_to_apply()?;
        for package in &self.packages {
            for build in &package.builds {
                if !detect::check_rules(build.os, &build.detect) {
                    return malformed(format!("package `{}`: detection rules", package.id));
                }
            }
        }
        Ok(())
    }

    /// Whether a signed manifest can be applied. A detection rule that this
    /// version does not understand, or finds wrong, is no reason to refuse
    /// the rest: its package is handled as if it had none.
    fn check_to_apply(&self) -> Result<(), ManifestError> {
        if self.version == 0 {
            return malformed("version 0");
        }
        if self.packages.len() > MAX_PACKAGES {
            return malformed("too many packages");
        }
        if let Some(resolve) = &self.resolve {
            resolve.check()?;
        }
        if let Some(next) = &self.resolve_next {
            next.resolve.check()?;
            let changes = self
                .resolve
                .as_ref()
                .is_some_and(|now| !now.same_as(&next.resolve));
            if !changes || next.at <= 0 {
                return malformed("the next version of Resolve");
            }
        }
        let mut ids = HashSet::new();
        for package in &self.packages {
            package.check()?;
            if !ids.insert(package.id.as_str()) {
                return malformed(format!("package `{}` listed twice", package.id));
            }
        }
        Ok(())
    }
}

/// Asks the server for the draft. The admin key proves who is asking, so the
/// application needs no password.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftRequest {
    /// Unix time of the request.
    pub at: i64,
    pub signature: Sig,
}

impl DraftRequest {
    pub fn signed(admin_key: &SecretKey, at: i64) -> Self {
        Self {
            at,
            signature: keys::sign(admin_key, DRAFT_DOMAIN, at.to_string().as_bytes()),
        }
    }

    /// Signed by this key, and recent: an old request cannot be sent again.
    pub fn is_valid(&self, admin_key: &PublicKey, now: i64) -> bool {
        self.at.abs_diff(now) <= DRAFT_REQUEST_SKEW
            && keys::verify(
                admin_key,
                DRAFT_DOMAIN,
                self.at.to_string().as_bytes(),
                &self.signature,
            )
    }
}

/// A manifest as it travels: the exact bytes that were signed, and the
/// signature.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedManifest {
    pub payload: String,
    pub signature: Sig,
}

impl SignedManifest {
    pub fn sign(admin_key: &SecretKey, manifest: &Manifest) -> Result<Self, ManifestError> {
        manifest.check()?;
        let payload = serde_json::to_string(manifest)
            .map_err(|error| ManifestError::Malformed(error.to_string()))?;
        let signature = keys::sign(admin_key, MANIFEST_DOMAIN, payload.as_bytes());
        Ok(Self { payload, signature })
    }

    /// The manifest, once its signature has been checked against the team's
    /// admin key. `current` is the version already applied here: an older
    /// manifest is refused, so that a server cannot bring one back.
    pub fn open(
        &self,
        admin_key: &PublicKey,
        current: Option<u64>,
    ) -> Result<Manifest, ManifestError> {
        if !keys::verify(
            admin_key,
            MANIFEST_DOMAIN,
            self.payload.as_bytes(),
            &self.signature,
        ) {
            return Err(ManifestError::BadSignature);
        }
        let manifest: Manifest = serde_json::from_str(&self.payload)
            .map_err(|error| ManifestError::Malformed(error.to_string()))?;
        manifest.check_to_apply()?;
        match current {
            Some(current) if manifest.version < current => Err(ManifestError::Older {
                found: manifest.version,
                current,
            }),
            _ => Ok(manifest),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(seed: u8) -> SecretKey {
        SecretKey::from_bytes(&[seed; 32])
    }

    fn file() -> Option<PackageFile> {
        Some(PackageFile {
            blake3: "ab".repeat(32),
            size: 10,
            name: "plugin.zip".to_owned(),
        })
    }

    fn build(os: Os, arch: Option<&str>, kind: PackageKind) -> PackageBuild {
        let manual = kind == PackageKind::Manual;
        PackageBuild {
            os,
            arch: arch.map(str::to_owned),
            kind,
            file: if manual { None } else { file() },
            place: (kind == PackageKind::Copy).then_some(Place::Ofx),
            args: Vec::new(),
            instructions: manual.then(|| "Ask the admin for the licence.".to_owned()),
            detect: Vec::new(),
        }
    }

    fn package(id: &str, builds: Vec<PackageBuild>) -> Package {
        Package {
            id: id.to_owned(),
            version: "1.0".to_owned(),
            required: true,
            builds,
        }
    }

    fn manifest(packages: Vec<Package>) -> Manifest {
        Manifest {
            version: 12,
            resolve: Some(RequiredResolve {
                version: "21.1".to_owned(),
                ..RequiredResolve::default()
            }),
            resolve_next: None,
            packages,
            limits: Limits::default(),
        }
    }

    fn font() -> Package {
        package(
            "font-inter",
            vec![build(Os::Macos, None, PackageKind::Font)],
        )
    }

    fn is_malformed(manifest: &Manifest) -> bool {
        matches!(
            SignedManifest::sign(&key(1), manifest),
            Err(ManifestError::Malformed(_))
        )
    }

    #[test]
    fn signed_round_trip() {
        let manifest = manifest(vec![font()]);
        let signed = SignedManifest::sign(&key(1), &manifest).unwrap();
        let json = serde_json::to_string(&signed).unwrap();
        let read: SignedManifest = serde_json::from_str(&json).unwrap();
        assert_eq!(read.open(&key(1).public(), None).unwrap(), manifest);
    }

    #[test]
    fn limits_that_nobody_set_are_not_written() {
        let mut manifest = manifest(Vec::new());
        assert_eq!(manifest.limits.consolidation_ask_above(), 5_000_000_000);
        let json = serde_json::to_string(&manifest).unwrap();
        assert!(!json.contains("limits"), "as before they existed");
        assert_eq!(serde_json::from_str::<Manifest>(&json).unwrap(), manifest);
        manifest.limits.consolidation_ask_above_gb = Some(0);
        let json = serde_json::to_string(&manifest).unwrap();
        let read: Manifest = serde_json::from_str(&json).unwrap();
        assert_eq!(read.limits.consolidation_ask_above(), 0);
        assert!(!json.contains("free_archived") && !read.limits.free_archived);
        manifest.limits = Limits {
            free_archived: true,
            ..Limits::default()
        };
        let json = serde_json::to_string(&manifest).unwrap();
        assert_eq!(serde_json::from_str::<Manifest>(&json).unwrap(), manifest);
    }

    #[test]
    fn a_manifest_changed_on_the_server_is_refused() {
        let mut signed = SignedManifest::sign(&key(1), &manifest(vec![font()])).unwrap();
        signed.payload = signed.payload.replace("font-inter", "font-evil");
        assert_eq!(
            signed.open(&key(1).public(), None),
            Err(ManifestError::BadSignature)
        );
    }

    #[test]
    fn another_key_is_refused() {
        let signed = SignedManifest::sign(&key(1), &manifest(vec![font()])).unwrap();
        assert_eq!(
            signed.open(&key(2).public(), None),
            Err(ManifestError::BadSignature)
        );
    }

    #[test]
    fn a_signature_for_another_purpose_is_refused() {
        let payload = serde_json::to_string(&manifest(vec![font()])).unwrap();
        let signed = SignedManifest {
            signature: keys::sign(&key(1), "banc/update/1", payload.as_bytes()),
            payload,
        };
        assert_eq!(
            signed.open(&key(1).public(), None),
            Err(ManifestError::BadSignature)
        );
    }

    #[test]
    fn an_older_manifest_is_refused() {
        let signed = SignedManifest::sign(&key(1), &manifest(vec![font()])).unwrap();
        let public = key(1).public();
        assert!(signed.open(&public, Some(11)).is_ok());
        assert!(signed.open(&public, Some(12)).is_ok(), "delivered again");
        assert_eq!(
            signed.open(&public, Some(13)),
            Err(ManifestError::Older {
                found: 12,
                current: 13
            })
        );
    }

    #[test]
    fn a_well_signed_but_malformed_manifest_is_refused() {
        let mut bad = manifest(vec![font()]);
        bad.packages[0].id = "../evil".to_owned();
        let payload = serde_json::to_string(&bad).unwrap();
        let signed = SignedManifest {
            signature: keys::sign(&key(1), MANIFEST_DOMAIN, payload.as_bytes()),
            payload,
        };
        assert!(matches!(
            signed.open(&key(1).public(), None),
            Err(ManifestError::Malformed(_))
        ));
    }

    fn next(version: &str, at: i64) -> Option<NextResolve> {
        Some(NextResolve {
            at,
            resolve: RequiredResolve {
                version: version.to_owned(),
                ..RequiredResolve::default()
            },
        })
    }

    #[test]
    fn a_next_version_must_change_something() {
        let mut dated = manifest(vec![]);
        dated.resolve_next = next("21.2", 1_800_000_000);
        assert!(SignedManifest::sign(&key(1), &dated).is_ok());
        for same in ["21.1", "21.1.4", "latest"] {
            dated.resolve_next = next(same, 1_800_000_000);
            assert!(is_malformed(&dated), "{same}");
        }
        dated.resolve_next = next("21.2", 0);
        assert!(is_malformed(&dated), "no date");
        dated.resolve_next = next("21.2", 1);
        dated.resolve = None;
        assert!(is_malformed(&dated), "nothing to change from");
    }

    #[test]
    fn the_installers_of_the_next_version_are_files_of_the_manifest() {
        let mut dated = manifest(vec![]);
        dated.resolve_next = next("21.2", 1);
        dated.resolve_next.as_mut().unwrap().resolve.builds = vec![PackageBuild {
            file: Some(PackageFile {
                blake3: "cd".repeat(32),
                size: 1,
                name: "Resolve.zip".to_owned(),
            }),
            ..build(Os::Linux, None, PackageKind::Run)
        }];
        assert!(dated.check().is_ok());
        assert_eq!(dated.files().count(), 1);
    }

    /// The structures of the last agents without a dated change.
    mod v0_36 {
        #[derive(serde::Deserialize)]
        pub struct Manifest {
            pub version: u64,
            #[serde(default)]
            pub resolve: Option<RequiredResolve>,
        }
        #[derive(serde::Deserialize)]
        pub struct RequiredResolve {
            pub version: String,
            #[serde(default)]
            pub builds: Vec<super::PackageBuild>,
        }
    }

    #[test]
    fn an_agent_from_before_the_next_version_stays_on_the_one_in_force() {
        let mut dated = manifest(vec![]);
        // Long past: the date plays no part in what it does.
        dated.resolve_next = next("21.2", 1);
        let signed = SignedManifest::sign(&key(1), &dated).unwrap();
        let old: v0_36::Manifest = serde_json::from_str(&signed.payload).unwrap();
        assert_eq!(old.version, 12);
        let resolve = old.resolve.unwrap();
        assert_eq!(resolve.version, "21.1", "never the next one by itself");
        assert!(resolve.builds.is_empty());
        // Without one, the payload is what it was.
        let json = serde_json::to_string(&manifest(vec![])).unwrap();
        assert!(!json.contains("resolve_next"), "{json}");
    }

    fn sign_text(payload: &str) -> SignedManifest {
        SignedManifest {
            signature: keys::sign(&key(1), MANIFEST_DOMAIN, payload.as_bytes()),
            payload: payload.to_owned(),
        }
    }

    /// The payload of 0.11, before the detection rules.
    const WITHOUT_RULES: &str = r#"{"version":7,"resolve":{"version":"21.1"},"packages":[{"id":"glow","version":"2.0","required":true,"builds":[{"os":"linux","arch":null,"kind":"manual","file":null,"place":null,"args":[],"instructions":"Ask."}]}]}"#;

    fn with_rules(rules: &str) -> String {
        let end = r#""instructions":"Ask."}"#;
        WITHOUT_RULES.replace(end, &format!(r#""instructions":"Ask.","detect":{rules}}}"#))
    }

    #[test]
    fn a_manifest_from_before_the_rules_reads_and_writes_the_same() {
        let manifest = sign_text(WITHOUT_RULES)
            .open(&key(1).public(), None)
            .unwrap();
        assert_eq!(manifest.packages[0].builds[0].detect, []);
        assert_eq!(serde_json::to_string(&manifest).unwrap(), WITHOUT_RULES);
    }

    /// The structures of 0.11, as its agents read a manifest.
    mod v0_11 {
        #[derive(serde::Deserialize)]
        pub struct Manifest {
            pub version: u64,
            pub packages: Vec<Package>,
        }
        #[derive(serde::Deserialize)]
        pub struct Package {
            pub id: String,
            pub builds: Vec<Build>,
        }
        #[derive(serde::Deserialize)]
        pub struct Build {
            pub kind: super::PackageKind,
            #[serde(default)]
            pub instructions: Option<String>,
        }
    }

    #[test]
    fn an_agent_from_before_the_rules_reads_a_manifest_that_has_some() {
        let payload = with_rules(r#"[{"type":"file_exists","path":"/opt/glow"}]"#);
        let manifest: Manifest = serde_json::from_str(&payload).unwrap();
        let signed = SignedManifest::sign(&key(1), &manifest).unwrap();
        // It checks the bytes it received, then skips what it does not know.
        assert!(keys::verify(
            &key(1).public(),
            MANIFEST_DOMAIN,
            signed.payload.as_bytes(),
            &signed.signature
        ));
        let old: v0_11::Manifest = serde_json::from_str(&signed.payload).unwrap();
        assert_eq!((old.version, old.packages[0].id.as_str()), (7, "glow"));
        let build = &old.packages[0].builds[0];
        assert_eq!(build.kind, PackageKind::Manual);
        assert_eq!(build.instructions.as_deref(), Some("Ask."));
    }

    #[test]
    fn a_rule_that_is_not_understood_is_applied_around_but_never_signed() {
        for rules in [
            r#"[{"type":"command","run":["x"]}]"#,
            r#"[{"type":"file_exists","path":"/opt/glow","sha":"x"}]"#,
            r#"[{"type":"file_exists","path":"../glow"}]"#,
            r#"[{"type":"registry","key":"SOFTWARE\\X","value":"V","version":"1"}]"#,
        ] {
            let signed = sign_text(&with_rules(rules));
            let manifest = signed.open(&key(1).public(), None).unwrap();
            assert_eq!(manifest.packages[0].id, "glow");
            assert!(is_malformed(&manifest), "{rules}");
        }
    }

    #[test]
    fn the_signature_covers_what_this_version_does_not_read() {
        let payload = WITHOUT_RULES.replace(r#""version":7"#, r#""version":7, "later":"a""#);
        let mut signed = sign_text(&payload);
        assert!(signed.open(&key(1).public(), None).is_ok());
        signed.payload = payload.replace(r#""later":"a""#, r#""later":"b""#);
        assert_eq!(
            signed.open(&key(1).public(), None),
            Err(ManifestError::BadSignature)
        );
        let mut rule = sign_text(&with_rules(r#"[{"type":"later","of":1}]"#));
        rule.payload = rule.payload.replace(r#""of":1"#, r#""of":2"#);
        assert_eq!(
            rule.open(&key(1).public(), None),
            Err(ManifestError::BadSignature)
        );
    }

    #[test]
    fn malformed_manifests() {
        let mut zero = manifest(vec![]);
        zero.version = 0;
        assert!(is_malformed(&zero));

        let mut resolve = manifest(vec![]);
        resolve.resolve = Some(RequiredResolve {
            version: "latest".to_owned(),
            ..RequiredResolve::default()
        });
        assert!(is_malformed(&resolve));

        assert!(is_malformed(&manifest(vec![font(), font()])), "same id");
        assert!(is_malformed(&manifest(vec![package("no-build", vec![])])));

        let mut version = font();
        version.version = String::new();
        assert!(is_malformed(&manifest(vec![version])));
    }

    #[test]
    fn malformed_builds() {
        let bad_builds = [
            vec![build(Os::Windows, None, PackageKind::Pkg)],
            vec![build(Os::Macos, None, PackageKind::Msi)],
            vec![build(Os::Macos, None, PackageKind::Deb)],
            vec![build(Os::Macos, Some("sparc"), PackageKind::Copy)],
            vec![
                build(Os::Macos, None, PackageKind::Copy),
                build(Os::Macos, None, PackageKind::Font),
            ],
            vec![PackageBuild {
                file: None,
                ..build(Os::Macos, None, PackageKind::Copy)
            }],
            vec![PackageBuild {
                file: Some(PackageFile {
                    blake3: "short".to_owned(),
                    size: 1,
                    name: "plugin.zip".to_owned(),
                }),
                ..build(Os::Macos, None, PackageKind::Copy)
            }],
            vec![PackageBuild {
                file: Some(PackageFile {
                    blake3: "ab".repeat(32),
                    size: 1,
                    name: "../../evil".to_owned(),
                }),
                ..build(Os::Macos, None, PackageKind::Copy)
            }],
            vec![PackageBuild {
                place: None,
                ..build(Os::Macos, None, PackageKind::Copy)
            }],
            vec![PackageBuild {
                place: Some(Place::Lut),
                ..build(Os::Macos, None, PackageKind::Font)
            }],
            vec![PackageBuild {
                args: vec!["/S".to_owned()],
                ..build(Os::Macos, None, PackageKind::Pkg)
            }],
            vec![PackageBuild {
                args: vec!["a\0b".to_owned()],
                ..build(Os::Windows, None, PackageKind::Exe)
            }],
            vec![PackageBuild {
                instructions: None,
                ..build(Os::Macos, None, PackageKind::Manual)
            }],
            vec![PackageBuild {
                instructions: Some("x".repeat(MAX_INSTRUCTIONS + 1)),
                ..build(Os::Macos, None, PackageKind::Manual)
            }],
            vec![PackageBuild {
                instructions: Some("Not for an installer".to_owned()),
                ..build(Os::Macos, None, PackageKind::Pkg)
            }],
            vec![PackageBuild {
                file: file(),
                ..build(Os::Macos, None, PackageKind::Manual)
            }],
        ];
        for builds in bad_builds {
            let manifest = manifest(vec![package("plugin", builds.clone())]);
            assert!(is_malformed(&manifest), "{builds:?}");
        }
    }

    #[test]
    fn a_manual_package_needs_no_file() {
        let manual = build(Os::Windows, None, PackageKind::Manual);
        let manifest = manifest(vec![package("licence", vec![manual])]);
        assert!(SignedManifest::sign(&key(1), &manifest).is_ok());
    }

    #[test]
    fn an_installer_takes_signed_arguments() {
        let silent = PackageBuild {
            args: vec!["/S".to_owned(), "/NORESTART".to_owned()],
            ..build(Os::Windows, None, PackageKind::Exe)
        };
        let manifest = manifest(vec![package("plugin", vec![silent])]);
        assert!(SignedManifest::sign(&key(1), &manifest).is_ok());
    }

    #[test]
    fn too_many_packages_are_refused() {
        let packages = (0..=MAX_PACKAGES)
            .map(|n| {
                package(
                    &format!("font-{n}"),
                    vec![build(Os::Macos, None, PackageKind::Font)],
                )
            })
            .collect();
        assert!(is_malformed(&manifest(packages)));
    }

    #[test]
    fn file_names_stay_in_their_folder() {
        for good in ["Inter-Regular.ttf", "Boris FX 2025.pkg", "plugin.ofx.zip"] {
            assert!(is_file_name(good), "{good}");
        }
        for bad in [
            "",
            ".",
            "..",
            ".hidden",
            "a/b",
            r"a\b",
            "C:evil",
            "a?",
            "trailing.",
            "trailing ",
            "new\nline",
        ] {
            assert!(!is_file_name(bad), "{bad}");
        }
        assert!(!is_file_name(&"a".repeat(MAX_FILE_NAME + 1)));
    }

    #[test]
    fn package_ids() {
        assert!(is_package_id("boris-continuum-2025"));
        for bad in ["", "Boris", "a b", "a/b", "a.b", &"a".repeat(65)] {
            assert!(!is_package_id(bad), "{bad}");
        }
    }

    #[test]
    fn the_exact_architecture_comes_first() {
        let plugin = package(
            "plugin",
            vec![
                build(Os::Macos, None, PackageKind::Copy),
                build(Os::Macos, Some("aarch64"), PackageKind::Pkg),
            ],
        );
        let kind = |os, arch| plugin.build_for(os, arch).map(|build| build.kind);
        assert_eq!(kind(Os::Macos, "aarch64"), Some(PackageKind::Pkg));
        assert_eq!(kind(Os::Macos, "x86_64"), Some(PackageKind::Copy));
        assert_eq!(kind(Os::Windows, "x86_64"), None);
    }

    #[test]
    fn resolve_versions() {
        let required = |version: &str| RequiredResolve {
            version: version.to_owned(),
            ..RequiredResolve::default()
        };
        assert!(required("21.1").accepts("21.1"));
        assert!(required("21.1").accepts("21.1.0"));
        assert!(required("21.1").accepts("21.1.3"));
        assert!(!required("21.1").accepts("21.0.4"));
        assert!(!required("21.1").accepts("21.10.0"));
        assert!(!required("21.1").accepts("22.1.0"));
        assert!(required("21.1.2").accepts("21.1.2"));
        assert!(!required("21.1.2").accepts("21.1.3"));
        assert!(!required("21.1.2").accepts("21.1"));
        assert!(required("21.1.0").accepts("21.1"));

        assert!(required("21.1").is_older_than("21.2"));
        assert!(required("21.1").is_older_than("22.0.1"));
        assert!(required("21.1.2").is_older_than("21.1.10"));
        assert!(!required("21.1").is_older_than("21.1.3"), "it fits");
        assert!(!required("21.1").is_older_than("20.9"));
        assert!(!required("21.1.2").is_older_than("21.1"));
        assert!(required("21.1").is_older_than("21.0b4"), "unreadable");
    }

    fn installer(os: Os, kind: PackageKind, name: &str) -> PackageBuild {
        PackageBuild {
            file: Some(PackageFile {
                blake3: "cd".repeat(32),
                size: 4_000_000_000,
                name: name.to_owned(),
            }),
            ..build(os, None, kind)
        }
    }

    fn with_installers(builds: Vec<PackageBuild>) -> Manifest {
        let mut manifest = manifest(vec![font()]);
        manifest.resolve = Some(RequiredResolve {
            version: "21.1".to_owned(),
            builds,
            allow_downgrade: false,
        });
        manifest
    }

    #[test]
    fn the_installers_of_resolve_are_signed_with_their_arguments() {
        let mut windows = installer(Os::Windows, PackageKind::Exe, "Resolve.zip");
        windows.args = vec!["/q".to_owned()];
        let mac = installer(Os::Macos, PackageKind::Pkg, "Resolve.DMG");
        let linux = installer(Os::Linux, PackageKind::Run, "Resolve.run");
        let manifest = with_installers(vec![windows.clone(), mac, linux]);
        let mut signed = SignedManifest::sign(&key(1), &manifest).unwrap();
        let read = signed.open(&key(1).public(), None).unwrap();
        let resolve = read.resolve.as_ref().unwrap();
        assert_eq!(resolve.build_for(Os::Windows, "x86_64"), Some(&windows));
        assert_eq!(read.files().count(), 4, "the font and the installers");
        signed.payload = signed.payload.replace("/q", "/x");
        assert_eq!(
            signed.open(&key(1).public(), None),
            Err(ManifestError::BadSignature)
        );
    }

    #[test]
    fn an_agent_from_before_the_installers_reads_the_version_only() {
        #[derive(Deserialize)]
        struct OldManifest {
            resolve: Option<OldResolve>,
            packages: Vec<Package>,
        }
        #[derive(Deserialize)]
        struct OldResolve {
            version: String,
        }
        let mut manifest = with_installers(vec![installer(Os::Linux, PackageKind::Run, "R.run")]);
        if let Some(resolve) = &mut manifest.resolve {
            resolve.allow_downgrade = true;
        }
        let signed = SignedManifest::sign(&key(1), &manifest).unwrap();
        let old: OldManifest = serde_json::from_str(&signed.payload).unwrap();
        assert_eq!(old.resolve.unwrap().version, "21.1");
        assert_eq!(old.packages, manifest.packages);
    }

    #[test]
    fn only_an_installer_can_install_resolve() {
        let run = || installer(Os::Linux, PackageKind::Run, "Resolve.run");
        assert!(!is_malformed(&with_installers(vec![run()])));
        for builds in [
            vec![run(), run()],
            vec![build(Os::Linux, None, PackageKind::Manual)],
            vec![installer(Os::Macos, PackageKind::Copy, "Resolve.zip")],
            vec![installer(Os::Linux, PackageKind::Deb, "Resolve.deb")],
            vec![installer(Os::Linux, PackageKind::Run, "Resolve.exe")],
            vec![installer(Os::Macos, PackageKind::Pkg, ".dmg")],
            vec![installer(Os::Macos, PackageKind::Exe, "Resolve.exe")],
            vec![PackageBuild {
                file: None,
                ..run()
            }],
        ] {
            let manifest = with_installers(builds);
            assert!(is_malformed(&manifest), "{manifest:?}");
        }
    }

    #[test]
    fn a_draft_request_is_tied_to_the_key_and_the_time() {
        let key = SecretKey::from_bytes(&[3; 32]);
        let request = DraftRequest::signed(&key, 1_000);
        assert!(request.is_valid(&key.public(), 1_000));
        assert!(request.is_valid(&key.public(), 1_300));
        assert!(!request.is_valid(&key.public(), 1_301), "too old");
        assert!(!request.is_valid(&key.public(), 699), "from the future");
        let other = SecretKey::from_bytes(&[4; 32]);
        assert!(!request.is_valid(&other.public(), 1_000));
        let moved = DraftRequest {
            at: 1_001,
            ..request
        };
        assert!(!moved.is_valid(&key.public(), 1_000), "the time is signed");
    }
}
