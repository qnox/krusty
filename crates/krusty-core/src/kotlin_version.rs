//! The Kotlin reference version krusty reproduces in this process.
//!
//! krusty supports every version listed in the `kotlin-versions` manifest at once, and the reference
//! compilers do not agree on everything a user can observe. kotlinc 2.4.20, for instance, rewords
//! a batch of diagnostics and reports NO_VALUE_FOR_PARAMETER at a different position than 2.4.10.
//! A behavior that differs between reference versions is a [`Quirk`]: its releases are recorded
//! once, in the quirk table, and code asks the compilation's profile ([`ReferenceProfile::has`]) instead
//! of comparing versions. Diagnostic wording lives in [`crate::diagnostic_wording`], keyed by version.
//!
//! The reference profile is a value, never process state: [`ReferenceProfile`] pairs the release a
//! compilation reproduces with its selected fixes, and travels with the compilation's language
//! features. Several compilations with different profiles can therefore run in one process,
//! concurrently. A driver chooses the release (a flag, [`REFERENCE_VERSION_VARIABLE`], or the newest
//! stable manifest entry) and builds the profile once. A pre-release stays supported, but it is not
//! the default.
//!
//! A compilation reproduces its release's defects and platform behaviors too, unless it asks
//! krusty to fix them ([`QuirkFixes`]: `-Xfix-kotlinc-defects`, `-Xjvm-platform-behavior`).

use std::fmt;
use std::path::PathBuf;

mod quirk_directives;
mod quirks;

use quirks::Quirks;
pub use quirks::{
    KotlincPlatform, Quirk, QuirkFixes, QuirkKind, FIX_KOTLINC_DEFECTS, JVM_PLATFORM_BEHAVIOR,
};

/// Where a release sits before its stable `major.minor.patch`.
///
/// `Beta(1)` is `-Beta1`, `Rc(0)` is a bare `-RC`, and `Rc(2)` is `-RC2`. Ordering is beta, then
/// release candidate, then the stable release of the same numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum PreRelease {
    Beta(u16),
    Rc(u16),
    Stable,
}

/// A Kotlin release identity, `major.minor.patch` with an optional `-BetaN`, `-RC`, or `-RCN`.
///
/// The qualifier is part of the identity: `2.5.0-RC` is not `2.5.0`. A pre-release precedes the
/// stable release of the same numbers, and the numbers themselves order numerically, so `2.4.21` is
/// older than `2.5.0-Beta1` and `2.10.0` is newer than `2.9.9`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KotlinVersion {
    pub major: u16,
    pub minor: u16,
    pub patch: u16,
    pre: PreRelease,
}

impl KotlinVersion {
    /// Kotlin 2.5.0, the release a quirk fixed in 2.5 is bounded by.
    pub const V2_5_0: Self = Self::new(2, 5, 0);
    pub const V2_4_21: Self = Self::new(2, 4, 21);

    /// Whether this is a pre-release (`-BetaN`, `-RC`, `-RCN`) rather than a stable release.
    pub const fn is_pre_release(self) -> bool {
        !matches!(self.pre, PreRelease::Stable)
    }

    pub const fn new(major: u16, minor: u16, patch: u16) -> Self {
        Self {
            major,
            minor,
            patch,
            pre: PreRelease::Stable,
        }
    }

