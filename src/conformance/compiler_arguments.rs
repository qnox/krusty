//! The kotlinc command line a box test's directives select.
//!
//! Kotlin's test infrastructure configures each test's compiler from directives in the test source.
//! The box gate compiles every unit twice, with krusty and with the reference kotlinc, and the two
//! compilations must be configured identically. [`unit_compiler_configuration`] is the one
//! translation from directives: ordinary settings become kotlinc arguments, while historical
//! language/API levels use the typed channel which Kotlin's own test runner uses.

use super::{case_directive_region, directive, UnitCodegenModes};
use crate::features::LanguageVersionPolicy;
use crate::kotlin_version::KotlinVersion;
use crate::language_version::LanguageVersion;

/// Compiler configuration selected by a box test for one compilation unit.
///
/// Most settings remain ordinary kotlinc arguments. Language/API levels also retain their exact
/// typed identity; this is the only way to carry historical levels which current kotlinc releases
/// still model internally but no longer accept on the public command line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UnitCompilerConfiguration {
    pub arguments: Vec<String>,
    pub language_version: Option<LanguageVersion>,
    pub api_version: Option<LanguageVersion>,
    /// `// USE_INLINE_SCOPES_NUMBERS`: kotlinc's `USE_INLINE_SCOPES_NUMBERS` configuration, which
    /// Kotlin's test runner sets from the directive. krusty's command line does not accept
    /// `-Xuse-inline-scopes-numbers` yet, so krusty's compile receives it through this typed field
    /// and the reference compile through [`reference_only_kotlinc_arguments`].
    pub inline_scopes_numbers: bool,
    /// `// RUN_PIPELINE_TILL: FIR2IR`: kotlinc's diagnostic test pipeline runs the case through IR
    /// actualization, so the diagnostics it reports are printed although the frontend reported
    /// errors. kotlinc's command line stops at the first, so krusty's compile receives this through
    /// a typed field and never through an argument.
    pub actualizes_past_frontend_errors: bool,
}

/// The kotlinc arguments one compilation unit of a case compiles under: the case-wide arguments of
/// [`case_kotlinc_arguments`], then the code-generation modes the unit's own Kotlin sources select
/// ([`UnitCodegenModes::of_unit`]), or else the case selects for every module.
pub fn unit_kotlinc_arguments<'a>(
    case: &str,
    unit: impl IntoIterator<Item = &'a str>,
) -> Result<Vec<String>, String> {
    let mut arguments = case_kotlinc_arguments(case)?;
    arguments.extend(unit_codegen_modes(case, unit).kotlinc_args());
    Ok(arguments)
}

/// The complete compiler configuration for one unit, including historical levels which cannot be
/// represented by the current kotlinc command line.
pub fn unit_compiler_configuration<'a>(
    case: &str,
    unit: impl IntoIterator<Item = &'a str>,
) -> Result<UnitCompilerConfiguration, String> {
    let mut configuration = case_compiler_configuration(case)?;
    configuration
        .arguments
        .extend(unit_codegen_modes(case, unit).kotlinc_args());
    Ok(configuration)
}

/// The modes one unit of `case` compiles under ([`UnitCodegenModes::of_unit_in_case`]).
fn unit_codegen_modes<'a>(case: &str, unit: impl IntoIterator<Item = &'a str>) -> UnitCodegenModes {
    UnitCodegenModes::of_unit_in_case(case_directive_region(case), unit)
}

fn case_compiler_configuration(src: &str) -> Result<UnitCompilerConfiguration, String> {
    case_compiler_configuration_for_release(src, crate::kotlin_version::environment_release())
}

fn case_compiler_configuration_for_release(
    src: &str,
    compiler: KotlinVersion,
) -> Result<UnitCompilerConfiguration, String> {
    platform_compiler_configuration_for_release(src, super::TestTarget::Jvm, compiler)
}

/// Case-wide source settings plus only the selected reference backend's physical options.
pub fn platform_compiler_configuration(
    src: &str,
    target: super::TestTarget,
) -> Result<UnitCompilerConfiguration, String> {
    platform_compiler_configuration_for_release(
        src,
        target,
        crate::kotlin_version::environment_release(),
    )
}

