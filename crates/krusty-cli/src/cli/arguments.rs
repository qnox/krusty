//! Applying parsed kotlinc arguments to [`Options`]: the arguments krusty implements, the language
//! settings they select, and the source inputs.

use std::path::PathBuf;

use krusty::kotlin_version::{KotlinVersion, QuirkFixes};
use krusty::language_settings::LanguageSettings;
use krusty::language_version::LanguageVersion;
use krusty_jvm::ir_emit::{JvmDefaultMode, LambdaMode, StringConcatMode, WhenExpressionMode};

use krusty::features::{CompilationTarget, FeatureTable, LangFeatures, LanguageVersionPolicy};

use super::fragments::FragmentArguments;
use super::{
    jvm_target_to_major, language_features, supported_kotlin_versions, CliWarning, Options,
};
use crate::kotlinc_arguments::{ArgumentSpec, Catalog, Occurrence, Recorded, Value};

/// Record a `-jvm-default`/`-Xjvm-default` value, reporting one krusty does not model instead of
/// silently compiling under a different interface shape than the build asked for.
fn apply_jvm_default(
    opts: &mut Options,
    flag: &str,
    value: &str,
    parse_value: fn(&str) -> Option<JvmDefaultMode>,
) {
    // An unknown value is fatal. Merely recording it as an ignored option would let the driver
    // continue with `Enable`, silently emitting a different interface shape than the invocation
    // requested. Every value kotlinc accepts is emitted, so there is no second rejection class.
    match parse_value(value) {
        Some(mode) => {
            opts.jvm_default = mode;
            opts.jvm_default_explicit = true;
        }
        None => opts
            .errors
            .push(format!("invalid value '{value}' for {flag}")),
    }
}

fn supported_stamp_levels() -> String {
    LanguageVersion::supported_metadata_stamps_text()
}

/// Parse a `major.minor` level on the shared stamp contract. Anything else — a patch segment,
/// a sign, or a level outside the internal 2.0 through 2.4 stamp domain — is unknown.
fn parse_metadata_level(value: &str) -> Option<[i32; 3]> {
    LanguageVersion::parse_supported_metadata_stamp(value).map(LanguageVersion::metadata_version)
}

/// The configuration warnings in kotlinc's order: the pre-release notice for manual feature
/// settings, language/API version status, argument lifecycle, then redundant feature arguments.
fn settings_warnings(
    settings: &LanguageSettings,
    pre_release: Option<CliWarning>,
    redundant: Vec<CliWarning>,
    progressive: bool,
    suppress_version_warnings: bool,
    lifecycle: Vec<CliWarning>,
) -> Vec<CliWarning> {
    let mut warnings: Vec<CliWarning> = pre_release.into_iter().collect();
    if !suppress_version_warnings {
        warnings.extend(version_warnings(settings));
        if progressive {
            warnings.extend(progressive_warning(settings));
        }
    }
    warnings.extend(lifecycle);
    warnings.extend(redundant);
    warnings
}

/// kotlinc's `checkProgressiveMode` warning, its generic `COMPILER_ARGUMENTS_WARNING`.
fn progressive_warning(settings: &LanguageSettings) -> Option<CliWarning> {
    let latest_stable = settings.features.versions().latest_stable();
    (settings.language_version < latest_stable).then(|| CliWarning {
        name: Some(krusty::diag::names::COMPILER_ARGUMENTS_WARNING),
        leveled: true,
        message: format!(
            "'-progressive' is meaningful only for the latest language version ({latest_stable}), \
             while this build uses {}\nCompiler behavior in such mode is undefined; consider \
             moving to the latest stable version or turning off progressive mode.",
            settings.language_version
        ),
    })
}

