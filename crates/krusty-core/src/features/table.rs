//! kotlinc's `LanguageFeature` table, one per supported reference release.
//!
//! Each `releases/<version>.features.tsv` is the output of
//! `scripts/kotlinc-arguments/DumpLanguageFeatures.java` run against that release's
//! `kotlin-compiler.jar`, in declaration order. A release has a file only where its table differs
//! from the previous release's; a release with no file reads its predecessor's
//! ([`ReleaseRecords`]). Regenerate one with `just kotlinc-arguments <version>`.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use super::{DeprecationWarningFormat, LanguageVersionPolicy};
use crate::compilation_target::CompilationTarget;
use crate::kotlin_version::{KotlinVersion, Quirk, ReferenceProfile, ReleaseRecords};
use crate::language_version::LanguageVersion;

/// The feature tables, by the release that first has each. `every_record_reads_its_own_file`
/// keeps each entry on the file named after its release.
macro_rules! releases {
    ($($version:ident => $file:literal),+ $(,)?) => {
        static RELEASES: ReleaseRecords<&str> = ReleaseRecords::new(&[$((
            KotlinVersion::$version,
            include_str!(concat!("releases/", $file, ".features.tsv")),
        )),+]);
        #[cfg(test)]
        const RELEASE_FILES: &[(KotlinVersion, &str)] = &[$((KotlinVersion::$version, $file)),+];
    };
}

releases! {
    V2_4_21 => "2.4.21",
    V2_5_0 => "2.5.0",
}

/// Features later releases split or renamed, by the older feature that stands for them.
const RENAMED_FEATURES: &str = include_str!("renamed_features.tsv");

/// The vendored table text a supported release reads, for comparison with a fresh dump.
pub fn vendored_table(version: KotlinVersion) -> Option<&'static str> {
    RELEASES.get(version).copied()
}

/// kotlinc's `LanguageFeatureBehaviorAfterSinceVersion`: whether a feature may still be disabled
/// once its `sinceVersion` is reached.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BehaviorAfterSinceVersion {
    CannotBeDisabled,
    CanStillBeDisabledForNow,
}

/// The compiler platform whose code consults a language feature, read from the package of each
/// kotlinc class that names it. `Web` is the code Kotlin/JS and Kotlin/Wasm share.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConsumerPlatform {
    Common,
    Jvm,
    Native,
    Js,
    Wasm,
    Web,
}

impl ConsumerPlatform {
    fn parse(text: &str) -> Result<Self, String> {
        match text {
            "common" => Ok(Self::Common),
            "jvm" => Ok(Self::Jvm),
            "native" => Ok(Self::Native),
            "js" => Ok(Self::Js),
            "wasm" => Ok(Self::Wasm),
            "web" => Ok(Self::Web),
            other => Err(format!("unknown consumer platform '{other}'")),
        }
    }
}

impl ConsumerPlatform {
    /// Whether code of this platform runs in a compilation for `target`: the common code runs in
    /// every one, and the web code Kotlin/JS and Kotlin/Wasm share in both of them.
    fn consults_for(self, target: CompilationTarget) -> bool {
        matches!(
            (self, target),
            (Self::Common, _)
                | (Self::Jvm, CompilationTarget::Jvm)
                | (Self::Native, CompilationTarget::Native)
                | (Self::Js, CompilationTarget::Js)
                | (
                    Self::Wasm,
                    CompilationTarget::WasmJs | CompilationTarget::WasmWasi
                )
                | (
                    Self::Web,
                    CompilationTarget::Js | CompilationTarget::WasmJs | CompilationTarget::WasmWasi
                )
        )
    }
}