fn platform_compiler_configuration_for_release(
    src: &str,
    target: super::TestTarget,
    compiler: KotlinVersion,
) -> Result<UnitCompilerConfiguration, String> {
    let mut arguments = case_cli_arguments(src, target, compiler)?;
    let api_version = exact_version(src, "API_VERSION", compiler)?;
    let language_version = exact_version(src, "LANGUAGE_VERSION", compiler)?.or_else(|| {
        // Kotlin's test settings raise the implicit language level when the requested API is newer
        // than LATEST_STABLE. In particular, `API_VERSION: LATEST` includes experimental levels.
        api_version.filter(|version| *version > LanguageVersion::default_for(compiler))
    });
    if let Some(version) = language_version.filter(|version| version.major >= 2) {
        arguments.extend(["-language-version".to_string(), version.to_string()]);
    }
    Ok(UnitCompilerConfiguration {
        arguments,
        language_version,
        api_version,
        inline_scopes_numbers: target == super::TestTarget::Jvm
            && super::directive(src, "USE_INLINE_SCOPES_NUMBERS"),
        actualizes_past_frontend_errors: runs_pipeline_till_ir(src),
    })
}

/// Whether the case asks kotlinc's diagnostic test pipeline to run through IR actualization
/// (`// RUN_PIPELINE_TILL: FIR2IR`).
fn runs_pipeline_till_ir(src: &str) -> bool {
    src.lines().any(|line| {
        super::directive_payload(line, "RUN_PIPELINE_TILL")
            .is_some_and(|stage| stage.trim() == "FIR2IR")
    })
}

/// The kotlinc arguments the case-wide directives of `src` select, in directive order per kind:
///
/// | directive | argument |
/// |---|---|
/// | `// LANGUAGE: +A -B` | `-XXLanguage:+A`, `-XXLanguage:-B` |
/// | `// LANGUAGE_VERSION: X` | `-language-version X` (see below) |
/// | `// API_VERSION: X` | `-api-version X` (see below) |
/// | `// OPT_IN: a.B, c.D` | `-opt-in=a.B`, `-opt-in=c.D` |
/// | `// EXPLICIT_API_MODE: STRICT` | `-Xexplicit-api=strict` |
/// | `// ALLOW_KOTLIN_PACKAGE`, or a `package kotlin…` declaration | `-Xallow-kotlin-package` |
/// | `// JVM_TARGET: X` | `-jvm-target X` |
/// | `// JDK_RELEASE: X` | `-Xjdk-release=X` |
/// | `// ENABLE_JVM_PREVIEW` | `-Xjvm-enable-preview` |
/// | `// JVM_EXPOSE_BOXED` | `-Xjvm-expose-boxed` |
/// | `// STRING_CONCAT: X` | `-Xstring-concat=X` |
/// | `// ASSERTIONS_MODE: X` | `-Xassertions=X` |
/// | `// WHEN_EXPRESSIONS: X` | `-Xwhen-expressions=x` |
/// | a plugin corpus's directive (`// WITH_COMPOSE`, `// WITH_ATOMICFU`, …) | `-Xplugin=<its plugin jar>` and its `-P` options, from its descriptor (see [`super::plugin_corpus`]) |
///
/// The per-unit `// LAMBDAS:`, `// SAM_CONVERSIONS:` and `// JVM_DEFAULT_MODE:` directives belong
/// to [`unit_kotlinc_arguments`]; a value of one that names no mode fails closed here, so no unit
/// compiles under a guessed default.
///
/// A language/API level below 2.0 is carried by [`unit_compiler_configuration`]'s typed channel;
/// current kotlinc releases no longer accept it on the public command line. Calling this
/// argument-only API for such a case fails closed.
///
/// A case declaring a type in the reserved `kotlin` package needs `-Xallow-kotlin-package` whether
/// or not it says so: several corpus cases declare one without the directive, and kotlinc rejects
/// them without the argument.
pub fn case_kotlinc_arguments(src: &str) -> Result<Vec<String>, String> {
    let configuration = case_compiler_configuration(src)?;
    if let Some(version) = configuration
        .language_version
        .filter(|version| version.major < 2)
    {
        return Err(format!(
            "box directive `// LANGUAGE_VERSION: {version}` requires `unit_compiler_configuration`"
        ));
    }
    if let Some(version) = configuration
        .api_version
        .filter(|version| version.major < 2)
    {
        return Err(format!(
            "box directive `// API_VERSION: {version}` requires `unit_compiler_configuration`"
        ));
    }
    Ok(configuration.arguments)
}