/// kotlinc's `checkOutdatedVersions` (one deprecation, the language version's before the API
/// version's) and `checkLanguageVersionIsStable`, over the reference release's recorded policy.
fn version_warnings(settings: &LanguageSettings) -> Vec<CliWarning> {
    let versions = settings.features.versions();
    let status = |version, api: bool| {
        if api {
            versions.api(version)
        } else {
            versions.language(version)
        }
        .unwrap_or_else(|| panic!("version {version} is outside the release's policy"))
    };
    let deprecated = |version, api: bool| {
        let kind = if api { "API" } else { "Language" };
        CliWarning {
            name: Some(krusty::diag::names::DEPRECATED_LANGUAGE_VERSION),
            leveled: true,
            message: format!(
                "{kind} version {version} is deprecated and its support will be removed in a \
                 future version of Kotlin. Update the version to {}.",
                versions.first_non_deprecated(api)
            ),
        }
    };
    let mut warnings = Vec::new();
    let language = status(settings.language_version, false);
    let api = status(settings.api_version, true);
    let retired = language.unsupported || api.unsupported;
    if !retired && language.deprecated {
        warnings.push(deprecated(settings.language_version, false));
    } else if !retired && api.deprecated {
        warnings.push(deprecated(settings.api_version, true));
    }
    if !language.stable {
        warnings.push(CliWarning {
            name: Some(krusty::diag::names::EXPERIMENTAL_LANGUAGE_VERSION),
            leveled: true,
            message: format!(
                "Language version {} is experimental, there are no backwards compatibility \
                 guarantees for new language and library features. Use the stable version {} \
                 instead.",
                settings.language_version,
                versions.latest_stable()
            ),
        });
    }
    warnings
}

/// The separator `-classpath` entries are split on: `;` on Windows, `:` elsewhere, as kotlinc.
pub const CLASSPATH_SEPARATOR: char = if cfg!(windows) { ';' } else { ':' };

/// Split a classpath string on the platform separator.
fn split_classpath(v: &str) -> Vec<PathBuf> {
    v.split(CLASSPATH_SEPARATOR)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .collect()
}

/// `-Xkotlin-reference-version` is krusty's own argument: it selects the kotlinc release whose
/// argument table parses everything else, so it is read before that table is chosen.
pub(super) fn take_reference_version(arguments: Vec<String>, opts: &mut Options) -> Vec<String> {
    let mut rest = Vec::with_capacity(arguments.len());
    let mut sources_only = false;
    for argument in arguments {
        sources_only |= argument == "--";
        let value = (!sources_only)
            .then(|| argument.strip_prefix("-Xkotlin-reference-version="))
            .flatten();
        let Some(value) = value else {
            rest.push(argument);
            continue;
        };
        match KotlinVersion::parse(value)
            .filter(|version| KotlinVersion::supported().contains(version))
        {
            Some(version) => opts.kotlin_reference_version = Some(version),
            // A release kotlinc has and krusty does not support is krusty's limit, which a build
            // tool hands to kotlinc.
            None => opts.refuse(format!(
                "-Xkotlin-reference-version={value} names no supported Kotlin release \
                 (supported: {})",
                supported_kotlin_versions()
            )),
        }
    }
    rest
}

/// `-Xfix-kotlinc-defects`, `-Xjvm-platform-behavior` and `-Xkotlinc-native-runtime` are krusty's
/// own arguments, which kotlinc does not have: the compilation fixes those quirks of the reference
/// release instead of reproducing them, or reproduces the Native runtime details it otherwise
/// leaves out ([`QuirkFixes::from_argument`]).
pub(super) fn take_quirk_fixes(arguments: Vec<String>, opts: &mut Options) -> Vec<String> {
    let mut rest = Vec::with_capacity(arguments.len());
    let mut sources_only = false;
    for argument in arguments {
        sources_only |= argument == "--";
        // The JVM is kotlinc-compatible already; Kotlin/Native reads the choice from the options.
        if !sources_only && argument == krusty::kotlin_version::KOTLINC_COMPATIBLE {
            opts.kotlinc_compatible = true;
            continue;
        }
        match QuirkFixes::from_argument(&argument).filter(|_| !sources_only) {
            Some(Ok(fixes)) => opts.quirk_fixes = opts.quirk_fixes.union(fixes),
            Some(Err(error)) => opts.errors.push(error),
            None => rest.push(argument),
        }
    }
    rest
}

/// The language and API settings read from the command line, applied once every argument is known
/// so explicit `-XXLanguage` overrides stay ordered independently of where the versions appear.
#[derive(Default)]
pub(super) struct ParsedSettings {
    language_version: Option<String>,
    /// The last `-jvm-target` and `-Xjdk-release` values, settled together by [`finish_jvm_target`].
    jvm_target: Option<String>,
    jdk_release: Option<String>,
    valhalla_value_classes: bool,
    api_version: Option<String>,
    /// The `-XXLanguage` values (`+Feature`, `-Feature`) in command-line order, which kotlinc
    /// applies last so they override everything else.
    manual_feature_values: Vec<String>,
    progressive: bool,
    /// The last `-Werror` and `-nowarn` values, settled together by [`finish_warning_policy`].
    all_warnings_as_errors: bool,
    suppress_warnings: bool,
    /// `-Xfragments` and `-Xfragment-sources`, checked against the free arguments once all are read.
    pub(super) fragments: FragmentArguments,
}