/// One `LanguageFeature` entry.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LanguageFeature {
    pub name: String,
    /// The language version that enables the feature by default; `None` keeps it off at every
    /// language version.
    pub since_version: Option<LanguageVersion>,
    /// The API version the feature additionally needs before it is on by default.
    pub since_api_version: LanguageVersion,
    /// `actuallyEnabledInProgressiveMode`: `-progressive` enables it.
    pub progressive: bool,
    pub forces_pre_release_binaries: bool,
    pub forces_pre_release_binaries_before: Option<LanguageVersion>,
    pub test_only: bool,
    pub behavior_after_since_version: BehaviorAfterSinceVersion,
    /// The name kotlinc's diagnostics quote: `context parameters` for `ContextParameters`.
    pub presentable_name: String,
    /// The page kotlinc's diagnostics point to for the feature.
    pub hint_url: Option<String>,
    /// The argument kotlinc's diagnostics name for enabling the feature (its `@Enables` argument,
    /// `-Xcontext-parameters`); `None` leaves `-XXLanguage:+Feature`.
    pub flag: Option<String>,
    /// The YouTrack issue kotlinc's deprecation warnings cite for the feature (`KT-11914`).
    pub issue: Option<String>,
    /// The platforms whose compiler code consults the feature; empty when no class names it.
    pub consumers: Vec<ConsumerPlatform>,
}

impl LanguageFeature {
    /// Whether only other platforms' checkers consult the feature, so a compilation for `target`
    /// behaves the same with it on or off.
    pub fn is_inert_for(&self, target: CompilationTarget) -> bool {
        !self.consumers.is_empty()
            && self
                .consumers
                .iter()
                .all(|platform| !platform.consults_for(target))
    }

    fn parse_row(row: &str) -> Result<Self, String> {
        let columns: Vec<&str> = row.split('\t').collect();
        let [name, since, since_api, progressive, pre_release, pre_release_before, test_only, behavior, hint_url, flag, issue, consumers, presentable_name] =
            columns[..]
        else {
            return Err(format!("expected 13 columns: {row:?}"));
        };
        let optional_text = |text: &str| (!text.is_empty()).then(|| text.to_string());
        let version = |text: &str| {
            LanguageVersion::from_major_minor_text(text)
                .ok_or_else(|| format!("{name}: invalid version '{text}'"))
        };
        let optional_version = |text: &str| (!text.is_empty()).then(|| version(text)).transpose();
        let marker = |text: &str, expected: &str| match text {
            "" => Ok(false),
            text if text == expected => Ok(true),
            other => Err(format!(
                "{name}: expected '{expected}' or nothing, found '{other}'"
            )),
        };
        let behavior_after_since_version = match behavior {
            "CannotBeDisabled" => BehaviorAfterSinceVersion::CannotBeDisabled,
            "CanStillBeDisabledForNow" => BehaviorAfterSinceVersion::CanStillBeDisabledForNow,
            other => return Err(format!("{name}: unknown behavior '{other}'")),
        };
        Ok(Self {
            name: name.to_string(),
            since_version: optional_version(since)?,
            since_api_version: version(since_api)?,
            progressive: marker(progressive, "progressive")?,
            forces_pre_release_binaries: marker(pre_release, "prerelease")?,
            forces_pre_release_binaries_before: optional_version(pre_release_before)?,
            test_only: marker(test_only, "testOnly")?,
            behavior_after_since_version,
            presentable_name: presentable_name.to_string(),
            hint_url: optional_text(hint_url),
            flag: optional_text(flag),
            issue: optional_text(issue),
            consumers: consumers
                .split(',')
                .filter(|platform| !platform.is_empty())
                .map(ConsumerPlatform::parse)
                .collect::<Result<_, _>>()
                .map_err(|error| format!("{name}: {error}"))?,
        })
    }

    /// kotlinc's `isEnabledByDefault`: the language and API versions both reach the feature's.
    pub fn is_enabled_by_default(
        &self,
        language_version: LanguageVersion,
        api_version: LanguageVersion,
    ) -> bool {
        self.since_version
            .is_some_and(|since| language_version >= since && api_version >= self.since_api_version)
    }

