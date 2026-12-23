//! Diagnostics are a closed vocabulary. In particular there is no field
//! for formatted messages, arguments, URLs, paths or arbitrary metadata.

use serde::{Deserialize, Serialize};

pub const BATCH: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Component {
    Server,
    Agent,
    Updater,
    Session,
    Window,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Debug,
    Info,
    Warn,
    Error,
}

/// Stable tracing event names. An older collector can still locate a new
/// call site using component, build and line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    AdminCreated,
    AdminKeyCreated,
    AdminKeyMismatch,
    AdminKeyRegistered,
    AdminKeyRestored,
    AutostartFailed,
    BackupFailed,
    BackupLost,
    BackupMade,
    BackupRefused,
    BackupRestored,
    BackupStored,
    BridgeCheckFailed,
    BridgeCheckFinished,
    BridgeCheckStarted,
    CatalogFailed,
    ClipsReplaced,
    CommandFailed,
    Connected,
    ConnectionClosed,
    ConnectionFailed,
    ConsolidationWaiting,
    DatabaseFailed,
    DepotFailed,
    Disconnected,
    DownloadFailed,
    DownloadFinished,
    DownloadStarted,
    Enrolled,
    Enrolling,
    EnrollmentFailed,
    EnrollmentLoaded,
    EnrollmentRefused,
    EnrollmentSaveFailed,
    FileDamaged,
    FileInPlace,
    FileInPlaceFailed,
    FilePublished,
    FileRepaired,
    FilesChecked,
    FilesConsolidated,
    HandshakeFailed,
    InterfaceError,
    UnhandledRejection,
    HelloFailed,
    InternalError,
    InvitationCreated,
    InvitationRevoked,
    LibraryAvailable,
    LibraryJoined,
    LibraryNotSelected,
    LibraryPasswordFailed,
    LibraryPasswordSent,
    Listening,
    LocalListenerFailed,
    LocalRequestFailed,
    LocalTransferFailed,
    Login,
    LoginRefused,
    LoopbackAdded,
    MachineKeyMissing,
    MachineRevoked,
    ManifestAccepted,
    ManifestAvailable,
    ManifestFetchFailed,
    ManifestPublished,
    ManifestRefused,
    ManualConfirmed,
    PackageDelayed,
    PackageDeliveryFailed,
    PackageDeliveryRefused,
    PackageFailed,
    PackageFileDeleted,
    PackageFound,
    PackageInstalled,
    PackageInstalling,
    PackageMismatch,
    PackageRemoved,
    PackageRetained,
    PackageStored,
    Panic,
    PeerFailed,
    PeerRefused,
    ProjectConflict,
    ProjectFileRestored,
    ProjectFileRetired,
    ProjectFileReturned,
    ProjectRenamed,
    ProjectSyncFailed,
    ProjectSynced,
    PublicUrlLearned,
    RelayAccessFailed,
    RelayConnectionFailed,
    RelayFailed,
    RelayRefused,
    RelayStreamFailed,
    RelayUpgradeFailed,
    RecoveryCodesRenewed,
    ReleaseMissing,
    RenderConsentChanged,
    RenderJobAsked,
    RenderJobCancelled,
    RenderJobFailed,
    RenderJobFinished,
    RenderJobRefused,
    RenderJobReturned,
    RenderJobTaken,
    RenderQueueFailed,
    RenderWaiting,
    RendersPublished,
    ReplacementStopped,
    ReportFailed,
    ResolveDetected,
    ResolveInstallFailed,
    ResolveInstalled,
    ResolveInstallerDelayed,
    ResolveInstallerDownloading,
    ResolveInstallerOpened,
    ResolveInstallerReady,
    ResolveInstallerRemoved,
    ResolveInstalling,
    ResolveMissing,
    ResolvePreferencesManual,
    ResolvePreferencesWaiting,
    ResolvePreferencesWritten,
    ResolveProjectBlocked,
    ResolveProjectDuplicate,
    ResolveProjectForgotten,
    ResolveProjectOpened,
    ResolveSettingRefused,
    ResolveStartFailed,
    ResolveStarted,
    RestartFailed,
    Restarting,
    RollbackFailed,
    RollingBack,
    RushesCopied,
    RushesNotCopied,
    SecondFactorDisabled,
    SecondFactorEnabled,
    ServerKeyCreated,
    ServiceStartFailed,
    ServiceStopFailed,
    SessionLookupFailed,
    SessionMissing,
    SessionRunning,
    SetupCleanupFailed,
    SetupRequired,
    SignalFailed,
    Started,
    Stopped,
    StoppedOnError,
    Stopping,
    StorageFailed,
    SyncFailed,
    TransferUnavailable,
    TrayStartFailed,
    TrayUnavailable,
    TunnelClosed,
    TunnelFailed,
    TunnelOpened,
    TunnelPortTaken,
    TunnelRefused,
    UnknownMachine,
    UpdateApplying,
    UpdateAvailable,
    UpdateCheckFailed,
    UpdateDownloading,
    UpdateFailed,
    UpdateFinished,
    UpdateInstalled,
    UpdateInstalling,
    UpdateRecordFailed,
    UpdateRefused,
    UpdateStartFailed,
    UpdateWaiting,
    UploadFinished,
    UploadStarted,
    UploadsPaused,
    UploadsResumed,
    UrlLearningFailed,
    VolumeFailed,
    VolumeReady,
    WaitingForInvite,
    WindowOpened,
    WindowStartFailed,
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fault {
    AgentMissing,
    AgentUnreachable,
    BadManifest,
    BadRecoveryCode,
    BadServer,
    Declined,
    InstallFailed,
    InvalidInvite,
    InviteUnknown,
    InviteUsed,
    InviteRevoked,
    InviteExpired,
    InviteObsolete,
    MachineKeyKnown,
    ServerUnreachable,
    BadAnswer,
    BadSignature,
    Older,
    Keychain,
    NoAdminKey,
    NoPendingKey,
    NoPendingManifest,
    Network,
    Missing,
    HashMismatch,
    Conflict,
    OtherVersion,
    Partial,
    Restart,
    Space,
    Unreadable,
    DatabaseUnreachable,
    Archive,
    Font,
    Installer,
    Interrupted,
    Killed,
    Timeout,
    Unsupported,
    Io,
    State,
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    pub component: Component,
    pub level: Level,
    pub code: Code,
    pub line: u32,
    pub at_ms: i64,
    pub build: [u32; 3],
    pub run: u32,
    pub seq: u32,
    pub dropped: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fault: Option<Fault>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elapsed_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relayed: Option<bool>,
    /// Short numeric tag to correlate operations without publishing names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<u32>,
}

pub fn item_tag(bytes: &[u8]) -> u32 {
    let [a, b, c, d, ..] = *blake3::hash(bytes).as_bytes();
    u32::from_be_bytes([a, b, c, d])
}

pub fn build(version: &str) -> Option<[u32; 3]> {
    let mut parts = version.split('.');
    let values = [
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    ];
    parts.next().is_none().then_some(values)
}

pub fn classify<T: serde::de::DeserializeOwned>(name: &str) -> Option<T> {
    T::deserialize(serde::de::value::StrDeserializer::<serde::de::value::Error>::new(name)).ok()
}

/// The web admin and Tauri send only the kind and location of uncaught
/// failures. No JavaScript error object, URL or rejection value is accepted.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InterfaceError {
    pub rejection: bool,
    pub line: u32,
    pub column: u32,
}