/// The error for an argument krusty refuses ([`crate::kotlinc_arguments::Disposition::Unsupported`]).
pub(super) fn unsupported(occurrence: &Occurrence) -> String {
    format!(
        "krusty does not implement the kotlinc argument '{}'",
        rendered(occurrence)
    )
}

/// The argument as kotlinc would spell it, for the note that krusty dropped it.
pub(super) fn rendered(occurrence: &Occurrence) -> String {
    let name = &occurrence.spec.name;
    match &occurrence.value {
        Value::Bool(true) => name.clone(),
        Value::Bool(false) => format!("{name}=false"),
        Value::String(value) => format!("{name}={value}"),
        Value::List(values) => format!("{name}={}", values.join(",")),
    }
}

pub(super) fn apply(
    opts: &mut Options,
    parsed: &mut ParsedSettings,
    occurrence: &Occurrence,
    reference_version: KotlinVersion,
) {
    let spec = occurrence.spec;
    let name = spec.name.as_str();
    let (flag, text, list) = match &occurrence.value {
        Value::Bool(flag) => (*flag, "", &[][..]),
        Value::String(text) => (true, text.as_str(), &[][..]),
        Value::List(values) => (true, "", values.as_slice()),
    };
    // `-XXLanguage` settings are read once every argument is known, after the `@Enables` and
    // `@Disables` arguments, which `finish_language_settings` reads from their recorded values.
    if name == "-XXLanguage" {
        parsed.manual_feature_values.extend(list.iter().cloned());
        return;
    }
    // `-Xmulti-platform` enables a language feature, which is read with the others; separate
    // compilation also needs to know it was written.
    if name == "-Xmulti-platform" {
        parsed.fragments.multi_platform = flag;
    }
    // The JVM switch also sets the backend configuration directly. Its language-feature
    // entry in newer releases is handled separately by finish_language_settings.
    if name == "-Xuse-inline-scopes-numbers" {
        opts.inline_scopes_numbers = flag;
        return;
    }
    if spec.changes_language_features() {
        return;
    }
    match name {
        "-d" => opts.dest = PathBuf::from(text),
        // A string argument: the last occurrence wins, as in kotlinc.
        "-classpath" => opts.classpath = split_classpath(text),
        "-Xfriend-paths" => opts.friend_paths.extend(
            list.iter()
                .filter(|path| !path.is_empty())
                .map(PathBuf::from),
        ),
        "-module-name" => opts.module_name = text.to_string(),
        "-Xfragments" => parsed.fragments.fragments.extend(list.iter().cloned()),
        "-Xfragment-sources" => parsed
            .fragments
            .fragment_sources
            .extend(list.iter().cloned()),
        "-Xfragment-refines" => parsed
            .fragments
            .fragment_refines
            .extend(list.iter().cloned()),
        "-Xfragment-dependency" => parsed
            .fragments
            .fragment_dependencies
            .extend(list.iter().cloned()),
        "-Xfragment-friend-dependency" => parsed
            .fragments
            .fragment_friend_dependencies
            .extend(list.iter().cloned()),
        "-Xseparate-kmp-compilation" => parsed.fragments.separate_compilation = flag,
        "-language-version" => parsed.language_version = Some(text.to_string()),
        "-api-version" => parsed.api_version = Some(text.to_string()),
        "-progressive" => parsed.progressive = flag,
        "-Werror" => parsed.all_warnings_as_errors = flag,
        "-nowarn" => parsed.suppress_warnings = flag,
        "-Xrender-internal-diagnostic-names" => {
            opts.diagnostic_names = if flag {
                krusty::diag::DiagnosticNames::Rendered
            } else {
                krusty::diag::DiagnosticNames::Hidden
            }
        }
        "-Xreport-all-warnings" => opts.report_all_warnings = flag,
        "-Xallow-no-source-files" => opts.allow_no_source_files = flag,
        "-Xmetadata-version" => match parse_metadata_level(text) {
            Some(version) => opts.metadata_version = Some(version),
            None => opts.errors.push(format!(
                "unknown metadata version: {text}\nSupported metadata versions: {}",
                supported_stamp_levels()
            )),
        },
        // `-Xwarning-level=<NAME>:<SEVERITY>` configures one exact diagnostic identity. Like
        // kotlinc, reject an unknown or repeated name; retaining an opaque spelling as an ignored
        // option would claim a warning policy the compiler never applies.
        "-Xwarning-level" => {
            for value in list {
                if let Err(error) = opts.warning_policy.configure(value, reference_version) {
                    opts.errors.push(error);
                }
            }
        }
        "-jdk-home" => opts.jdk_home = Some(PathBuf::from(text)),
        "-Xjvm-enable-preview" => opts.jvm_enable_preview = flag,
        "-Xvalhalla-value-classes" => parsed.valhalla_value_classes = flag,
        "-Xno-new-java-annotation-targets" => opts.no_new_java_annotation_targets = flag,
        "-Xno-param-assertions" => opts.no_param_assertions = flag,
        "-Xno-call-assertions" => opts.no_call_assertions = flag,
        "-Xno-receiver-assertions" => opts.no_receiver_assertions = flag,
        // `-Xlambdas` / `-Xsam-conversions` select how a lambda and a SAM conversion are realized:
        // `indy` is a `LambdaMetafactory` call site (kotlinc's default since 2.0), `class` gives each
        // lambda its own class extending `kotlin.jvm.internal.Lambda`. The two differ in the emitted
        // class SET, so each value selects its own emitter strategy rather than being advisory.
        "-Xlambdas" | "-Xsam-conversions" => {
            let mode = match text {
                "indy" => LambdaMode::Indy,
                "class" => LambdaMode::Class,
                _ => {
                    // kotlinc's words, including the stray dot that begins its second line.
                    opts.errors.push(format!(
                        "unknown `{name}` argument: {text}\n.Supported arguments: class, indy"
                    ));
                    return;
                }
            };
            if name == "-Xlambdas" {
                opts.lambda_modes.lambdas = mode;
            } else {
                opts.lambda_modes.sam_conversions = mode;
            }
        }
        "-no-stdlib" => opts.no_stdlib = flag,
        "-no-reflect" => opts.no_reflect = flag,
        "-no-jdk" => opts.no_jdk = flag,
        // Honor the target: it sets the emitted class-file version. An unrecognized value is
        // reported like any other ignored option rather than silently defaulting.
        "-jvm-target" => parsed.jvm_target = Some(text.to_string()),
        "-Xjdk-release" => parsed.jdk_release = Some(text.to_string()),
        // kotlinc's count of threads for independent work: `0` is one per core, which is what
        // krusty uses when the argument is absent. The errors are kotlinc's words.
        "-Xbackend-threads" => match text.parse::<i32>() {
            Ok(threads) if threads < 0 => opts
                .errors
                .push("-Xbackend-threads value cannot be negative".to_string()),
            Ok(threads) => {
                opts.worker_threads = usize::try_from(threads)
                    .ok()
                    .and_then(std::num::NonZeroUsize::new);
            }
            Err(_) => opts.errors.push(format!(
                "cannot parse -Xbackend-threads value: \"{text}\". Please use an integer number"
            )),
        },
        // `-jvm-default` decides the JVM shape of an interface's members with bodies; the legacy
        // `-Xjvm-default` spelling names the same three shapes differently.
        "-jvm-default" => apply_jvm_default(opts, name, text, JvmDefaultMode::parse),
        "-Xjvm-default" => apply_jvm_default(opts, name, text, JvmDefaultMode::parse_legacy),
        // kotlinc's `-X` help: suppress warnings about outdated, inconsistent, or experimental
        // language or API versions. A warning that is not queued cannot be promoted by
        // `-Xwarning-level` either.
        "-Xsuppress-version-warnings" => opts.suppress_version_warnings = flag,
        // `-Xexplicit-api=<mode>` requires public API to state its visibility and types. It
        // selects diagnostics, not a language feature, so `disable` is never redundant.
        "-Xexplicit-api" => {
            if matches!(text, "strict" | "warning" | "disable") {
                opts.explicit_api = Some(text.to_string());
            } else {
                opts.errors.push(format!(
                    "unknown value for parameter -Xexplicit-api: '{text}'. Value should be \
                     one of {{disable, strict, warning}}"
                ));
            }
        }
        // `-Xreturn-value-checker=<mode>` selects which unused return values are reported. Like
        // the explicit API mode it selects diagnostics, and `default` (the version's choice, from
        // 2.5) is a mode of its own rather than the absence of one.
        "-Xreturn-value-checker" => {
            let has_default = !krusty::kotlin_version::ReferenceProfile::of_release(reference_version)
                .has(krusty::kotlin_version::Quirk::ReturnValueCheckerHasNoDefaultMode);
            if matches!(text, "check" | "full" | "disable") || (has_default && text == "default") {
                opts.return_value_checker = Some(text.to_string());
            } else {
                opts.errors.push(format!(
                    "unknown value for parameter -Xreturn-value-checker: '{text}'. Value should \
                     be one of {{disable, check, full}}"
                ));
            }
        }
        // `-XXexplicit-return-types=<mode>` is the return-type half of `-Xexplicit-api`.
        "-XXexplicit-return-types" => {
            if matches!(text, "strict" | "warning" | "disable") {
                opts.explicit_return_types = Some(text.to_string());
            } else {
                opts.errors.push(format!(
                    "unknown value for parameter -XXexplicit-return-types: '{text}'. Value should \
                     be one of {{disable, strict, warning}}"
                ));
            }
        }
        // `-Xassertions` selects how `assert(...)` is compiled. krusty emits the two unconditional
        // modes and `legacy`, kotlinc's default; `jvm` names a runtime-checked shape it does not
        // reproduce yet.
        "-Xassertions" => match text {
            "always-enable" | "always-disable" | "legacy" => {
                opts.assertions = Some(text.to_string())
            }
            "jvm" => opts.refuse(format!(
                "{name}={text} selects an output shape krusty does not emit"
            )),
            _ => opts.errors.push(format!(
                "unknown assertions mode: {text}, supported modes: [always-enable, always-disable, jvm, legacy]"
            )),
        },
        // `-Xstring-concat` selects how a string concatenation is built. `inline`
        // (`StringBuilder`) is emitted at every target; both `indy` modes need JVM 9+.
        "-Xstring-concat" => match text {
            "inline" => opts.string_concat = StringConcatMode::Inline,
            "indy-with-constants" => opts.string_concat = StringConcatMode::IndyWithConstants,
            "indy" => opts.string_concat = StringConcatMode::Indy,
            _ => opts.errors.push(format!(
                "unknown `-Xstring-concat` mode: {text}\nSupported modes: inline, indy-with-constants, indy"
            )),
        },
        "-Xwhen-expressions" => match text {
            "inline" => opts.when_expressions = WhenExpressionMode::Inline,
            "indy" => opts.when_expressions = WhenExpressionMode::Indy,
            _ => opts.errors.push(format!(
                "unknown `-Xwhen-expressions` mode: {text}\nSupported modes: inline, indy"
            )),
        },
        "-Xjsr305" => {
            for value in list {
                if !opts.jsr305.accept(value) {
                    opts.errors
                        .push(format!("unknown `-Xjsr305` value: {value}"));
                }
            }
        }
        "-opt-in" => opts
            .opt_in
            .extend(list.iter().filter(|marker| !marker.is_empty()).cloned()),
        // Compiler plugins, in kotlinc's syntax. They are resolved against the extension registry
        // before compiling, never dropped: a plugin that changes the output must either run
        // natively or fail the compile.
        "-Xplugin" | "-Xcompiler-plugin" | "-Xcompiler-plugin-order" => {
            for value in list {
                opts.plugins.accept(&format!("{name}={value}"), || None);
            }
        }
        "-P" => {
            for value in list {
                opts.plugins.accept(&format!("-P={value}"), || None);
            }
        }
        "-java-parameters" => opts.java_parameters = flag,
        "-version" => opts.print_version = flag,
        "-help" | "-X" => opts.print_help |= flag,
        _ => unreachable!("{name} is listed as applied but has no rule"),
    }
}