    /// Parse `major.minor.patch`, or the same with `-BetaN`, `-RC`, or `-RCN`.
    ///
    /// `N` is a positive integer without a leading zero. A missing part, an extra numeric part, or
    /// any other qualifier (`-SNAPSHOT`, `-dev`, `-release-N`) is `None`.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let (numbers, qualifier) = match text.split_once('-') {
            Some((numbers, qualifier)) => (numbers, Some(qualifier)),
            None => (text, None),
        };
        if numbers.is_empty() || qualifier.is_some_and(str::is_empty) {
            return None;
        }
        let mut parts = numbers.split('.');
        let version = Self {
            major: parts.next()?.parse().ok()?,
            minor: parts.next()?.parse().ok()?,
            patch: parts.next()?.parse().ok()?,
            pre: match qualifier {
                None => PreRelease::Stable,
                Some(qualifier) => parse_pre_release(qualifier)?,
            },
        };
        parts.next().is_none().then_some(version)
    }

    /// Every reference version the manifest lists, oldest first.
    pub fn supported() -> Vec<Self> {
        let mut versions: Vec<Self> = manifest_versions(include_str!("../../../kotlin-versions"));
        versions.sort();
        versions
    }

    /// Every release krusty holds recorded data for: the manifest's supported releases and the
    /// releases it lists as modeled. A modeled release has vendored tables ahead of the claim that
    /// krusty validates it; it is reachable through `LangFeatures::for_release` and the like, never
    /// through a flag, the environment or [`Self::supported`], so no compilation selects it by
    /// accident. Only the manifest says which releases these are.
    pub fn modeled() -> Vec<Self> {
        let manifest = include_str!("../../../kotlin-versions");
        let mut versions = manifest_versions(manifest);
        versions.extend(manifest_modeled_versions(manifest));
        versions.sort();
        versions.dedup();
        versions
    }

    /// The newest stable reference version the manifest lists: krusty's headline version, and the
    /// reference a compilation uses when nothing pins one.
    ///
    /// A pre-release sorts after every older stable release, so it can be last in [`Self::supported`]
    /// without becoming this version. `2.5.0-RC` stays supported and does not replace `2.4.21`.
    pub fn newest() -> Self {
        Self::supported()
            .into_iter()
            .rev()
            .find(|version| version.pre == PreRelease::Stable)
            .expect("the kotlin-versions manifest lists at least one stable reference version")
    }
}

impl fmt::Display for KotlinVersion {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{}.{}", self.major, self.minor, self.patch)?;
        match self.pre {
            PreRelease::Stable => Ok(()),
            PreRelease::Beta(number) => write!(formatter, "-Beta{number}"),
            PreRelease::Rc(0) => write!(formatter, "-RC"),
            PreRelease::Rc(number) => write!(formatter, "-RC{number}"),
        }
    }
}

/// The user-facing form of a version [`KotlinVersion::parse`] refuses.
const VERSION_FORM: &str =
    "major.minor.patch, major.minor.patch-BetaN, major.minor.patch-RC, or major.minor.patch-RCN";

fn parse_pre_release(qualifier: &str) -> Option<PreRelease> {
    if let Some(number) = qualifier.strip_prefix("Beta") {
        return Some(PreRelease::Beta(parse_pre_release_number(number)?));
    }
    if qualifier == "RC" {
        return Some(PreRelease::Rc(0));
    }
    if let Some(number) = qualifier.strip_prefix("RC") {
        return Some(PreRelease::Rc(parse_pre_release_number(number)?));
    }
    None
}

fn parse_pre_release_number(text: &str) -> Option<u16> {
    if text.is_empty() || text.starts_with('0') || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

fn manifest_versions(manifest: &str) -> Vec<KotlinVersion> {
    manifest
        .lines()
        .filter_map(|line| line.split('#').next()?.split_whitespace().next())
        .map(|version| {
            KotlinVersion::parse(version).unwrap_or_else(|| {
                panic!("invalid reference version {version:?} in kotlin-versions")
            })
        })
        .collect()
}

/// The releases a manifest lists as modeled: a `#modeled <version>` line. Every other reader of the
/// manifest skips a `#` line, so a modeled release is never mistaken for a supported one.
fn manifest_modeled_versions(manifest: &str) -> Vec<KotlinVersion> {
    manifest
        .lines()
        .filter_map(|line| line.strip_prefix("#modeled")?.split_whitespace().next())
        .map(|version| {
            KotlinVersion::parse(version).unwrap_or_else(|| {
                panic!("invalid modeled reference version {version:?} in kotlin-versions")
            })
        })
        .collect()
}

/// Data recorded from kotlinc releases (an argument table, a feature table), kept only where it
/// changes. Each record applies from its own release up to the next record, so a supported release
/// with nothing new reads its predecessor's record and adding a release to the manifest needs no
/// copy of unchanged data. The conformance tests compare every supported release's live kotlinc
/// output with the record it reads, so an inherited record cannot hide a change.
pub struct ReleaseRecords<T: 'static> {
    records: &'static [(KotlinVersion, T)],
}