/// Whether kotlinc's `-Xjdk-release=<release>` is only valid with `-jvm-target 1.8`.
fn release_requires_jvm_target_1_8(release: &str) -> bool {
    matches!(release, "6" | "1.6" | "7" | "1.7")
}

fn case_cli_arguments(
    src: &str,
    target: super::TestTarget,
    compiler: KotlinVersion,
) -> Result<Vec<String>, String> {
    if let Some(directive) = (target == super::TestTarget::Jvm)
        .then(|| super::unsupported_codegen_mode_directive(src))
        .flatten()
    {
        return Err(format!(
            "box directive `{directive}` names no code-generation mode"
        ));
    }
    let features = crate::features::FeatureTable::for_version(compiler)
        .ok_or_else(|| format!("kotlinc {compiler} has no language feature table"))?;
    let mut arguments: Vec<String> = values(src, "LANGUAGE")
        .flat_map(|payload| payload.split([' ', ',', '\t']))
        .filter(|token| !token.is_empty())
        .flat_map(|token| features.language_arguments(token))
        .collect();
    arguments.dedup();
    if let Some(version) = exact_version(src, "API_VERSION", compiler)?.filter(|v| v.major >= 2) {
        arguments.extend(["-api-version".to_string(), version.to_string()]);
    }
    arguments.extend(
        values(src, "OPT_IN")
            .flat_map(|payload| payload.split([' ', ',', '\t']))
            .filter(|marker| !marker.is_empty())
            .map(|marker| format!("-opt-in={marker}")),
    );
    if let Some(mode) = last_value(src, "EXPLICIT_API_MODE") {
        arguments.push(format!("-Xexplicit-api={}", mode.to_ascii_lowercase()));
    }
    if directive(src, "ALLOW_KOTLIN_PACKAGE") || declares_reserved_kotlin_package(src) {
        arguments.push("-Xallow-kotlin-package".to_string());
    }
    arguments.extend(return_value_checker_argument(src)?);
    if target == super::TestTarget::Native {
        arguments.extend(
            values(src, "FREE_COMPILER_ARGS")
                .flat_map(str::split_whitespace)
                .map(str::to_owned),
        );
    }
    if target == super::TestTarget::Jvm {
        let release = last_value(src, "JDK_RELEASE");
        // kotlinc refuses a release below 8 unless the target is named, and names only 1.8 valid:
        // JetBrains' test infrastructure sets the two settings directly, so the command line
        // spells the one target those releases accept.
        let target = last_value(src, "JVM_TARGET").or_else(|| {
            release
                .filter(|release| release_requires_jvm_target_1_8(release))
                .map(|_| "1.8")
        });
        if let Some(target) = target {
            arguments.extend(["-jvm-target".to_string(), target.to_string()]);
        }
        if let Some(release) = release {
            arguments.push(format!("-Xjdk-release={release}"));
        }
        if directive(src, "ENABLE_JVM_PREVIEW") {
            arguments.push("-Xjvm-enable-preview".to_string());
        }
        if directive(src, "JVM_EXPOSE_BOXED") {
            arguments.push("-Xjvm-expose-boxed".to_string());
        }
        if let Some(mode) = last_value(src, "STRING_CONCAT") {
            arguments.push(format!("-Xstring-concat={mode}"));
        }
        if let Some(mode) = last_value(src, "ASSERTIONS_MODE") {
            arguments.push(format!("-Xassertions={mode}"));
        }
        if let Some(mode) = last_value(src, "WHEN_EXPRESSIONS") {
            arguments.push(format!("-Xwhen-expressions={}", mode.to_ascii_lowercase()));
        }
    }
    // A plugin corpus's directive loads that plugin, with the options its descriptor names.
    for corpus in super::plugin_corpus::enabled_by(src) {
        arguments.extend(corpus.compiler_arguments(src, compiler, target.compilation_target())?);
    }
    Ok(arguments)
}