    /// kotlinc's `toDeprecationWarningMessage`: the warning a diagnostic reports while this feature,
    /// which turns it into an error, is still off.
    pub fn deprecation_warning_message(&self, message: &str) -> String {
        self.deprecation_warning_format().message(message)
    }

    pub(super) fn deprecation_warning_format(&self) -> DeprecationWarningFormat {
        DeprecationWarningFormat {
            suffix: self.deprecation_warning_suffix(),
        }
    }

    /// [`Self::deprecation_warning_format`] for a diagnostic whose message names the issue as
    /// `See: <url>` with no closing period, as kotlinc words `JAVA_CLASS_PROPERTY_REFERENCE`.
    pub(super) fn labelled_deprecation_warning_format(&self) -> DeprecationWarningFormat {
        DeprecationWarningFormat {
            suffix: self
                .deprecation_warning_suffix_with(" See: https://youtrack.jetbrains.com/issue/"),
        }
    }

    /// The release-selected suffix of kotlinc's `toDeprecationWarningMessage`. Keeping this
    /// separate lets a later checker attach the policy to a message containing resolved types
    /// without looking the language feature up again.
    pub fn deprecation_warning_suffix(&self) -> String {
        self.deprecation_warning_suffix_with(" See https://youtrack.jetbrains.com/issue/")
            + if self.issue.is_some() { "." } else { "" }
    }

    fn deprecation_warning_suffix_with(&self, hint: &str) -> String {
        let mut suffix = match self.since_version {
            Some(since) => format!("This will become an error in language version {since}."),
            None => "This will become an error in a future release.".to_string(),
        };
        if let Some(issue) = &self.issue {
            suffix.push_str(hint);
            suffix.push_str(issue);
        }
        suffix
    }

    /// kotlinc's `forcesPreReleaseBinariesIfEnabled`: enabling a feature that no stable language
    /// version has released marks the output as pre-release, unless the feature declares the
    /// last language version it affects in kotlinc 2.4, or the first it leaves alone since 2.5.
    pub fn forces_pre_release_binaries_if_enabled(
        &self,
        versions: &LanguageVersionPolicy,
        reference: ReferenceProfile,
        language_version: LanguageVersion,
    ) -> bool {
        let released = self
            .since_version
            .is_some_and(|since| versions.is_stable(since));
        !released
            && self.forces_pre_release_binaries
            && self
                .forces_pre_release_binaries_before
                .is_none_or(|before| {
                    language_version < before
                        || (language_version == before
                            && reference.has(Quirk::FeaturePreReleaseBoundIsInclusive))
                })
    }
}

/// The language features of one kotlinc release, in declaration order.
pub struct FeatureTable {
    features: Vec<LanguageFeature>,
    by_name: BTreeMap<String, usize>,
}

impl FeatureTable {
    fn parse(table: &str) -> Result<Self, String> {
        let features = table
            .lines()
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .map(LanguageFeature::parse_row)
            .collect::<Result<Vec<_>, _>>()?;
        let by_name = features
            .iter()
            .enumerate()
            .map(|(index, feature)| (feature.name.clone(), index))
            .collect();
        Ok(Self { features, by_name })
    }

