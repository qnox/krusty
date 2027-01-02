//! Language-feature flags — krusty's model of kotlinc's `-XXLanguage:`/`-X` toggles and the test
//! infrastructure's `// LANGUAGE:` directive. The defaults for a language/API version pair come from
//! the reference release's own `LanguageFeature` table ([`FeatureTable`]); directives and
//! command-line flags apply ordered overrides on top of them.

use crate::fx_hash::HashSet;
use std::collections::{BTreeMap, BTreeSet};

use crate::assertions::{AssertionCompilation, AssertionMode};
pub use crate::kotlin_version::ReferenceProfile;
use crate::kotlin_version::{KotlinVersion, QuirkFixes};
use crate::language_version::LanguageVersion;

pub mod deprecation_cycle_messages;

const LANGUAGE_DIRECTIVE: &str = "// LANGUAGE:";
const ASSERTIONS_MODE_DIRECTIVE: &str = "// ASSERTIONS_MODE:";
const EXPLICIT_API_MODE_DIRECTIVE: &str = "// EXPLICIT_API_MODE:";
/// kotlinc's `-Xheader-mode`, for a source compiled to its declarations alone. A pseudo-feature
/// like the other analysis modes.
const HEADER_MODE_DIRECTIVE: &str = "// HEADER_MODE";
pub const HEADER_MODE: &str = "HeaderMode";
const RETURN_VALUE_CHECKER_MODE_DIRECTIVE: &str = "// RETURN_VALUE_CHECKER_MODE:";
const OPT_IN_DIRECTIVE: &str = "// OPT_IN:";
const RETURN_VALUE_CHECKER_DISABLED: &str = "ReturnValueCheckerModeDisabled";
const RETURN_VALUE_CHECKER_CHECK: &str = "ReturnValueCheckerModeCheck";
const RETURN_VALUE_CHECKER_FULL: &str = "ReturnValueCheckerModeFull";

/// kotlinc's `ReturnValueCheckerMode`: how much of the program the unused return value checker
/// holds to account.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ReturnValueCheckerMode {
    /// No declaration is checked, and the ignorability annotations are rejected before the
    /// checker became stable.
    #[default]
    Disabled,
    /// Only declarations marked `@MustUseReturnValues`, and declarations a library recorded as
    /// such, are checked.
    Checker,
    /// Every declaration is checked unless it is marked `@IgnorableReturnValue`.
    Full,
}
/// Every line prefix [`LangFeatures::apply_source_directives`] reads.
const SOURCE_DIRECTIVES: [&str; 6] = [
    LANGUAGE_DIRECTIVE,
    HEADER_MODE_DIRECTIVE,
    ASSERTIONS_MODE_DIRECTIVE,
    EXPLICIT_API_MODE_DIRECTIVE,
    RETURN_VALUE_CHECKER_MODE_DIRECTIVE,
    OPT_IN_DIRECTIVE,
];

/// A file-leading U+FEFF is not part of the first directive line. A mark on a later line stays.
fn directive_source_line(index: usize, line: &str) -> &str {
    if index == 0 {
        line.strip_prefix('\u{feff}').unwrap_or(line)
    } else {
        line
    }
}

mod deprecation_migrations;
mod language_versions;
mod session;
mod table;

pub use crate::compilation_target::CompilationTarget;
pub use deprecation_migrations::DeprecationMigration;
pub use deprecation_migrations::DeprecationMigrations;
pub use language_versions::{vendored_language_versions, LanguageVersionPolicy, VersionStatus};
pub use session::Session;
pub use table::{
    vendored_table, BehaviorAfterSinceVersion, DeprecationLinkStyle, FeatureTable, LanguageFeature,
};

/// One explicit language-feature state, as kotlinc's `specificFeatures` map holds it: the effect of
/// an `@Enables`/`@Disables` argument, a `-XXLanguage:` argument, or a `// LANGUAGE:` directive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeatureSetting {
    pub feature: String,
    pub enabled: bool,
}

/// The release-owned suffix of a diagnostic that becomes an error with a language feature.
///
/// The feature table selects this policy while configuring a source file. A checker can then
/// attach it to a diagnostic whose leading message contains declaration-specific text without
/// retaining or consulting the feature table during body checking.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DeprecationWarningFormat {
    suffix: String,
}

/// The language features kotlinc's reified type-argument checker consults.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReifiedTypeArgumentFeatures {
    /// `+ReportReificationProblemsInDnnAndFlexible`: a type parameter or an intersection reached
    /// through a definitely-non-nullable or flexible type is the ordinary error rather than a
    /// KTLC-399 deprecation warning.
    pub report_in_dnn_and_flexible: bool,
    /// Release-owned formatting for that feature's warning. Absent before the compiler exposed
    /// the split warning/error diagnostic.
    pub report_in_dnn_and_flexible_warning_format: Option<DeprecationWarningFormat>,
    /// `+ProhibitIntersectionReifiedTypeParameter`: an inferred intersection type argument is an
    /// error rather than a deprecation warning.
    pub prohibit_intersection: bool,
    /// Release-owned formatting for the intersection warning.
    pub prohibit_intersection_warning_format: Option<DeprecationWarningFormat>,
    /// `+NullableNothingInReifiedPosition`: `Nothing?` is an accepted reified type argument.
    pub nullable_nothing: bool,
}