/// The kotlinc arguments only the reference compile of a case receives.
///
/// `// USE_INLINE_SCOPES_NUMBERS` selects `-Xuse-inline-scopes-numbers`, which krusty's compile
/// receives as [`UnitCompilerConfiguration::inline_scopes_numbers`] instead. `// HEADER_MODE`
/// selects `-Xheader-mode`, which krusty's frontend reads from the same directive (a command line
/// still refuses the argument, as no backend emits header-mode output yet).
pub fn reference_only_kotlinc_arguments(src: &str) -> Result<Vec<String>, String> {
    reference_only_kotlinc_arguments_for_target(src, super::TestTarget::Jvm)
}

/// Reference-only settings shared across backends, with JVM debug options confined to JVM.
pub fn reference_only_kotlinc_arguments_for_target(
    src: &str,
    target: super::TestTarget,
) -> Result<Vec<String>, String> {
    let mut arguments = Vec::new();
    if target == super::TestTarget::Jvm && super::directive(src, "USE_INLINE_SCOPES_NUMBERS") {
        arguments.push("-Xuse-inline-scopes-numbers".to_string());
    }
    if target == super::TestTarget::Jvm && super::directive(src, "HEADER_MODE") {
        arguments.push("-Xheader-mode".to_string());
    }
    Ok(arguments)
}

/// `// RETURN_VALUE_CHECKER_MODE: FULL|CHECKER|DISABLED` selects `-Xreturn-value-checker=full|check|
/// disable`, which both compilers receive. An unknown mode fails closed rather than compiling under
/// a guessed default.
fn return_value_checker_argument(src: &str) -> Result<Option<String>, String> {
    let Some(mode) = last_value(src, "RETURN_VALUE_CHECKER_MODE") else {
        return Ok(None);
    };
    // The directive spells kotlinc's `ReturnValueCheckerMode` enum constants.
    let value = match mode {
        "FULL" => "full",
        "CHECKER" => "check",
        "DISABLED" => "disable",
        unknown => {
            return Err(format!(
                "box directive `// RETURN_VALUE_CHECKER_MODE: {unknown}` names no mode"
            ))
        }
    };
    Ok(Some(format!("-Xreturn-value-checker={value}")))
}

/// The trimmed payload of every `// <name>:` directive line, in source order.
fn values<'a>(src: &'a str, name: &'a str) -> impl Iterator<Item = &'a str> + 'a {
    src.lines().enumerate().filter_map(move |(index, line)| {
        super::directive_line(index, line)
            .trim_start()
            .strip_prefix("// ")?
            .strip_prefix(name)?
            .strip_prefix(':')
            .map(str::trim)
    })
}

/// The first word of the last `// <name>:` directive's payload: Kotlin's test runner keeps the
/// last value of a single-valued directive.
fn last_value<'a>(src: &'a str, name: &'a str) -> Option<&'a str> {
    values(src, name)
        .filter_map(|payload| payload.split_whitespace().next())
        .last()
}

/// Resolve the official test directive's levels, including the symbolic `LATEST_STABLE` and
/// (for `API_VERSION` only) `LATEST`, against the selected compiler's recorded policy.
fn exact_version(
    src: &str,
    directive: &str,
    compiler: KotlinVersion,
) -> Result<Option<LanguageVersion>, String> {
    let Some(version) = last_value(src, directive) else {
        return Ok(None);
    };
    let policy = || {
        LanguageVersionPolicy::for_release(compiler)
            .ok_or_else(|| format!("kotlinc {compiler} has no recorded language version policy"))
    };
    let level = match version {
        "LATEST" if directive == "API_VERSION" => policy()?.latest(),
        "LATEST_STABLE" => policy()?.latest_stable(),
        _ => {
            return LanguageVersion::from_major_minor_text(version)
                .map(Some)
                .ok_or_else(|| {
                    format!("box directive `// {directive}: {version}` names no language level")
                });
        }
    };
    Ok(Some(level))
}