impl<T> ReleaseRecords<T> {
    /// `records` in ascending release order.
    pub const fn new(records: &'static [(KotlinVersion, T)]) -> Self {
        Self { records }
    }

    /// The record a supported release reads; `None` for a release the manifest does not list.
    pub fn get(&self, version: KotlinVersion) -> Option<&'static T> {
        let records = self.records;
        if !KotlinVersion::modeled().contains(&version) {
            return None;
        }
        records
            .iter()
            .rev()
            .find(|(release, _)| *release <= version)
            .map(|(_, record)| record)
    }

    /// The release whose record `version` reads.
    pub fn recorded_release(&self, version: KotlinVersion) -> Option<KotlinVersion> {
        let records = self.records;
        self.get(version)?;
        records
            .iter()
            .rev()
            .map(|&(release, _)| release)
            .find(|release| *release <= version)
    }

    pub fn records(&self) -> &'static [(KotlinVersion, T)] {
        self.records
    }

    /// Every supported release reads a record, and every record belongs to a supported release, in
    /// ascending order.
    pub fn check(&self) -> Result<(), String> {
        let supported = KotlinVersion::modeled();
        if self.records.first().map(|&(release, _)| release) != supported.first().copied() {
            return Err(format!(
                "the first record must be the oldest supported release {}",
                supported[0]
            ));
        }
        if !self.records.windows(2).all(|pair| pair[0].0 < pair[1].0) {
            return Err("records are not in ascending release order".to_string());
        }
        match self
            .records
            .iter()
            .find(|(release, _)| !supported.contains(release))
        {
            Some((release, _)) => Err(format!("{release} is not in the kotlin-versions manifest")),
            None => Ok(()),
        }
    }
}

/// The committed per-release file `version` reads, with the inheritance of [`ReleaseRecords`]: its
/// own file when it has one, else the newest supported release below it that has one. `path_of`
/// names a release's file. `None` when no release at or below `version` has a file.
pub fn recorded_file(
    version: KotlinVersion,
    path_of: impl Fn(KotlinVersion) -> PathBuf,
) -> Option<PathBuf> {
    newest_file(version, true, path_of)
}

/// The file `version` would read if it had none of its own: the newest supported release below it
/// that has one. A release records its own file only where it differs from this one.
pub fn inherited_file(
    version: KotlinVersion,
    path_of: impl Fn(KotlinVersion) -> PathBuf,
) -> Option<PathBuf> {
    newest_file(version, false, path_of)
}

fn newest_file(
    version: KotlinVersion,
    inclusive: bool,
    path_of: impl Fn(KotlinVersion) -> PathBuf,
) -> Option<PathBuf> {
    KotlinVersion::supported()
        .into_iter()
        .rev()
        .filter(|release| *release < version || (inclusive && *release == version))
        .map(path_of)
        .find(|path| path.exists())
}

/// Refuse a release the manifest does not list: krusty makes no claim about it.
pub fn validate_release(version: KotlinVersion) -> Result<KotlinVersion, String> {
    let supported = KotlinVersion::supported();
    if supported.contains(&version) {
        Ok(version)
    } else {
        let listed: Vec<String> = supported.iter().map(ToString::to_string).collect();
        Err(format!(
            "unsupported Kotlin reference version {version}; supported: {}",
            listed.join(", ")
        ))
    }
}

/// The output shape of the compiler plugins a Kotlin release bundles, where releases differ. These
/// are the releases' own behaviour, not kotlinc defects, so they are not quirks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BundledPlugins {
    /// The Compose plugin creates each composable singleton in its property's getter on the first
    /// read (from the 2.5 family); before, in the `ComposableSingletons` class initializer.
    pub compose_singletons_in_getter: bool,
}