    /// The table for one supported reference release.
    pub fn for_version(version: KotlinVersion) -> Option<&'static FeatureTable> {
        static TABLES: OnceLock<BTreeMap<KotlinVersion, FeatureTable>> = OnceLock::new();
        let recorded = RELEASES.recorded_release(version)?;
        TABLES
            .get_or_init(|| {
                RELEASES
                    .records()
                    .iter()
                    .map(|&(version, table)| {
                        let parsed = FeatureTable::parse(table).unwrap_or_else(|error| {
                            panic!("kotlinc {version} language feature table: {error}")
                        });
                        (version, parsed)
                    })
                    .collect()
            })
            .get(&recorded)
    }

    pub fn features(&self) -> &[LanguageFeature] {
        &self.features
    }

    /// The feature kotlinc's `LanguageFeature.fromString` finds for this exact name.
    pub fn get(&self, name: &str) -> Option<&LanguageFeature> {
        self.by_name.get(name).map(|&index| &self.features[index])
    }

    /// The names this release knows `name` by: `name` itself; the older feature a later release
    /// split it from ([`RENAMED_FEATURES`]) when this release's table lacks it; or, for an older
    /// feature this release has split, every feature it was split into.
    pub fn spellings_in_release<'a>(&self, name: &'a str) -> Vec<&'a str> {
        if self.get(name).is_some() {
            return vec![name];
        }
        let renamed = || {
            RENAMED_FEATURES
                .lines()
                .filter(|line| !line.is_empty() && !line.starts_with('#'))
                .filter_map(|line| line.split_once('\t'))
        };
        if let Some((_, older)) =
            renamed().find(|&(current, older)| current == name && self.get(older).is_some())
        {
            return vec![older];
        }
        let split: Vec<&str> = renamed()
            .filter(|&(current, older)| older == name && self.get(current).is_some())
            .map(|(current, _)| current)
            .collect();
        if split.is_empty() {
            vec![name]
        } else {
            split
        }
    }

    /// The `-XXLanguage:` arguments for one `// LANGUAGE:` token (`+Name` or `-Name`) under this
    /// release.
    pub fn language_arguments(&self, token: &str) -> Vec<String> {
        let (sign, name) = match token.as_bytes().first() {
            Some(b'+' | b'-') => token.split_at(1),
            _ => ("", token),
        };
        self.spellings_in_release(name)
            .into_iter()
            .map(|spelling| format!("-XXLanguage:{sign}{spelling}"))
            .collect()
    }

    /// The features `-progressive` enables, in declaration order.
    pub fn progressive(&self) -> impl Iterator<Item = &LanguageFeature> {
        self.features.iter().filter(|feature| feature.progressive)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_supported_release_has_a_feature_table() {
        assert_eq!(RELEASES.check(), Ok(()));
        for version in KotlinVersion::supported() {
            let table = FeatureTable::for_version(version).expect("a table");
            assert!(table.get("TypeAliases").is_some());
        }
    }

    #[test]
    fn every_record_reads_its_own_file() {
        for &(version, file) in RELEASE_FILES {
            assert_eq!(file, version.to_string());
        }
    }

    #[test]
    fn no_vendored_row_ends_in_whitespace() {
        for &(version, table) in RELEASES.records() {
            assert!(
                table.lines().all(|line| line.trim_end() == line),
                "kotlinc {version}"
            );
        }
    }

    /// kotlinc's `actuallyEnabledInProgressiveMode` requires a `sinceVersion`.
    #[test]
    fn a_progressive_feature_has_a_since_version() {
        for version in KotlinVersion::supported() {
            let table = FeatureTable::for_version(version).expect("a table");
            assert!(table
                .progressive()
                .all(|feature| feature.since_version.is_some()));
        }
    }

    /// The suffix kotlinc's `toDeprecationWarningMessage` appends while the deprecating feature is off.
    #[test]
    fn a_deprecation_warning_names_the_version_and_issue() {
        let table = FeatureTable::for_version(KotlinVersion::V2_4_21).unwrap();
        let feature = table
            .get("ForbidValueClassRecursionViaTypeParameters")
            .unwrap();
        assert_eq!(
            feature.deprecation_warning_message("value class cannot be recursive."),
            "value class cannot be recursive. This will become an error in language version 2.5. \
             See https://youtrack.jetbrains.com/issue/KT-85848."
        );
        assert_eq!(
            feature.deprecation_warning_message("unterminated"),
            "unterminated. This will become an error in language version 2.5. \
             See https://youtrack.jetbrains.com/issue/KT-85848."
        );
        let unissued = table.get("TypeAliases").unwrap();
        assert_eq!(unissued.issue, None);
        assert_eq!(
            unissued.deprecation_warning_message("message."),
            "message. This will become an error in language version 1.1."
        );
    }

    /// A feature only other platforms' checkers consult is inert for a compilation of the rest.
    #[test]
    fn a_feature_consulted_only_by_other_platforms_is_inert_for_a_compilation_of_the_rest() {
        let table = FeatureTable::for_version(KotlinVersion::V2_4_21).unwrap();
        let inert = |name: &str, target| table.get(name).unwrap().is_inert_for(target);
        assert!(inert(
            "JsAllowValueClassesInExternals",
            CompilationTarget::Jvm
        ));
        assert!(inert(
            "JsAllowInvalidCharsIdentifiersEscaping",
            CompilationTarget::Jvm
        ));
        assert!(inert(
            "JsAllowInvalidCharsIdentifiersEscaping",
            CompilationTarget::Native
        ));
        assert!(!inert(
            "JsAllowInvalidCharsIdentifiersEscaping",
            CompilationTarget::Js
        ));
        assert!(!inert("InlineConstVals", CompilationTarget::Jvm));
        assert!(!inert("TypeAliases", CompilationTarget::Native));
    }

    /// The web code is Kotlin/JS's and Kotlin/Wasm's, and neither the JVM's nor Native's.
    #[test]
    fn web_consumers_consult_for_js_and_wasm_only() {
        let web = ConsumerPlatform::Web;
        assert!(web.consults_for(CompilationTarget::Js));
        assert!(web.consults_for(CompilationTarget::WasmJs));
        assert!(!web.consults_for(CompilationTarget::Jvm));
        assert!(!web.consults_for(CompilationTarget::Native));
        assert!(ConsumerPlatform::Common.consults_for(CompilationTarget::Native));
    }

    /// A diagnostic worded `See: <url>` names the issue without a closing period.
    #[test]
    fn a_labelled_deprecation_warning_names_the_issue_without_a_period() {
        let table = FeatureTable::for_version(KotlinVersion::V2_5_0).unwrap();
        let feature = table.get("ForbidJavaClassPropertyReferences").unwrap();
        assert_eq!(
            feature
                .labelled_deprecation_warning_format()
                .message("message."),
            "message. This will become an error in language version 2.6. \
             See: https://youtrack.jetbrains.com/issue/KTLC-375"
        );
    }

    /// `EnumEntries` is a language 1.9 feature that also needs API 1.8.
    #[test]
    fn a_default_needs_both_the_language_and_the_api_version() {
        let table = FeatureTable::for_version(KotlinVersion::V2_4_21).unwrap();
        let feature = table.get("EnumEntries").unwrap();
        assert_eq!(feature.since_version, Some(LanguageVersion::new(1, 9)));
        assert_eq!(feature.since_api_version, LanguageVersion::new(1, 8));
        assert!(feature.is_enabled_by_default(LanguageVersion::V2_0, LanguageVersion::V2_0));
        assert!(!feature.is_enabled_by_default(LanguageVersion::V2_0, LanguageVersion::new(1, 7)));
        let unreleased = table.get("ContextReceivers").unwrap();
        assert!(!unreleased.is_enabled_by_default(LanguageVersion::V2_6, LanguageVersion::V2_6));
    }

    /// kotlinc's `LanguageFeatureMessageRenderer` names a feature by its presentable name and the
    /// argument that enables it, or `-XXLanguage:+Feature` when no argument does.
    #[test]
    fn a_feature_carries_the_words_kotlinc_reports_it_by() {
        let table = FeatureTable::for_version(KotlinVersion::V2_4_21).unwrap();
        let feature = table.get("ContextParameters").unwrap();
        assert_eq!(feature.presentable_name, "context parameters");
        assert_eq!(feature.flag.as_deref(), Some("-Xcontext-parameters"));
        assert_eq!(table.get("TypeAliases").unwrap().flag, None);
    }

    #[test]
    fn a_feature_a_later_release_split_keeps_its_older_spelling_here() {
        let table = FeatureTable::for_version(KotlinVersion::V2_4_21).unwrap();
        assert_eq!(
            table.language_arguments("+CompanionBlocks"),
            ["-XXLanguage:+CompanionBlocksAndExtensions"]
        );
        assert_eq!(
            table.language_arguments("-CompanionExtensions"),
            ["-XXLanguage:-CompanionBlocksAndExtensions"]
        );
        assert_eq!(
            table.language_arguments("+ContextParameters"),
            ["-XXLanguage:+ContextParameters"]
        );
        assert_eq!(
            table.language_arguments("+NoSuchFeature"),
            ["-XXLanguage:+NoSuchFeature"]
        );
    }

    #[test]
    fn an_older_feature_a_release_split_names_every_part() {
        let table = FeatureTable::for_version(KotlinVersion::V2_5_0).unwrap();
        assert_eq!(
            table.language_arguments("+CompanionBlocksAndExtensions"),
            [
                "-XXLanguage:+CompanionBlocks",
                "-XXLanguage:+CompanionExtensions"
            ]
        );
        assert_eq!(
            table.language_arguments("-CompanionBlocksAndExtensions"),
            [
                "-XXLanguage:-CompanionBlocks",
                "-XXLanguage:-CompanionExtensions"
            ]
        );
        assert_eq!(
            table.language_arguments("+CompanionBlocks"),
            ["-XXLanguage:+CompanionBlocks"]
        );
    }

    /// Measured with kotlinc 2.4.21: `-XXLanguage:+CompanionBlocksAndExtensions` warns that it
    /// forces pre-release binaries; `+NameBasedDestructuring` (released in 2.5, no marker) does not.
    #[test]
    fn only_unreleased_marked_features_force_pre_release_binaries() {
        let table = FeatureTable::for_version(KotlinVersion::V2_4_21).unwrap();
        let versions = LanguageVersionPolicy::for_release(KotlinVersion::V2_4_21).unwrap();
        let reference = ReferenceProfile::of_release(KotlinVersion::V2_4_21);
        let forces = |name: &str, language_version| {
            table
                .get(name)
                .unwrap()
                .forces_pre_release_binaries_if_enabled(versions, reference, language_version)
        };
        assert!(forces(
            "CompanionBlocksAndExtensions",
            LanguageVersion::V2_4
        ));
        assert!(forces(
            "CompanionBlocksAndExtensions",
            LanguageVersion::V2_5
        ));
        assert!(!forces(
            "CompanionBlocksAndExtensions",
            LanguageVersion::V2_6
        ));
        assert!(!forces("NameBasedDestructuring", LanguageVersion::V2_4));
        assert!(!forces("NestedTypeAliases", LanguageVersion::V2_4));
        assert!(forces(
            "AllowReturnsResultOfContract",
            LanguageVersion::V2_4
        ));
    }

    /// `forcesPreReleaseBinariesBefore` is exclusive (kotlinc 2.5.0 compares
    /// `languageVersion < before`): `CompanionBlocks` marks 2.4 output only, and
    /// `CompanionExtensions` marks 2.4 and 2.5.
    #[test]
    fn pre_release_marker_ends_at_its_before_language_version() {
        let table = FeatureTable::for_version(KotlinVersion::V2_5_0).unwrap();
        let versions = LanguageVersionPolicy::for_release(KotlinVersion::V2_5_0).unwrap();
        let reference = ReferenceProfile::of_release(KotlinVersion::V2_5_0);
        let forces = |name: &str, language_version| {
            table
                .get(name)
                .unwrap()
                .forces_pre_release_binaries_if_enabled(versions, reference, language_version)
        };
        assert!(forces("CompanionBlocks", LanguageVersion::V2_4));
        assert!(!forces("CompanionBlocks", LanguageVersion::V2_5));
        assert!(forces("CompanionExtensions", LanguageVersion::V2_5));
        assert!(!forces("CompanionExtensions", LanguageVersion::V2_6));
    }
}