impl DeprecationWarningFormat {
    /// Format kotlinc's complete deprecation warning around the occurrence-specific `message`.
    pub fn message(&self, message: &str) -> String {
        let mut warning = message.to_string();
        if warning.ends_with('.') {
            warning.push(' ');
        } else if !warning.ends_with(char::is_whitespace) {
            warning.push_str(". ");
        }
        warning.push_str(&self.suffix);
        warning
    }
}

/// kotlinc's `-Xassertions` spellings, the pseudo-feature each is carried as, and its mode.
const ASSERTION_MODES: [(&str, &str, AssertionCompilation); 4] = [
    (
        "always-enable",
        "AssertionsAlwaysEnable",
        AssertionCompilation::Checked(AssertionMode::AlwaysEnabled),
    ),
    (
        "always-disable",
        "AssertionsAlwaysDisable",
        AssertionCompilation::Checked(AssertionMode::AlwaysDisabled),
    ),
    (
        "jvm",
        "AssertionsJvm",
        AssertionCompilation::Checked(AssertionMode::Runtime),
    ),
    ("legacy", "AssertionsLegacy", AssertionCompilation::Legacy),
];

/// The set of enabled language features (by their kotlinc `LanguageFeature` name, e.g.
/// `NameBasedDestructuring`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LangFeatures {
    /// What this compilation reproduces of kotlinc: the release whose feature table supplies the
    /// defaults, and whether it keeps that release's defects.
    reference: ReferenceProfile,
    language_version: LanguageVersion,
    /// `-api-version`: declarations whose `@SinceKotlin` is newer cannot be used.
    api_version: LanguageVersion,
    enabled: HashSet<String>,
    /// The explicitly set features and their states, in kotlinc's `specificFeatures` sense. These
    /// decide whether the output is pre-release ([`Self::is_pre_release`]).
    specific: BTreeMap<String, bool>,
    /// Opt-in requirement markers accepted for the whole module (`-opt-in=<fq name>`), spelled as
    /// kotlinc's `AnalysisFlags.optIn` holds them: dotted fully qualified names.
    opted_in: BTreeSet<String>,
}

impl Default for LangFeatures {
    fn default() -> Self {
        Self::for_language_version(LanguageVersion::default())
    }
}

impl LangFeatures {
    /// The default feature set for one public Kotlin source-language level.
    pub fn for_language_version(language_version: LanguageVersion) -> Self {
        Self::for_versions(language_version, language_version)
    }

    /// The default feature set for one language/API pair: every feature of the reference
    /// release's table whose `sinceVersion` and `sinceApiVersion` are both reached (kotlinc's
    /// `isEnabledByDefault`).
    pub fn for_versions(language_version: LanguageVersion, api_version: LanguageVersion) -> Self {
        Self::for_release(KotlinVersion::newest(), language_version, api_version)
    }

    /// The default features of the environment-selected reference release
    /// ([`crate::kotlin_version::environment_release`]), for a test harness or tool that mirrors a
    /// provisioned kotlinc. A compilation never calls this: it carries its own features.
    pub fn from_environment() -> Self {
        Self::for_release_default(crate::kotlin_version::environment_release())
    }

    /// The default features of one reference release at that release's own default language level
    /// (its `LanguageVersion.LATEST_STABLE`), not the newest stable release's.
    pub fn for_release_default(release: KotlinVersion) -> Self {
        Self::for_language_version_in_release(release, LanguageVersion::default_for(release))
    }

    fn for_language_version_in_release(
        release: KotlinVersion,
        language_version: LanguageVersion,
    ) -> Self {
        Self::for_release(release, language_version, language_version)
    }

    /// [`Self::for_versions`] under an explicitly chosen reference release, which defaults to the
    /// newest supported one.
    pub fn for_release(
        release: KotlinVersion,
        language_version: LanguageVersion,
        api_version: LanguageVersion,
    ) -> Self {
        let enabled = FeatureTable::for_version(release)
            .unwrap_or_else(|| panic!("kotlinc {release} has no language feature table"))
            .features()
            .iter()
            .filter(|feature| feature.is_enabled_by_default(language_version, api_version))
            .map(|feature| feature.name.clone())
            .collect();
        Self {
            reference: ReferenceProfile::of_release(release),
            language_version,
            api_version,
            enabled,
            specific: BTreeMap::new(),
            opted_in: BTreeSet::new(),
        }
    }

    /// Whether kotlinc marks code compiled with these settings as pre-release
    /// (`LanguageVersionSettings.isPreRelease`): the language version is experimental, or an
    /// explicitly enabled feature has not been released by a stable language version.
    pub fn is_pre_release(&self) -> bool {
        let versions = self.versions();
        if !versions.is_stable(self.language_version) {
            return true;
        }
        let table = self.table();
        self.specific.iter().any(|(name, &enabled)| {
            enabled
                && table.get(name).is_some_and(|feature| {
                    feature.forces_pre_release_binaries_if_enabled(
                        versions,
                        self.reference,
                        self.language_version,
                    )
                })
        })
    }
}