/// What one compilation reproduces of kotlinc: its reference release and the quirks of it the
/// compilation fixes. The quirk profile is derived once, so consumers test one bit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ReferenceProfile {
    release: KotlinVersion,
    fixes: QuirkFixes,
    quirks: Quirks,
}

impl ReferenceProfile {
    pub fn new(release: KotlinVersion, fixes: QuirkFixes) -> Self {
        Self {
            release,
            fixes,
            quirks: Quirks::of_release(release).under(fixes),
        }
    }

    /// `release`, reproducing every quirk it has.
    pub fn of_release(release: KotlinVersion) -> Self {
        Self::new(release, QuirkFixes::NONE)
    }

    pub fn release(&self) -> KotlinVersion {
        self.release
    }

    pub fn fixes(&self) -> QuirkFixes {
        self.fixes
    }

    /// Whether this compilation reproduces `quirk`: its release has it and the selected fixes
    /// leave it enabled. This is the one quirk query; a phase asks the profile it carries.
    pub const fn has(&self, quirk: Quirk) -> bool {
        self.quirks.has(quirk)
    }

    /// Whether a compilation for `platform` reproduces `quirk`: this profile has it and it is one of
    /// `platform`'s kotlinc's ([`Quirk::platforms`]).
    pub fn has_on(&self, quirk: Quirk, platform: KotlincPlatform) -> bool {
        self.has(quirk) && quirk.platforms().contains(&platform)
    }

    /// Native uses the hierarchy initialization order when companion blocks are enabled.
    /// With them disabled, it still uses the per-class order even in releases that offer both.
    pub(crate) fn with_native_companion_blocks(self, enabled: bool) -> Self {
        use Quirk::{NativeClassInitializesAfterArguments, NativeClassInitializesAlone};

        if enabled || !Quirks::of_release(self.release).has(NativeClassInitializesAfterArguments) {
            return self;
        }
        self.with_quirk(NativeClassInitializesAfterArguments, false)
            .with_quirk(
                NativeClassInitializesAlone,
                !self.fixes.fixes(NativeClassInitializesAlone),
            )
    }

    /// This profile with `quirk` on or off, so a test of a rule can compare the quirk's behavior
    /// with the fixed one under an otherwise unchanged profile.
    pub const fn with_quirk(self, quirk: Quirk, present: bool) -> Self {
        Self {
            quirks: self.quirks.with(quirk, present),
            ..self
        }
    }

    /// Whether the release is `version` or newer. A behavior difference is a [`Quirk`] or a
    /// [`BundledPlugins`] fact instead; this answers the wording table and tests.
    pub fn at_least(&self, version: KotlinVersion) -> bool {
        self.release >= version
    }

    /// What the compiler plugins bundled with this release generate, where it differs between
    /// releases. A kotlinc defect is a [`Quirk`]; this is the shape of the release's own plugin
    /// output.
    pub fn bundled_plugins(&self) -> BundledPlugins {
        BundledPlugins {
            compose_singletons_in_getter: self.release >= KotlinVersion::V2_5_0,
        }
    }

    /// This profile's release, fixing `fixes` instead.
    pub fn with_fixes(self, fixes: QuirkFixes) -> Self {
        Self::new(self.release, fixes)
    }
}

impl Default for ReferenceProfile {
    /// The newest release krusty models, reproducing every quirk it has.
    fn default() -> Self {
        Self::of_release(KotlinVersion::newest())
    }
}

/// The environment variable that selects the reference version when no flag does.
pub const REFERENCE_VERSION_VARIABLE: &str = "KRUSTY_LANGUAGE_VERSION";

/// The environment-selected reference release, or the newest supported one. Only a driver or test
/// harness calls this, once, to choose a compilation's [`ReferenceProfile`]; the pipeline never
/// reads the environment.
pub fn configured_target() -> Result<KotlinVersion, String> {
    match std::env::var(REFERENCE_VERSION_VARIABLE) {
        Ok(value) => target_from(Some(value)),
        Err(std::env::VarError::NotPresent) => target_from(None),
        Err(std::env::VarError::NotUnicode(_)) => Err(
            "invalid Kotlin reference version in KRUSTY_LANGUAGE_VERSION: value is not valid UTF-8"
                .to_string(),
        ),
    }
}