/// Apply the global warning policy once both of its arguments are known: `-Werror` wins over
/// `-nowarn` whichever comes first, as in kotlinc.
pub(super) fn finish_warning_policy(opts: &mut Options, parsed: &ParsedSettings) {
    if parsed.suppress_warnings {
        opts.warning_policy.suppress_compiler_warnings();
    }
    if parsed.all_warnings_as_errors {
        opts.warning_policy.promote_warnings();
    }
}

/// Settle the JVM target from `-jvm-target` and `-Xjdk-release`, as kotlinc's
/// `configureJvmTargetAndRelease` does: a release names the target unless it predates 1.8, and an
/// explicit target must agree with it.
pub(super) fn finish_jvm_target(
    opts: &mut Options,
    parsed: &ParsedSettings,
    reference_version: KotlinVersion,
) {
    let target = parsed.jvm_target.as_deref();
    let target = match parsed.jdk_release.as_deref() {
        None => target,
        Some(release) => {
            let value = match release {
                "1.6" => Some(6),
                "1.7" => Some(7),
                "1.8" => Some(8),
                _ => release.parse::<u16>().ok(),
            };
            match value {
                Some(value) if value >= 6 => {
                    opts.jdk_release = Some(value);
                    if let Some(target) = target {
                        if !jvm_target_matches_release(target, release) {
                            let suggestion = if value < 8 {
                                "Please change the value of the 'jvm-target' option to 1.8"
                            } else {
                                "Please remove the '-jvm-target' option"
                            };
                            opts.errors.push(format!(
                                "'-Xjdk-release={release}' option conflicts with '-jvm-target {target}'. {suggestion}"
                            ));
                        }
                    }
                }
                _ => opts
                    .errors
                    .push(format!("unknown JDK release version: {release}")),
            }
            match release {
                "6" | "1.6" | "7" | "1.7" => {
                    if target.is_none() {
                        opts.errors.push(format!(
                            "'-Xjdk-release={release}' option requires JVM target explicitly set to 1.8. \
                             Please specify the '-jvm-target' option"
                        ));
                    }
                    target
                }
                "8" => Some("1.8"),
                _ => Some(release),
            }
        }
    };
    // Honor the target: it sets the emitted class-file version, and a value kotlinc refuses is its error.
    if let Some(target) = target {
        match jvm_target_to_major(target, reference_version) {
            Ok(major) => opts.jvm_target_major = Some(major),
            Err(error) => opts.errors.push(error),
        }
    }
    if parsed.valhalla_value_classes {
        validate_valhalla_configuration(opts);
    }
}