/// The kotlinc `LanguageFeature`s krusty's frontend or backend consumes, sorted by name, one per
/// line. A feature is listed once some phase checks it (`LangFeatures::has`), so a command line may
/// turn it on and get that behaviour.
const MODELED_FEATURES: &[&str] = &[
    "AllowAccessToProtectedFieldFromSuperCompanion",
    "AllowEagerSupertypeAccessibilityChecks",
    "AnnotationsInMetadata",
    "BareArrayClassLiteral",
    "CallableReferencesToContextual",
    "CheckOptInOnPureEnumEntries",
    "CollectionLiterals",
    "ConcurrentMapPurelyImplemented",
    "ContextParameters",
    "ContextReceivers",
    "ContextSensitiveResolutionUsingExpectedType",
    "CustomEqualsInValueClasses",
    "DataClassCopyRespectsConstructorVisibility",
    "EagerLambdaAnalysis",
    "EnableNameBasedDestructuringShortForm",
    "EnforceMissingNamedArgumentsOnJavaAnnotation",
    "EnumEntries",
    "ErrorAboutDataClassCopyVisibilityChange",
    "ExplicitBackingFields",
    "ExplicitContextArguments",
    "ForbidAnnotationsTypeArgumentsAndParenthesesForPackageQualifier",
    "ForbidArrayOfNothingInLhsOfClassLiteral",
    "ForbidCompanionInLocalInnerClass",
    "ForbidExposingLessVisibleTypesInInline",
    "ForbidExternalEnumEntriesAndPrimaryConstructorProperties",
    "ForbidJavaClassPropertyReferences",
    "ForbidNonLiteralStringArgumentsForCompilerRequiredAnnotationParameters",
    "ForbidNonTopLevelEagerInitialization",
    "ForbidOperatorEqualsInEnumEntriesAndAnonymousObjects",
    "ForbidSamConstructorCallsWithMissingDependencySupertype",
    "ForbidTypeAliasToCompilerRequiredAnnotation",
    "ForbidUpperBoundsViolationOnTypeOperatorAndParameterBounds",
    "ForbidUselessTypeArgumentsIn25",
    "ForbidUselessTypeArgumentsIn26",
    "ForbidValueClassRecursionViaTypeParameters",
    "FullValueClasses",
    "FunctionalTypeWithExtensionAsSupertype",
    "ImplicitSignedToUnsignedIntegerConversion",
    "ImprovedCapturedTypeApproximationInInference",
    "ImprovedResolutionInSecondaryConstructors",
    "JvmInlineScopesNumbers",
    "JvmSupportRecursiveTypeOf",
    "MultiDollarInterpolation",
    "MultiPlatformProjects",
    "NameBasedDestructuring",
    "NestedTypeAliases",
    "NormalizeNaNValuesInConstContext",
    "NullableNothingInReifiedPosition",
    "PreciseSimplificationToFlexibleLowerConstraint",
    "PrioritizedEnumEntries",
    "ProhibitIntersectionReifiedTypeParameter",
    "ProhibitVarInJsModuleFile",
    "PropertyParamAnnotationDefaultTargetMode",
    "ReportDeprecatedCompanionInDelegation",
    "ReportDeprecationsOfClassifiersInImplicitInvokes",
    "ReportDeprecationsOfOuterImportedClasses",
    "ReportReificationProblemsInDnnAndFlexible",
    "ReportSubclassCantCallCompanionProtectedNonStaticWithGenerics",
    "ReportTypeVarianceConflictsInDnnAndFlexible",
    "UnitConversionsOnArbitraryExpressions",
    "WhenGuards",
    "WrapContinuationForTailCallFunctions",
];

/// Features kotlinc consults only while the second feature is disabled, so they have no effect
/// once it is enabled. kotlinc's destructuring checker warns about a short-form name mismatch only
/// while the short form is still positional (`FirDestructuringDeclarationChecker`).
const SUBSUMED_FEATURES: &[(&str, &str)] = &[(
    "DeprecateNameMismatchInShortDestructuringWithParentheses",
    "EnableNameBasedDestructuringShortForm",
)];