/// Whether a class's static state initializes in program order around its `companion object`, as
/// kotlinc does from 2.5, rather than with every block property before the companion's body
/// ([`Quirk::ClassStaticsInitializeBeforeCompanionBody`]).
pub fn class_statics_in_program_order(profile: ReferenceProfile) -> bool {
    !profile.has(Quirk::ClassStaticsInitializeBeforeCompanionBody)
}

/// [`configured_target`], failing loudly on an invalid environment. Reference-toolchain locators and
/// conformance harnesses, which select a provisioned kotlinc by the environment's release, use this;
/// a compilation never does: it carries its own [`ReferenceProfile`].
pub fn environment_release() -> KotlinVersion {
    configured_target().unwrap_or_else(|error| panic!("{error}"))
}

fn target_from(env: Option<String>) -> Result<KotlinVersion, String> {
    let Some(value) = env else {
        return Ok(KotlinVersion::newest());
    };
    let version = KotlinVersion::parse(&value).ok_or_else(|| {
        format!("invalid Kotlin reference version {value:?}; expected {VERSION_FORM}")
    })?;
    let supported = KotlinVersion::supported();
    if supported.contains(&version) {
        Ok(version)
    } else {
        let listed = supported
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>();
        Err(format!(
            "unsupported Kotlin reference version {version}; supported: {}",
            listed.join(", ")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_order_numerically_not_lexically() {
        let v = |text| KotlinVersion::parse(text).unwrap();
        assert!(v("2.4.10") > v("2.4.9"));
        assert!(v("2.4.20") > v("2.4.10"));
        assert!(v("2.10.0") > v("2.4.20"));
        assert_eq!(v("2.4.20").to_string(), "2.4.20");
    }

    #[test]
    fn a_pre_release_precedes_the_stable_release_of_the_same_numbers() {
        let version = |text| KotlinVersion::parse(text).unwrap();
        assert!(version("2.4.21") < version("2.5.0-Beta1"));
        assert!(version("2.5.0-Beta1") < version("2.5.0-Beta2"));
        assert!(version("2.5.0-Beta2") < version("2.5.0-RC"));
        assert!(version("2.5.0-RC") < version("2.5.0-RC2"));
        assert!(version("2.5.0-RC2") < version("2.5.0"));
        assert!(version("2.5.0-RC").is_pre_release());
        assert!(!version("2.5.0").is_pre_release());
        assert_eq!(version("2.5.0-RC").to_string(), "2.5.0-RC");
        assert_eq!(version("2.5.0-RC2").to_string(), "2.5.0-RC2");
    }

    #[test]
    fn only_a_release_identity_parses() {
        for text in [
            "2.4",
            "2.4.20.1",
            "",
            "x.y.z",
            "2.4.20-SNAPSHOT",
            "2.4.20-dev-2181",
            "2.4.20-Beta",
            "2.4.20-Beta0",
            "2.4.20-Beta01",
            "2.4.20-RC0",
            "2.4.20-release-123",
            "2.5.0-RC-1",
        ] {
            assert_eq!(KotlinVersion::parse(text), None, "{text:?}");
        }
        assert_eq!(
            KotlinVersion::parse("2.4.20-RC").unwrap().to_string(),
            "2.4.20-RC"
        );
    }

    #[test]
    fn a_modeled_line_adds_a_release_without_supporting_it() {
        let manifest = "# comment\n2.4.21 -\n#modeled 2.5.0 because its tables are vendored\n";
        assert_eq!(manifest_versions(manifest), [KotlinVersion::V2_4_21]);
        assert_eq!(manifest_modeled_versions(manifest), [KotlinVersion::V2_5_0]);
        assert!(manifest_modeled_versions("2.4.21 -\n# modeled 2.5.0\n").is_empty());
        assert_eq!(
            KotlinVersion::modeled(),
            [KotlinVersion::V2_4_21, KotlinVersion::V2_5_0]
        );
    }

    #[test]
    #[should_panic(expected = "invalid modeled reference version")]
    fn a_modeled_line_names_a_release_identity() {
        manifest_modeled_versions("#modeled 2.5.0-SNAPSHOT\n");
    }

    #[test]
    fn the_manifest_is_the_supported_set() {
        let supported = KotlinVersion::supported();
        assert!(supported.contains(&KotlinVersion::V2_4_21));
        assert!(supported.contains(&KotlinVersion::V2_5_0));
        assert!(!supported.contains(&KotlinVersion::parse("2.5.0-RC2").unwrap()));
        assert!(!supported.contains(&KotlinVersion::parse("2.5.0-Beta2").unwrap()));
        assert_eq!(supported.last().copied(), Some(KotlinVersion::V2_5_0));
        assert_eq!(KotlinVersion::newest(), KotlinVersion::V2_5_0);
        assert_eq!(
            manifest_versions("# c\n2.4.0 a\n\n2.4.10 b # note\n"),
            [KotlinVersion::new(2, 4, 0), KotlinVersion::new(2, 4, 10)]
        );
    }

    #[test]
    fn a_release_reads_the_newest_record_at_or_below_it() {
        static RECORDS: ReleaseRecords<&str> =
            ReleaseRecords::new(&[(KotlinVersion::V2_4_21, "first")]);
        assert_eq!(RECORDS.check(), Ok(()));
        assert_eq!(RECORDS.get(KotlinVersion::V2_4_21), Some(&"first"));
        assert_eq!(RECORDS.get(KotlinVersion::newest()), Some(&"first"));
        assert_eq!(
            RECORDS.recorded_release(KotlinVersion::V2_4_21),
            Some(KotlinVersion::V2_4_21)
        );
        assert_eq!(RECORDS.get(KotlinVersion::new(2, 4, 20)), None);
        assert_eq!(RECORDS.get(KotlinVersion::new(2, 4, 99)), None);
        assert_eq!(RECORDS.get(KotlinVersion::new(2, 3, 0)), None);
    }

    #[test]
    fn profiles_with_different_settings_coexist_in_one_process() {
        let newest = KotlinVersion::newest();
        let defects = QuirkFixes::all(QuirkKind::Defect);
        let reproduce = ReferenceProfile::new(newest, QuirkFixes::NONE);
        let fix = ReferenceProfile::new(newest, defects);
        assert_eq!(reproduce.fixes(), QuirkFixes::NONE);
        assert_eq!(fix.fixes(), defects);
        assert_eq!(reproduce.release(), fix.release());
        assert_eq!(fix.quirks, reproduce.quirks.under(defects));
        assert_eq!(fix.with_fixes(QuirkFixes::NONE), reproduce);
    }

    #[test]
    fn the_environment_selects_the_target_and_defaults_to_the_newest_stable() {
        assert_eq!(
            target_from(Some("2.4.21".into())),
            Ok(KotlinVersion::V2_4_21)
        );
        assert_eq!(target_from(None), Ok(KotlinVersion::V2_5_0));
        assert_eq!(target_from(None), Ok(KotlinVersion::newest()));
        assert_eq!(target_from(Some("2.5.0".into())), Ok(KotlinVersion::V2_5_0));
        assert!(target_from(Some("2.5.0-RC2".into())).is_err());
        assert!(target_from(Some(String::new())).is_err());
        assert!(target_from(Some("2.4.20".into())).is_err());
        assert!(target_from(Some("2.4.99".into())).is_err());
        assert!(target_from(Some("2.5.0-Beta2".into())).is_err());
    }

    #[test]
    fn the_compose_plugin_creates_singletons_in_the_getter_from_the_2_5_family() {
        let in_getter = |release| {
            ReferenceProfile::of_release(release)
                .bundled_plugins()
                .compose_singletons_in_getter
        };
        assert!(!in_getter(KotlinVersion::V2_4_21));
        assert!(in_getter(KotlinVersion::V2_5_0));
    }
}