pub(super) fn when_expressions_warning(opts: &Options) -> Option<CliWarning> {
    let major = opts.jvm_target_major.unwrap_or(52);
    if opts.when_expressions != WhenExpressionMode::Indy
        || major >= WhenExpressionMode::MIN_INDY_MAJOR
    {
        return None;
    }
    let target = if major == 52 {
        "1.8".to_owned()
    } else {
        (major - 44).to_string()
    };
    Some(CliWarning {
        name: Some(krusty::diag::names::COMPILER_ARGUMENTS_WARNING),
        leveled: true,
        message: format!("`-Xwhen-expressions=indy` does nothing with JVM target `{target}`."),
    })
}

fn validate_valhalla_configuration(opts: &mut Options) {
    // JVM 28 is the first target whose class files carry Valhalla value classes.
    const VALHALLA_MAJOR: u16 = 28 + 44;
    if opts.jvm_enable_preview
        && opts
            .jvm_target_major
            .is_some_and(|major| major >= VALHALLA_MAJOR)
    {
        opts.refuse("-Xvalhalla-value-classes selects an output shape krusty does not emit".into());
    } else {
        opts.configuration_errors.push(
            krusty::diag::render_message(
                Some(krusty::diag::names::COMPILER_ARGUMENTS_ERROR),
                "Valhalla value classes ('-Xvalhalla-value-classes') require JVM target 28 or later and the '-Xjvm-enable-preview' flag.",
                opts.diagnostic_names,
            )
            .into_owned(),
        );
    }
}