impl LangFeatures {
    /// The feature table of the reference release these defaults come from.
    pub fn table(&self) -> &'static FeatureTable {
        FeatureTable::for_version(self.release())
            .unwrap_or_else(|| panic!("kotlinc {} has no language feature table", self.release()))
    }

    /// The language version policy of the reference release these defaults come from.
    pub fn versions(&self) -> &'static LanguageVersionPolicy {
        LanguageVersionPolicy::for_release(self.release())
            .unwrap_or_else(|| panic!("kotlinc {} has no language version policy", self.release()))
    }

    /// Whether krusty's frontend/backend has an explicit semantic consumer for this kotlinc
    /// `LanguageFeature`. Command-line boundaries use this to refuse toggles that would otherwise
    /// be recorded by name without changing compilation semantics.
    pub fn models(name: &str) -> bool {
        MODELED_FEATURES.binary_search(&name).is_ok()
    }

    /// Whether enabling `name` in a compilation for `target` changes nothing krusty does not model:
    /// the feature is modeled, only other platforms' checkers consult it, or every effect it has is
    /// gated off by a feature these settings enable.
    pub fn models_enabled(&self, name: &str, target: CompilationTarget) -> bool {
        Self::models(name)
            || self
                .table()
                .get(name)
                .is_some_and(|feature| feature.is_inert_for(target))
            || SUBSUMED_FEATURES
                .iter()
                .any(|&(feature, by)| feature == name && self.has(by))
    }

    /// Whether `name` is on at this language/API level before any explicit setting
    /// (kotlinc's `isEnabledByDefault`).
    pub fn is_enabled_by_default(&self, name: &str, api_version: LanguageVersion) -> bool {
        self.table().get(name).is_some_and(|feature| {
            feature.is_enabled_by_default(self.language_version, api_version)
        })
    }

    /// `-api-version`: the newest `@SinceKotlin` level a declaration may require.
    pub const fn api_version(&self) -> LanguageVersion {
        self.api_version
    }

    /// The public source-language level from which this feature baseline was derived.
    ///
    /// Ordered feature overrides do not replace the language level: consumers that implement a
    /// language-level semantic transition must read this fact instead of introducing a second
    /// compiler-specific switch.
    pub const fn language_version(&self) -> LanguageVersion {
        self.language_version
    }

    pub fn new() -> Self {
        Self::default()
    }

    /// Whether `name` (a kotlinc `LanguageFeature` identifier) is enabled.
    pub fn has(&self, name: &str) -> bool {
        self.enabled.contains(name)
    }

    /// The message of kotlinc's `UNSUPPORTED_FEATURE` for a construct that needs the feature
    /// `name`, or `None` when these settings enable it. The message is the one kotlinc's
    /// `LanguageFeatureMessageRenderer` renders: an experimental feature, one a later language
    /// version enables, or one these settings disable.
    pub fn unsupported_message(&self, name: &str) -> Option<String> {
        if self.has(name) {
            return None;
        }
        // A release older than the feature cannot enable it; it is worded as the earliest
        // supported release that declares it renders it.
        let feature = std::iter::once(self.release())
            .chain(crate::kotlin_version::KotlinVersion::supported())
            .filter_map(FeatureTable::for_version)
            .find_map(|table| table.get(name))
            .unwrap_or_else(|| panic!("no supported kotlinc has the language feature {name}"));
        let presentable = &feature.presentable_name;
        if feature.test_only {
            return Some(format!("The feature \"{presentable}\" is unsupported."));
        }
        let message = match feature.since_version {
            None => {
                let default_flag = format!("-XXLanguage:+{name}");
                let flag = feature.flag.as_deref().unwrap_or(&default_flag);
                format!(
                    "The feature \"{presentable}\" is experimental and should be enabled explicitly. \
                     This can be done by supplying the compiler argument '{flag}', but note that no \
                     stability guarantees are provided."
                )
            }
            Some(since) if since > self.language_version => format!(
                "The feature \"{presentable}\" is only available since language version {since}"
            ),
            Some(_) => format!("The feature \"{presentable}\" is disabled"),
        };
        Some(message)
    }

    pub fn enable(&mut self, name: &str) {
        self.set(name, true);
    }

    pub fn disable(&mut self, name: &str) {
        self.set(name, false);
    }

    /// Record an explicit feature state, overriding the language-version default.
    pub fn set(&mut self, name: &str, enabled: bool) {
        if enabled {
            self.enabled.insert(name.to_string());
        } else {
            self.enabled.remove(name);
        }
        self.specific.insert(name.to_string(), enabled);
    }

    /// The reference release whose feature table supplies the defaults.
    pub fn release(&self) -> KotlinVersion {
        self.reference.release()
    }

    /// The reference profile this compilation reproduces.
    pub fn reference(&self) -> ReferenceProfile {
        self.reference
    }

    /// These features fixing `fixes` of the reference release's quirks.
    pub fn with_fixes(mut self, fixes: QuirkFixes) -> Self {
        self.reference = self.reference.with_fixes(fixes);
        self
    }

    /// kotlinc's `toDeprecationWarningMessage` for a diagnostic this compilation's selected
    /// release turns into an error. `None` means that release predates the split deprecation
    /// diagnostic and reports the construct as an ordinary error.
    pub fn deprecation_warning_message(&self, feature: &str, message: &str) -> Option<String> {
        self.deprecation_warning_format(feature)
            .map(|format| format.message(message))
    }

    /// The release-owned formatting policy for a deprecation diagnostic whose leading message is
    /// only known when the checker has selected the declaration involved.
    pub fn deprecation_warning_format(&self, feature: &str) -> Option<DeprecationWarningFormat> {
        let link = if self
            .reference
            .has(crate::kotlin_version::Quirk::DeprecationWarningLinkEndsTheSentence)
        {
            DeprecationLinkStyle::Sentence
        } else {
            DeprecationLinkStyle::Labelled
        };
        self.table()
            .get(feature)
            .map(|feature| feature.deprecation_warning_format(link))
    }

    /// The explicitly set features and their states, by name.
    pub fn explicit_settings(&self) -> impl Iterator<Item = (&str, bool)> {
        self.specific
            .iter()
            .map(|(name, &enabled)| (name.as_str(), enabled))
    }

    /// Whether `name` was set explicitly.
    pub fn is_explicit(&self, name: &str) -> bool {
        self.specific.contains_key(name)
    }

    /// Whether both enable exactly the same features, whatever was set explicitly.
    pub fn enables_same_features(&self, other: &Self) -> bool {
        self.enabled == other.enabled
    }

    /// Enable every feature enabled in `other`.
    pub fn extend(&mut self, other: &Self) {
        // A feature `other` enables that this set has off, by default or explicitly, is now
        // explicitly on: these defaults no longer account for it.
        for name in &other.enabled {
            if self.enabled.insert(name.clone()) || self.specific.get(name) == Some(&false) {
                self.specific.insert(name.clone(), true);
            }
        }
        for (name, &enabled) in &other.specific {
            if enabled {
                self.specific.insert(name.clone(), true);
            }
        }
        self.opted_in.extend(other.opted_in.iter().cloned());
    }

    /// Accept the opt-in requirement of the marker with this dotted fully qualified name module-wide,
    /// as kotlinc's `-opt-in=<fq name>` does.
    pub fn opt_in(&mut self, marker: &str) {
        self.opted_in.insert(marker.to_string());
    }

    /// The dotted fully qualified names of the markers accepted module-wide.
    pub fn opted_in(&self) -> impl Iterator<Item = &str> {
        self.opted_in.iter().map(String::as_str)
    }

    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.enabled.iter().map(String::as_str)
    }

    /// Apply the payload of a `// LANGUAGE:` test directive: whitespace- or comma-separated
    /// `+Feature` / `-Feature` tokens (`+` enables, `-` disables). Command-line arguments are read
    /// by kotlinc's rules in the command line's `language_settings`, never here.
    pub fn apply_directive(&mut self, payload: &str) {
        for tok in payload.split([' ', ',', '\t']).filter(|s| !s.is_empty()) {
            let (sign, name) = match tok.as_bytes().first() {
                Some(b'+' | b'-') => tok.split_at(1),
                _ => continue,
            };
            for spelling in self.table().spellings_in_release(name) {
                self.set(spelling, sign == "+");
            }
        }
    }

    /// The features `src` compiles under: these, with its directives applied. A source without
    /// directives borrows these instead of copying them.
    pub fn for_source(&self, src: &str) -> std::borrow::Cow<'_, LangFeatures> {
        let has_directive = src.lines().enumerate().any(|(index, line)| {
            let line = directive_source_line(index, line).trim_start();
            SOURCE_DIRECTIVES
                .iter()
                .any(|directive| line.starts_with(directive))
        });
        if !has_directive {
            return std::borrow::Cow::Borrowed(self);
        }
        let mut features = self.clone();
        features.apply_source_directives(src);
        std::borrow::Cow::Owned(features)
    }

    /// Collect every `// LANGUAGE:` directive in a source file. This is how the kotlinc test
    /// infrastructure (and thus our conformance harness) specifies the flags a test compiles under.
    pub fn apply_source_directives(&mut self, src: &str) {
        for (index, line) in src.lines().enumerate() {
            let l = directive_source_line(index, line).trim_start();
            if let Some(rest) = l.strip_prefix(LANGUAGE_DIRECTIVE) {
                self.apply_directive(rest);
            }
            // `// ASSERTIONS_MODE: always-enable|always-disable` — kotlinc's `-Xassertions` mode for the
            // `assert(...)` intrinsic (modeled as pseudo-features so it flows like any other directive).
            if let Some(rest) = l.strip_prefix(ASSERTIONS_MODE_DIRECTIVE) {
                self.apply_assertions_mode(rest.trim());
            }
            // `// EXPLICIT_API_MODE: STRICT|WARNING` — kotlinc's `-Xexplicit-api` analysis mode,
            // carried the same way.
            if let Some(rest) = l.strip_prefix(EXPLICIT_API_MODE_DIRECTIVE) {
                self.apply_explicit_api_mode(&rest.trim().to_ascii_lowercase());
            }
            // `// HEADER_MODE` — kotlinc's `-Xheader-mode`.
            if l.trim_end() == HEADER_MODE_DIRECTIVE {
                self.enable(HEADER_MODE);
            }
            // `// RETURN_VALUE_CHECKER_MODE: FULL|CHECKER|DISABLED` — the test infrastructure's
            // spelling of `-Xreturn-value-checker`, which names kotlinc's enum constants.
            if let Some(rest) = l.strip_prefix(RETURN_VALUE_CHECKER_MODE_DIRECTIVE) {
                match rest.trim() {
                    "FULL" => self.apply_return_value_checker_mode("full"),
                    "CHECKER" => self.apply_return_value_checker_mode("check"),
                    "DISABLED" => self.apply_return_value_checker_mode("disable"),
                    _ => false,
                };
            }
            // `// OPT_IN: a.B, c.D` — the test infrastructure's spelling of `-opt-in` per marker.
            if let Some(rest) = l.strip_prefix(OPT_IN_DIRECTIVE) {
                for marker in rest.split([' ', ',', '\t']).filter(|s| !s.is_empty()) {
                    self.opt_in(marker);
                }
            }
        }
    }

    /// Select kotlinc's explicit API mode (`strict`, `warning`, or `disable`), an analysis mode
    /// rather than a language feature. Returns `false` for any other spelling.
    pub fn apply_explicit_api_mode(&mut self, mode: &str) -> bool {
        self.disable("ExplicitApiStrict");
        self.disable("ExplicitApiWarning");
        match mode {
            "strict" => self.enable("ExplicitApiStrict"),
            "warning" => self.enable("ExplicitApiWarning"),
            "disable" => {}
            _ => return false,
        }
        true
    }

    /// Select kotlinc's return value checker mode (`-Xreturn-value-checker`), an analysis mode
    /// rather than a language feature. `default` clears an explicit choice, so the language
    /// version decides (see [`Self::return_value_checker_mode`]). Returns `false` for any other
    /// spelling.
    pub fn apply_return_value_checker_mode(&mut self, mode: &str) -> bool {
        const MODES: [&str; 3] = [
            RETURN_VALUE_CHECKER_DISABLED,
            RETURN_VALUE_CHECKER_CHECK,
            RETURN_VALUE_CHECKER_FULL,
        ];
        let selected = match mode {
            "default" => None,
            "disable" => Some(RETURN_VALUE_CHECKER_DISABLED),
            "check" => Some(RETURN_VALUE_CHECKER_CHECK),
            "full" => Some(RETURN_VALUE_CHECKER_FULL),
            _ => return false,
        };
        for name in MODES {
            self.disable(name);
        }
        if let Some(name) = selected {
            self.enable(name);
            // kotlinc enables the feature `val _ = …` needs with any mode that checks.
            if name != RETURN_VALUE_CHECKER_DISABLED {
                self.enable("UnnamedLocalVariables");
            }
        }
        true
    }

    /// The return value checker mode in effect: the one `-Xreturn-value-checker` selected, else
    /// `check` from the release that made the checker stable and `disable` before it.
    pub fn return_value_checker_mode(&self) -> ReturnValueCheckerMode {
        if self.has(RETURN_VALUE_CHECKER_FULL) {
            ReturnValueCheckerMode::Full
        } else if self.has(RETURN_VALUE_CHECKER_CHECK) {
            ReturnValueCheckerMode::Checker
        } else if self.has(RETURN_VALUE_CHECKER_DISABLED) {
            ReturnValueCheckerMode::Disabled
        } else if self.has("ReturnValueCheckerIsStable") {
            ReturnValueCheckerMode::Checker
        } else {
            ReturnValueCheckerMode::Disabled
        }
    }

    /// Select kotlinc's explicit return types mode (`-XXexplicit-return-types`: `strict`,
    /// `warning`, or `disable`), the return-type half of explicit API mode. Returns `false` for any
    /// other spelling.
    pub fn apply_explicit_return_types_mode(&mut self, mode: &str) -> bool {
        self.disable("ExplicitReturnTypesStrict");
        self.disable("ExplicitReturnTypesWarning");
        match mode {
            "strict" => self.enable("ExplicitReturnTypesStrict"),
            "warning" => self.enable("ExplicitReturnTypesWarning"),
            "disable" => {}
            _ => return false,
        }
        true
    }

    /// Select one of kotlinc's `-Xassertions` modes for `assert(...)`, carried as pseudo-features.
    /// Returns `false`, changing nothing, for any other spelling.
    pub fn apply_assertions_mode(&mut self, mode: &str) -> bool {
        let Some(&(_, feature, _)) = ASSERTION_MODES
            .iter()
            .find(|(spelling, ..)| *spelling == mode)
        else {
            return false;
        };
        for (_, other, _) in ASSERTION_MODES {
            self.disable(other);
        }
        self.enable(feature);
        true
    }

    /// How a `-Xassertions` mode compiles `assert(...)`, or `None` for the platform default.
    pub fn assertions(&self) -> Option<AssertionCompilation> {
        ASSERTION_MODES
            .iter()
            .find(|(_, feature, _)| self.has(feature))
            .map(|&(.., mode)| mode)
    }

    /// Collect every `// LANGUAGE:` directive in a source file.
    pub fn from_source(src: &str) -> Self {
        let mut f = Self::default();
        f.apply_source_directives(src);
        f
    }

    /// [`Self::from_source`] over [`Self::from_environment`], for a harness that mirrors a
    /// provisioned kotlinc, fixing the quirks the test names
    /// ([`QuirkFixes::from_test_directives`]).
    ///
    /// # Panics
    ///
    /// When a quirk-fix directive names no quirk of its kind: the test itself is wrong.
    pub fn from_source_in_environment(src: &str) -> Self {
        let fixes = QuirkFixes::from_test_directives(src).unwrap_or_else(|error| panic!("{error}"));
        let mut f = Self::from_environment().with_fixes(fixes);
        f.apply_source_directives(src);
        f
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_directives_follow_the_selected_release_feature_names() {
        let mut current = LangFeatures::for_release_default(KotlinVersion::V2_5_0);
        current.apply_directive("+CompanionBlocksAndExtensions -CompanionBlocks");
        assert!(current.has("CompanionExtensions"));
        assert!(!current.has("CompanionBlocks"));

        let mut older = LangFeatures::for_release_default(KotlinVersion::V2_4_21);
        older.apply_directive("+CompanionBlocks");
        assert!(older.has("CompanionBlocksAndExtensions"));
        older.apply_directive("-CompanionExtensions");
        assert!(!older.has("CompanionBlocksAndExtensions"));
    }

    #[test]
    fn a_release_default_uses_that_releases_latest_stable_language_level() {
        // `UnnamedLocalVariables` is stable since 2.5: a 2.5.0 compiler enables it by default,
        // a 2.4 one does not.
        assert!(
            LangFeatures::for_release_default(KotlinVersion::V2_5_0).has("UnnamedLocalVariables")
        );
        assert!(
            !LangFeatures::for_release_default(KotlinVersion::V2_4_21).has("UnnamedLocalVariables")
        );
    }

    #[test]
    fn a_return_value_checker_directive_selects_the_checker_mode() {
        for (spelling, mode) in [
            ("FULL", ReturnValueCheckerMode::Full),
            ("CHECKER", ReturnValueCheckerMode::Checker),
            ("DISABLED", ReturnValueCheckerMode::Disabled),
        ] {
            let features = LangFeatures::new()
                .for_source(&format!(
                    "// RETURN_VALUE_CHECKER_MODE: {spelling}\nfun f() {{}}\n"
                ))
                .into_owned();
            assert_eq!(features.return_value_checker_mode(), mode, "{spelling}");
        }
    }

    #[test]
    fn a_leading_byte_order_mark_does_not_hide_a_language_directive() {
        let module = LangFeatures::for_release_default(KotlinVersion::V2_4_21);
        let marked =
            module.for_source("\u{feff}// LANGUAGE: +NameBasedDestructuring\nfun f() {}\n");
        assert!(marked.has("NameBasedDestructuring"));
        let program = module.for_source("\u{feff}fun box() = \"OK\"\n");
        assert!(!program.has("NameBasedDestructuring"));
        let later = module.for_source("fun f() {}\n\u{feff}// LANGUAGE: +NameBasedDestructuring\n");
        assert!(!later.has("NameBasedDestructuring"));
    }

    #[test]
    fn a_source_without_directives_borrows_the_module_features() {
        let module = LangFeatures::new();
        let features = module.for_source("fun answer(): Int = 42\n");
        assert!(matches!(features, std::borrow::Cow::Borrowed(_)));
    }

    #[test]
    fn a_source_with_directives_applies_them_to_a_copy() {
        let module = LangFeatures::new();
        let features = module.for_source(
            "  // LANGUAGE: +NameBasedDestructuring\n// OPT_IN: example.Marker\nfun f() {}\n",
        );
        let mut expected = LangFeatures::new();
        expected.apply_directive("+NameBasedDestructuring");
        expected.opt_in("example.Marker");
        assert!(matches!(features, std::borrow::Cow::Owned(_)));
        assert_eq!(*features, expected);
        for directive in SOURCE_DIRECTIVES {
            assert!(matches!(
                module.for_source(&format!("{directive} x\n")),
                std::borrow::Cow::Owned(_)
            ));
        }
    }

    #[test]
    fn directive_enables_and_disables() {
        let mut f = LangFeatures::new();
        f.apply_directive("+NameBasedDestructuring +Other");
        assert!(f.has("NameBasedDestructuring"));
        assert!(f.has("Other"));
        f.apply_directive("-Other");
        assert!(!f.has("Other"));
    }

    #[test]
    fn from_source_reads_language_lines() {
        let src = "// WITH_STDLIB\n// LANGUAGE: +NameBasedDestructuring\nfun box() = \"OK\"\n";
        let f = LangFeatures::from_source(src);
        assert!(f.has("NameBasedDestructuring"));
    }

    #[test]
    fn source_directives_are_applied_over_project_features() {
        let mut features = LangFeatures::new();
        features.enable("ProjectFeature");
        features.apply_source_directives(
            "// LANGUAGE: -ProjectFeature +SourceFeature\nfun box() = \"OK\"\n",
        );
        assert!(!features.has("ProjectFeature"));
        assert!(features.has("SourceFeature"));
    }

    /// Modeled before any supported release defines them: kotlinc added the feature in a release
    /// krusty does not support yet. An entry leaves this list when a supported release's table
    /// gains the feature, and the test below fails until it does.
    const AHEAD_OF_SUPPORTED_RELEASES: &[&str] = &[];

    #[test]
    fn modeled_features_are_sorted_kotlinc_features() {
        assert!(MODELED_FEATURES.windows(2).all(|pair| pair[0] < pair[1]));
        let tables: Vec<_> = crate::kotlin_version::KotlinVersion::modeled()
            .into_iter()
            .map(|version| FeatureTable::for_version(version).unwrap())
            .collect();
        for name in MODELED_FEATURES {
            let known = tables.iter().any(|table| table.get(name).is_some());
            if AHEAD_OF_SUPPORTED_RELEASES.contains(name) {
                assert!(
                    !known,
                    "{name} is now a feature of a supported release: drop it from \
                     AHEAD_OF_SUPPORTED_RELEASES"
                );
            } else {
                assert!(known, "{name} is not a kotlinc language feature");
            }
        }
        for name in AHEAD_OF_SUPPORTED_RELEASES {
            assert!(
                MODELED_FEATURES.contains(name),
                "{name} is not modeled, so it does not belong in AHEAD_OF_SUPPORTED_RELEASES"
            );
        }
    }

    #[test]
    fn modeled_features_are_the_frontend_and_backend_capability_boundary() {
        assert!(LangFeatures::models("ContextParameters"));
        assert!(LangFeatures::models("FullValueClasses"));
        assert!(LangFeatures::models(
            "AllowEagerSupertypeAccessibilityChecks"
        ));
        assert!(LangFeatures::models(
            "ForbidNonLiteralStringArgumentsForCompilerRequiredAnnotationParameters"
        ));
        assert!(LangFeatures::models(
            "ForbidTypeAliasToCompilerRequiredAnnotation"
        ));
        assert!(!LangFeatures::models("JsStaticInInterface"));
    }

    #[test]
    fn language_level_enables_features_stable_in_2_4() {
        let features = LangFeatures::for_release_default(KotlinVersion::V2_4_21);
        for name in [
            "AllowAccessToProtectedFieldFromSuperCompanion",
            "BareArrayClassLiteral",
            "ContextParameters",
            "EnumEntries",
            "ExplicitBackingFields",
            "MultiDollarInterpolation",
            "PrioritizedEnumEntries",
            "WhenGuards",
        ] {
            assert!(features.has(name), "{name} is stable in 2.4");
        }
        for name in [
            "ContextReceivers",
            "DataClassCopyRespectsConstructorVisibility",
            "ExplicitContextArguments",
            "NameBasedDestructuring",
        ] {
            assert!(!features.has(name), "{name} stays opt-in");
        }
    }

    #[test]
    fn an_older_language_level_enables_only_features_stable_by_that_level() {
        let features = LangFeatures::for_language_version(LanguageVersion::V2_2);
        for name in [
            "AllowAccessToProtectedFieldFromSuperCompanion",
            "BareArrayClassLiteral",
            "EnumEntries",
            "MultiDollarInterpolation",
            "PrioritizedEnumEntries",
            "WhenGuards",
        ] {
            assert!(features.has(name), "{name} is stable by 2.2");
        }
        for name in [
            "ContextParameters",
            "ExplicitBackingFields",
            "ExplicitContextArguments",
            "NameBasedDestructuring",
        ] {
            assert!(!features.has(name), "{name} is not stable in 2.2");
        }
    }

    #[test]
    fn experimental_language_levels_enable_their_standard_feature_baseline() {
        let experimental_in_24 = LangFeatures::for_language_version_in_release(
            KotlinVersion::V2_4_21,
            LanguageVersion::V2_5,
        );
        let experimental_in_25 = LangFeatures::for_language_version_in_release(
            KotlinVersion::V2_5_0,
            LanguageVersion::V2_6,
        );
        for features in [experimental_in_24, experimental_in_25] {
            assert!(features.has("ExplicitContextArguments"));
            assert!(features.has("NameBasedDestructuring"));
            assert!(features.has("ContextParameters"));
        }
        let stable_in_25 = LangFeatures::for_release_default(KotlinVersion::V2_5_0);
        assert!(stable_in_25.has("NameBasedDestructuring"));
        assert!(!stable_in_25.has("ExplicitContextArguments"));
    }

    #[test]
    fn stable_features_can_be_disabled_and_reenabled() {
        let mut features = LangFeatures::new();
        assert!(features.has("MultiDollarInterpolation"));
        features.apply_directive("-MultiDollarInterpolation");
        assert!(!features.has("MultiDollarInterpolation"));
        features.apply_directive("+MultiDollarInterpolation");
        assert!(features.has("MultiDollarInterpolation"));
    }

    #[test]
    fn an_older_api_version_keeps_api_gated_features_off() {
        // `EnumEntries` is a language 1.9 feature that also needs API 1.8; every supported API
        // reaches it. `AnnotationsInMetadata` needs language 2.4 and API 1.0.
        let features = LangFeatures::for_versions(LanguageVersion::V2_4, LanguageVersion::V2_0);
        assert!(features.has("EnumEntries"));
        assert!(features.has("AnnotationsInMetadata"));
        let older = LangFeatures::for_versions(LanguageVersion::V2_2, LanguageVersion::V2_2);
        assert!(!older.has("AnnotationsInMetadata"));
    }

    #[test]
    fn pre_release_follows_the_language_version_and_explicit_unreleased_features() {
        for (release, experimental, companion_feature) in [
            (
                KotlinVersion::V2_4_21,
                LanguageVersion::V2_5,
                "CompanionBlocksAndExtensions",
            ),
            (
                KotlinVersion::V2_5_0,
                LanguageVersion::V2_6,
                "CompanionExtensions",
            ),
        ] {
            assert!(
                LangFeatures::for_language_version_in_release(release, experimental)
                    .is_pre_release()
            );
            let mut features = LangFeatures::for_release_default(release);
            assert!(!features.is_pre_release());
            features.enable("NameBasedDestructuring");
            assert!(!features.is_pre_release(), "no pre-release marker");
            features.enable(companion_feature);
            assert!(features.is_pre_release());
            features.disable(companion_feature);
            assert!(
                !features.is_pre_release(),
                "a disabled feature forces nothing"
            );
        }
    }

    #[test]
    fn value_class_recursion_deprecation_is_reported() {
        const FEATURE: &str = "ForbidValueClassRecursionViaTypeParameters";
        const MESSAGE: &str = "value class cannot be recursive.";
        for release in KotlinVersion::modeled() {
            // The link ends the sentence until 2.5.0, which labels it and drops the period.
            let link = if release >= KotlinVersion::V2_5_0 {
                "See: https://youtrack.jetbrains.com/issue/KT-85848"
            } else {
                "See https://youtrack.jetbrains.com/issue/KT-85848."
            };
            assert_eq!(
                LangFeatures::for_release(release, LanguageVersion::V2_4, LanguageVersion::V2_4)
                    .deprecation_warning_message(FEATURE, MESSAGE),
                Some(format!(
                    "value class cannot be recursive. This will become an error in language \
                     version 2.5. {link}"
                )),
                "{release}"
            );
        }
    }

    #[test]
    fn unsupported_features_are_worded_like_kotlincs_renderer() {
        let mut features = LangFeatures::for_language_version(LanguageVersion::V2_4);
        let message = |features: &LangFeatures, name| features.unsupported_message(name);
        for release in KotlinVersion::modeled() {
            let features =
                LangFeatures::for_release(release, LanguageVersion::V2_4, LanguageVersion::V2_4);
            assert_eq!(
                message(&features, "StrictEquals").as_deref(),
                Some("The feature \"strict equals\" is unsupported."),
                "{release}"
            );
        }
        assert_eq!(message(&features, "MultiDollarInterpolation"), None);
        features.disable("MultiDollarInterpolation");
        assert_eq!(
            message(&features, "MultiDollarInterpolation").as_deref(),
            Some("The feature \"multi dollar interpolation\" is disabled")
        );
        assert_eq!(
            message(&features, "NameBasedDestructuring").as_deref(),
            Some("The feature \"name based destructuring\" is only available since language version 2.5")
        );
        assert_eq!(
            message(&features, "CollectionLiterals").as_deref(),
            Some(
                "The feature \"collection literals\" is experimental and should be enabled explicitly. \
                 This can be done by supplying the compiler argument '-Xcollection-literals', but note \
                 that no stability guarantees are provided."
            )
        );
    }
}