/// Whether any source file declares the top-level package `kotlin` or a `kotlin.*` subpackage,
/// which kotlinc accepts only under `-Xallow-kotlin-package`.
fn declares_reserved_kotlin_package(src: &str) -> bool {
    src.lines().enumerate().any(|(index, line)| {
        super::directive_line(index, line)
            .trim_start()
            .strip_prefix("package ")
            .map(str::trim)
            .is_some_and(|package| package == "kotlin" || package.starts_with("kotlin."))
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_a_pipeline_that_runs_till_ir_actualizes_past_frontend_errors() {
        let configuration = |directive: &str| {
            platform_compiler_configuration(
                &format!("// {directive}\nexpect class A\n"),
                super::super::TestTarget::Jvm,
            )
            .expect("a configuration")
            .actualizes_past_frontend_errors
        };
        assert!(configuration("RUN_PIPELINE_TILL: FIR2IR"));
        assert!(!configuration("RUN_PIPELINE_TILL: FRONTEND"));
        assert!(!configuration("IGNORE_FIR_DIAGNOSTICS"));
    }

    use super::*;

    fn arguments(src: &str) -> Vec<String> {
        case_kotlinc_arguments(src).expect("the directives map to arguments")
    }

    #[test]
    fn a_leading_byte_order_mark_does_not_hide_a_box_directive() {
        let marked = "\u{feff}// LANGUAGE: +ContextParameters\nfun box() = \"OK\"\n";
        assert!(super::super::directive(marked, "LANGUAGE"));
        assert!(
            arguments(marked)
                .iter()
                .any(|argument| argument.contains("ContextParameters")),
            "{:?}",
            arguments(marked)
        );
        let program = "\u{feff}fun box() = \"OK\"\n";
        assert!(arguments(program).is_empty());
        assert!(super::super::backend_applicable(
            program,
            super::super::BACKENDS
        ));
        assert_eq!(
            super::super::kotlinc_release_applicable(program, KotlinVersion::V2_4_21),
            Ok(true)
        );
        let (kotlin, java) = super::super::split_files(program).expect("the program splits");
        assert!(kotlin.is_empty() && java.is_empty());
        let partitioned = "\u{feff}// FILE: main.kt\nfun box() = \"OK\"\n";
        let (kotlin, java) = super::super::split_files(partitioned).expect("the file splits");
        assert!(java.is_empty());
        assert_eq!(kotlin.len(), 1);
        assert!(kotlin[0].1.starts_with('\u{feff}'));
        assert!(kotlin[0].1.contains("fun box() = \"OK\""));
        let later = "fun box() = \"OK\"\n\u{feff}// LANGUAGE: +ContextParameters\n";
        assert!(!super::super::directive(later, "LANGUAGE"));
        assert!(arguments(later).is_empty());
    }

    #[test]
    fn symbolic_api_levels_use_the_selected_release_and_raise_the_implicit_language_level() {
        let (compiler, latest) = (KotlinVersion::V2_4_21, LanguageVersion::V2_6);
        {
            let configure = |src: &str| case_compiler_configuration_for_release(src, compiler);
            let levels = |api: LanguageVersion, language: LanguageVersion| {
                vec![
                    "-api-version".to_owned(),
                    api.to_string(),
                    "-language-version".to_owned(),
                    language.to_string(),
                ]
            };
            let symbolic = configure("// API_VERSION: LATEST\nfun box() = \"OK\"\n").unwrap();
            assert_eq!(symbolic.api_version, Some(latest));
            assert_eq!(symbolic.language_version, Some(latest));
            assert_eq!(symbolic.arguments, levels(latest, latest));
            let numeric = configure(&format!("// API_VERSION: {latest}\nfun box() = \"OK\"\n"));
            assert_eq!(numeric.unwrap(), symbolic);

            let stable = LanguageVersion::default_for(compiler);
            let explicit = configure(&format!(
                "// API_VERSION: {latest}\n// LANGUAGE_VERSION: {stable}\nfun box() = \"OK\"\n"
            ))
            .unwrap();
            assert_eq!(explicit.api_version, Some(latest));
            assert_eq!(explicit.language_version, Some(stable));
            assert_eq!(explicit.arguments, levels(latest, stable));

            let stable_levels = configure(
                "// API_VERSION: LATEST_STABLE\n// LANGUAGE_VERSION: LATEST_STABLE\nfun box() = \"OK\"\n",
            )
            .unwrap();
            assert_eq!(stable_levels.api_version, Some(stable));
            assert_eq!(stable_levels.language_version, Some(stable));
            assert_eq!(stable_levels.arguments, levels(stable, stable));

            assert_eq!(
                configure("// LANGUAGE_VERSION: LATEST\n"),
                Err(
                    "box directive `// LANGUAGE_VERSION: LATEST` names no language level"
                        .to_owned()
                )
            );
        }
    }

    #[test]
    fn non_jvm_reference_settings_preserve_source_versions_and_ignore_jvm_physical_modes() {
        let source = "// LANGUAGE_VERSION: 1.9\n// API_VERSION: 1.8\n// OPT_IN: demo.Marker\n// JVM_TARGET: 21\n// STRING_CONCAT: inline\n// ASSERTIONS_MODE: always-enable\n// USE_INLINE_SCOPES_NUMBERS\n// RETURN_VALUE_CHECKER_MODE: FULL\n// FREE_COMPILER_ARGS: -Xbinary=genericSafeCasts=true\n";
        for target in [
            super::super::TestTarget::Native,
            super::super::TestTarget::WasmJs,
            super::super::TestTarget::WasmWasi,
        ] {
            let arguments = if target == super::super::TestTarget::Native {
                vec![
                    "-opt-in=demo.Marker".into(),
                    "-Xreturn-value-checker=full".into(),
                    "-Xbinary=genericSafeCasts=true".into(),
                ]
            } else {
                vec![
                    "-opt-in=demo.Marker".into(),
                    "-Xreturn-value-checker=full".into(),
                ]
            };
            assert_eq!(
                platform_compiler_configuration(source, target),
                Ok(UnitCompilerConfiguration {
                    arguments,
                    language_version: Some(LanguageVersion::new(1, 9)),
                    api_version: Some(LanguageVersion::new(1, 8)),
                    inline_scopes_numbers: false,
                    actualizes_past_frontend_errors: false,
                })
            );
            assert_eq!(
                reference_only_kotlinc_arguments_for_target(source, target),
                Ok(Vec::new())
            );
        }
    }

    #[test]
    fn a_case_without_directives_compiles_with_kotlincs_defaults() {
        assert_eq!(arguments("fun box() = \"OK\"\n"), Vec::<String>::new());
    }

    #[test]
    fn every_case_wide_directive_maps_to_its_kotlinc_argument() {
        let src = "// LANGUAGE: +ContextParameters -SomethingElse\n\
                   // LANGUAGE: +MultiPlatformProjects\n\
                   // API_VERSION: 2.3\n\
                   // OPT_IN: kotlin.ExperimentalMultiplatform, kotlin.contracts.ExperimentalContracts\n\
                   // EXPLICIT_API_MODE: STRICT\n\
                   // ALLOW_KOTLIN_PACKAGE\n\
                   // RETURN_VALUE_CHECKER_MODE: CHECKER\n\
                   // JVM_TARGET: 1.8\n\
                   // JDK_RELEASE: 11\n\
                   // ENABLE_JVM_PREVIEW\n\
                   // STRING_CONCAT: inline\n\
                   // ASSERTIONS_MODE: always-enable\n\
                   // WHEN_EXPRESSIONS: INDY\n\
                   fun box() = \"OK\"\n";
        assert_eq!(
            arguments(src),
            [
                "-XXLanguage:+ContextParameters",
                "-XXLanguage:-SomethingElse",
                "-XXLanguage:+MultiPlatformProjects",
                "-api-version",
                "2.3",
                "-opt-in=kotlin.ExperimentalMultiplatform",
                "-opt-in=kotlin.contracts.ExperimentalContracts",
                "-Xexplicit-api=strict",
                "-Xallow-kotlin-package",
                "-Xreturn-value-checker=check",
                "-jvm-target",
                "1.8",
                "-Xjdk-release=11",
                "-Xjvm-enable-preview",
                "-Xstring-concat=inline",
                "-Xassertions=always-enable",
                "-Xwhen-expressions=indy",
            ]
        );
    }

    #[test]
    fn a_release_below_8_names_the_only_target_kotlinc_accepts_with_it() {
        for (release, own_target) in [("6", None), ("7", None), ("6", Some("1.8"))] {
            let target = own_target.map_or(String::new(), |t| format!("// JVM_TARGET: {t}\n"));
            let src = format!("// JDK_RELEASE: {release}\n{target}fun box() = \"OK\"\n");
            assert_eq!(
                arguments(&src),
                ["-jvm-target", "1.8", &format!("-Xjdk-release={release}")]
            );
        }
        assert_eq!(
            arguments("// JDK_RELEASE: 8\nfun box() = \"OK\"\n"),
            ["-Xjdk-release=8"]
        );
    }

    #[test]
    fn the_return_value_checker_mode_reaches_both_compilers() {
        for (mode, argument) in [
            ("FULL", "-Xreturn-value-checker=full"),
            ("CHECKER", "-Xreturn-value-checker=check"),
            ("DISABLED", "-Xreturn-value-checker=disable"),
        ] {
            let src = format!("// RETURN_VALUE_CHECKER_MODE: {mode}\nfun box() = \"OK\"\n");
            assert_eq!(arguments(&src), [argument]);
            assert_eq!(reference_only_kotlinc_arguments(&src), Ok(Vec::new()));
        }
        assert_eq!(arguments("fun box() = \"OK\"\n"), Vec::<String>::new());
    }

    #[test]
    fn kotlin_1_levels_use_the_typed_configuration_channel() {
        assert_eq!(
            unit_compiler_configuration(
                "// LANGUAGE_VERSION: 1.8\n// API_VERSION: 1.3\nfun box() = \"OK\"\n",
                ["fun box() = \"OK\"\n"]
            ),
            Ok(UnitCompilerConfiguration {
                arguments: Vec::new(),
                language_version: Some(LanguageVersion::new(1, 8)),
                api_version: Some(LanguageVersion::new(1, 3)),
                inline_scopes_numbers: false,
                actualizes_past_frontend_errors: false,
            })
        );
        assert_eq!(
            case_kotlinc_arguments("// API_VERSION: 1.9\nfun box() = \"OK\"\n"),
            Err(
                "box directive `// API_VERSION: 1.9` requires `unit_compiler_configuration`"
                    .to_string()
            )
        );
    }

    #[test]
    fn current_levels_use_the_same_typed_identity_as_the_cli_arguments() {
        assert_eq!(
            unit_compiler_configuration(
                "// LANGUAGE_VERSION: 2.2\n// API_VERSION: 2.1\nfun box() = \"OK\"\n",
                ["fun box() = \"OK\"\n"]
            ),
            Ok(UnitCompilerConfiguration {
                arguments: vec![
                    "-api-version".to_string(),
                    "2.1".to_string(),
                    "-language-version".to_string(),
                    "2.2".to_string(),
                ],
                language_version: Some(LanguageVersion::new(2, 2)),
                api_version: Some(LanguageVersion::new(2, 1)),
                inline_scopes_numbers: false,
                actualizes_past_frontend_errors: false,
            })
        );
    }

    #[test]
    fn inline_scope_numbers_reach_krusty_typed_and_the_reference_as_an_argument() {
        let source = "// USE_INLINE_SCOPES_NUMBERS\nfun box() = \"OK\"\n";
        assert_eq!(
            unit_compiler_configuration(source, [source]),
            Ok(UnitCompilerConfiguration {
                arguments: Vec::new(),
                language_version: None,
                api_version: None,
                inline_scopes_numbers: true,
                actualizes_past_frontend_errors: false,
            })
        );
        assert_eq!(
            reference_only_kotlinc_arguments(source),
            Ok(vec!["-Xuse-inline-scopes-numbers".to_string()])
        );
    }

    #[test]
    fn the_header_mode_directive_reaches_the_reference_compiler_only() {
        let source = "// HEADER_MODE\nfun box() = \"OK\"\n";
        assert_eq!(arguments(source), Vec::<String>::new());
        assert_eq!(
            reference_only_kotlinc_arguments(source),
            Ok(vec!["-Xheader-mode".to_string()])
        );
    }

    #[test]
    fn a_kotlin_package_declaration_needs_the_allow_argument_without_the_directive() {
        assert_eq!(
            arguments("package kotlin.collections\nfun box() = \"OK\"\n"),
            ["-Xallow-kotlin-package"]
        );
        assert_eq!(
            arguments("package kotlinx.foo\nfun box() = \"OK\"\n"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn the_expose_boxed_directive_passes_the_compiler_flag() {
        assert_eq!(
            arguments(
                "// WITH_STDLIB\n// JVM_EXPOSE_BOXED\n\n@JvmInline value class P(val n: Int)\n"
            ),
            ["-Xjvm-expose-boxed"]
        );
        assert_eq!(
            arguments("@JvmExposeBoxed\n@JvmInline value class P(val n: Int)\n"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn the_last_value_of_a_single_valued_directive_counts() {
        assert_eq!(
            arguments("// JVM_TARGET: 1.8\n// MODULE: lib\n// JVM_TARGET: 11\n"),
            ["-jvm-target", "11"]
        );
    }

    #[test]
    fn an_unknown_mode_fails_closed() {
        assert_eq!(
            case_kotlinc_arguments("// RETURN_VALUE_CHECKER_MODE: SOMETIMES\n"),
            Err(
                "box directive `// RETURN_VALUE_CHECKER_MODE: SOMETIMES` names no mode".to_string()
            )
        );
        assert_eq!(
            case_kotlinc_arguments("// LAMBDAS: sideways\nfun box() = \"OK\"\n"),
            Err("box directive `// LAMBDAS: sideways` names no code-generation mode".to_string())
        );
    }

    #[test]
    fn a_unit_appends_the_modes_its_own_sources_select() {
        let case = "// LANGUAGE: +ContextParameters\n// MODULE: lib\n// LAMBDAS: CLASS\n";
        assert_eq!(
            unit_kotlinc_arguments(case, ["// LAMBDAS: CLASS\nfun a() {}\n"]).unwrap(),
            ["-XXLanguage:+ContextParameters", "-Xlambdas=class"]
        );
        assert_eq!(
            unit_kotlinc_arguments(case, ["fun b() {}\n"]).unwrap(),
            ["-XXLanguage:+ContextParameters"]
        );
    }

    /// A mode set before the first `// MODULE:` header is every module's, as in
    /// `box/compileKotlinAgainstKotlin/jvm8/defaults/superCall.kt`; a module's own directive wins.
    #[test]
    fn a_mode_before_the_first_module_applies_to_every_unit() {
        let case = "// JVM_DEFAULT_MODE: disable\n// MODULE: lib\n// FILE: lib.kt\n\
                    // MODULE: main(lib)\n// FILE: main.kt\n";
        assert_eq!(
            unit_kotlinc_arguments(case, ["fun b() {}\n"]).unwrap(),
            ["-jvm-default", "disable"]
        );
        assert_eq!(
            unit_kotlinc_arguments(case, ["// JVM_DEFAULT_MODE: no-compatibility\n"]).unwrap(),
            ["-jvm-default", "no-compatibility"]
        );
    }

    /// A module directive that names kotlinc's own default still overrides the case-wide mode.
    #[test]
    fn a_modules_explicit_default_mode_overrides_the_case_mode() {
        let case = "// LAMBDAS: CLASS\n// SAM_CONVERSIONS: CLASS\n// JVM_DEFAULT_MODE: disable\n\
                    // MODULE: lib\n// FILE: Lib.kt\n\
                    // MODULE: main(lib)\n// FILE: Main.kt\n";
        assert_eq!(
            unit_kotlinc_arguments(case, ["fun a() {}\n"]).unwrap(),
            [
                "-jvm-default",
                "disable",
                "-Xlambdas=class",
                "-Xsam-conversions=class"
            ]
        );
        assert_eq!(
            unit_kotlinc_arguments(
                case,
                ["// LAMBDAS: INDY\n// SAM_CONVERSIONS: INDY\n// JVM_DEFAULT_MODE: enable\n"]
            )
            .unwrap(),
            Vec::<String>::new()
        );
        assert_eq!(
            unit_kotlinc_arguments(case, ["// LAMBDAS: INDY\n"]).unwrap(),
            ["-jvm-default", "disable", "-Xsam-conversions=class"]
        );
    }
}