/// kotlinc's `isCompatibleJvmTargetAndRelease`: target 1.8 also serves releases 6 and 7, so the
/// standard library can compile against them.
fn jvm_target_matches_release(target: &str, release: &str) -> bool {
    if target == "1.8" {
        return matches!(release, "6" | "1.6" | "7" | "1.7" | "8" | "1.8");
    }
    target == release
}

/// kotlinc's configuration error for `-Xexplicit-api` and `-XXexplicit-return-types` naming two
/// different enabled modes; `disable` on either side never conflicts.
fn explicit_mode_conflict(opts: &Options) -> Option<String> {
    let api = opts.explicit_api.as_deref().unwrap_or("disable");
    let return_types = opts.explicit_return_types.as_deref().unwrap_or("disable");
    if api == "disable" || return_types == "disable" || api == return_types {
        return None;
    }
    Some(format!(
        "'-Xexplicit-api' and '-XXexplicit-return-types' flags cannot have different values at \
         the same time.\nConsider use only one of those flags\nPassed:\n  '-Xexplicit-api={api}'\n  \
         '-XXexplicit-return-types={return_types}'"
    ))
}

pub(super) fn finish_language_settings(
    opts: &mut Options,
    mut parsed: ParsedSettings,
    catalog: &Catalog,
    explicit: &[(&ArgumentSpec, Recorded)],
    lifecycle: Vec<CliWarning>,
    target: CompilationTarget,
) {
    if let Some(conflict) = explicit_mode_conflict(opts) {
        opts.configuration_errors.push(conflict);
    }
    let reference_version = catalog.version;
    let table = FeatureTable::for_version(reference_version)
        .expect("every supported reference release has a language feature table");
    let versions = LanguageVersionPolicy::for_release(reference_version)
        .expect("every supported reference release has a language version policy");
    let manual = language_features::parse_manual_settings(
        &parsed.manual_feature_values,
        table,
        &mut opts.language_feature_problems,
    );
    if let Some(notice) = language_features::unsafe_arguments_notice(&manual) {
        // kotlinc reports the notice before the problems found while reading the settings.
        opts.language_feature_problems.insert(0, notice);
    }
    let mut unknown_levels = Vec::new();
    let mut level = |text: Option<String>, what: &str, language: bool| {
        let text = text?;
        let declared = LanguageVersion::from_major_minor_text(&text).filter(|&version| {
            if language {
                versions.language(version).is_some()
            } else {
                versions.api(version).is_some()
            }
        });
        if declared.is_none() {
            unknown_levels.push(format!(
                "unknown {what} version: {text}\nSupported {what} versions: {}",
                LanguageVersion::supported_text_for(reference_version)
            ));
        }
        declared
    };
    let language_version = level(parsed.language_version.take(), "language", true)
        .unwrap_or_else(|| LanguageVersion::default_for(reference_version));
    let api_version = level(parsed.api_version.take(), "API", false).unwrap_or(language_version);
    let retired_level = [
        (
            language_version,
            versions.language(language_version),
            "Language",
        ),
        (api_version, versions.api(api_version), "API"),
    ]
    .into_iter()
    .find(|(_, status, _)| status.is_some_and(|status| status.unsupported));
    if let Some((version, _, kind)) = retired_level {
        let first = versions.supported()[0];
        let message = format!(
            "{kind} version {version} is no longer supported; use version {first} or greater instead."
        );
        opts.retired_version_error = Some(
            krusty::diag::render_message(
                Some(krusty::diag::names::UNSUPPORTED_LANGUAGE_VERSION),
                &message,
                opts.diagnostic_names,
            )
            .into_owned(),
        );
        opts.configuration_errors.extend(unknown_levels);
    } else {
        opts.errors.extend(unknown_levels);
    }
    let feature_arguments = language_features::feature_arguments(explicit);
    let common = language_features::common_settings(&feature_arguments);
    let progressive = if parsed.progressive {
        language_features::progressive_settings(table, &common)
    } else {
        Vec::new()
    };
    let settings =
        language_features::ordered_settings(common.clone(), progressive.clone(), &manual);
    // A retired level still participates in configuration so the diagnostics describe the
    // requested language and API levels. The final report rejects it before opening sources.
    let settings = match LanguageSettings::for_release(
        reference_version,
        language_version,
        Some(api_version),
        &settings,
    ) {
        Ok(settings) => settings,
        Err(error) if retired_level.is_some() => {
            opts.configuration_errors.push(error);
            let mut features =
                LangFeatures::for_release(reference_version, language_version, api_version);
            for setting in &settings {
                features.set(&setting.feature, setting.enabled);
            }
            LanguageSettings {
                language_version,
                api_version,
                features,
            }
        }
        Err(error) => {
            let features =
                LangFeatures::for_release(reference_version, language_version, api_version);
            for refusal in
                language_features::unmodeled_feature_errors(&feature_arguments, &features, target)
            {
                opts.refuse(refusal);
            }
            opts.errors.push(error);
            return;
        }
    };
    let (cannot_disable, pre_release) = language_features::manual_setting_checks(
        &manual,
        table,
        versions,
        settings.features.reference(),
        language_version,
    );
    opts.configuration_errors.extend(cannot_disable);
    let defaults = LangFeatures::for_release(
        reference_version,
        settings.language_version,
        settings.api_version,
    );
    let redundant =
        language_features::redundancy_warnings(&feature_arguments, &defaults, settings.api_version);
    opts.warnings = settings_warnings(
        &settings,
        pre_release,
        redundant,
        parsed.progressive,
        opts.suppress_version_warnings,
        lifecycle,
    );
    if retired_level.is_none() {
        for refusal in language_features::unmodeled_feature_errors(
            &feature_arguments,
            &settings.features,
            target,
        ) {
            opts.refuse(refusal);
        }
        let mut before_progressive = defaults.clone();
        for setting in &common {
            before_progressive.set(&setting.feature, setting.enabled);
        }
        if let Some(refusal) = language_features::unmodeled_progressive_error(
            &progressive,
            &before_progressive,
            target,
        ) {
            opts.refuse(refusal);
        }
        opts.install_language_settings(settings);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::diag::DiagnosticNames;

    #[test]
    fn valhalla_value_classes_need_target_28_and_preview() {
        let diagnostic = "Valhalla value classes ('-Xvalhalla-value-classes') require JVM target 28 or later and the '-Xjvm-enable-preview' flag.";
        let configure = |target: Option<&str>, preview, diagnostic_names| {
            let mut opts = Options {
                jvm_enable_preview: preview,
                diagnostic_names,
                ..Options::default()
            };
            let settings = ParsedSettings {
                jvm_target: target.map(str::to_string),
                valhalla_value_classes: true,
                ..ParsedSettings::default()
            };
            finish_jvm_target(&mut opts, &settings, KotlinVersion::V2_5_0);
            opts
        };
        for (target, preview) in [(None, false), (Some("27"), true), (Some("28"), false)] {
            let opts = configure(target, preview, DiagnosticNames::Hidden);
            assert_eq!(
                opts.configuration_errors,
                [diagnostic.replacen("Valhalla", "valhalla", 1)]
            );
            assert!(opts.refusals.is_empty());
        }
        assert_eq!(
            configure(None, false, DiagnosticNames::Rendered).configuration_errors,
            [format!("[COMPILER_ARGUMENTS_ERROR] {diagnostic}")]
        );
        let opts = configure(Some("28"), true, DiagnosticNames::Hidden);
        assert!(opts.configuration_errors.is_empty());
        assert_eq!(
            opts.refusals,
            ["-Xvalhalla-value-classes selects an output shape krusty does not emit"]
        );
    }

    fn parse_args(args: &[&str]) -> Options {
        crate::cli::parse(args.iter().map(|s| s.to_string()))
    }

    /// An explicit `-jvm-default` mode decides whether the frontend sees JVM default methods as on,
    /// which is what lets a Kotlin interface call a Java default member through `super` when
    /// `AllowSuperCallToJavaInterface` is off; with no mode, the language version's own switch stays.
    #[test]
    fn an_explicit_jvm_default_mode_sets_the_jvm_default_language_feature() {
        let feature = |args: &[&str]| {
            parse_args(args)
                .language_settings
                .features
                .has("JvmDefaultEnableByDefault")
        };
        let default = feature(&["x.kt"]);
        assert!(default, "enabled by default on the newest language version");
        for (flag, enabled) in [
            ("-jvm-default=enable", true),
            ("-jvm-default=no-compatibility", true),
            ("-jvm-default=disable", false),
            ("-Xjvm-default=all", true),
            ("-Xjvm-default=all-compatibility", true),
            ("-Xjvm-default=disable", false),
        ] {
            assert_eq!(feature(&[flag, "x.kt"]), enabled, "{flag}");
        }
    }

    #[test]
    fn jvm_default_defaults_to_kotlincs_own_default() {
        use krusty_jvm::ir_emit::JvmDefaultMode;
        assert_eq!(
            parse_args(&["x.kt"]).jvm_default,
            JvmDefaultMode::Enable,
            "kotlinc 2.2+ defaults to `enable`"
        );
    }

    /// Every value kotlinc accepts selects a shape krusty emits; a value it does not accept is fatal
    /// rather than quietly compiled as the default, which would hand the build a different interface
    /// shape than it asked for.
    #[test]
    fn an_unknown_jvm_default_value_is_fatal_and_every_real_one_is_accepted() {
        use krusty_jvm::ir_emit::JvmDefaultMode;
        for (value, expected) in [
            ("disable", JvmDefaultMode::Disable),
            ("enable", JvmDefaultMode::Enable),
            ("no-compatibility", JvmDefaultMode::NoCompatibility),
        ] {
            let parsed = parse_args(&[&format!("-jvm-default={value}"), "x.kt"]);
            assert_eq!(parsed.jvm_default, expected, "-jvm-default={value}");
            assert!(parsed.errors.is_empty(), "{value}: {:?}", parsed.errors);
        }
        let parsed = parse_args(&["-jvm-default=sideways", "x.kt"]);
        assert!(
            parsed.errors.iter().any(|entry| entry.contains("sideways")),
            "an unknown value must fail the invocation: {:?}",
            parsed.errors
        );
    }
}
