//! `krusty kotlinc-native`: Kotlin/Native's `kotlinc-native` compiler, taking its options.
//!
//! It produces a program, or with `-produce library` a KLIB (packed, or a directory with
//! `-nopack`) that a later compilation takes with `-library`.
//!
//! The options are spelled as Kotlin/Native 2.4.20's `kotlinc-native -help` lists them, and an
//! option's value follows it (`-o app`) or is joined to it by `=` (`-produce=library`). An option
//! krusty cannot honor is refused by name rather than ignored, since the result would silently
//! differ.
//!
//! The compiler arguments every Kotlin compiler shares (the language settings, opt-ins and a
//! multiplatform fragment structure) are read with the sources by the same reader `krusty` uses
//! for kotlinc's, so a source set means one thing whichever target compiles it.

use std::path::PathBuf;

use krusty::kotlin_version::QuirkFixes;
use krusty_native::{NativeCompileOptions, NativeProduct, NativeSource, NativeTarget};

use crate::cli::LanguageArgument;

/// The shared compiler arguments other than the language settings that a native compilation
/// honors: the multiplatform fragment structure, the opt-ins, the compiler plugins and the report
/// of a failed compilation's warnings.
const SHARED_ARGUMENTS: &[&str] = &[
    "-Xreport-all-warnings",
    "-Xplugin",
    "-Xcompiler-plugin",
    "-P",
    "-Xfragments",
    "-Xfragment-sources",
    "-Xfragment-refines",
    "-Xseparate-kmp-compilation",
    "-Xfragment-dependency",
    "-Xfragment-friend-dependency",
    "-Xexpect-actual-classes",
    "-Xallow-kotlin-package",
    "-Xbackend-threads",
    "-opt-in",
    "-Xopt-in",
];

pub const HELP: &str = "\
Usage: krusty kotlinc-native <options> <source files>
Options:
    -library, -l <path> -> link with the library (a .klib or an unpacked library directory)
    -produce, -p {program|library} -> what to produce [program]
    -output, -o <name> -> the program or library to write; .kexe or .klib is appended [program]
    -nopack -> don't pack the library into a klib file; write it as a directory
    -target <target> -> native target to compile to (linux_x64, linux_arm64) [host]
    -module-name <name> -> the program's module name [the output's file name]
    -no-default-libs -> don't link the libraries from dist/klib automatically
    -nostdlib -> accepted; the standard library is always the distribution's
    -Xseparate-kmp-compilation -> compile each -Xfragments fragment in its own session; with
        -Xmulti-platform, -Xfragment-dependency=<fragment>:<klib> names a common fragment's library
    -Xplugin=<jar>,<jar>, -P plugin:<id>:<key>=<value> -> compiler plugins, run as krusty's own
        implementations of them
    -Xfix-kotlinc-defects[=<quirk>,...] -> fix kotlinc's defects, or the ones named, instead of
        reproducing them (krusty's own)
    -Xjvm-platform-behavior[=<quirk>,...] -> behave as kotlinc on the JVM where kotlinc-native
        differs from it, or only in the quirks named (krusty's own)
    -Xkotlinc-native-runtime[=<quirk>,...] -> reproduce the details of kotlinc-native's runtime
        that krusty's faster runtime leaves out, or only the ones named (krusty's own)
    -Xnative-parallel -> let the program's threads run on several cores (krusty's own; off by
        default while it is built; today a program's threads still take turns)
    -help, -h -> usage info
The language settings, -opt-in, -Xmulti-platform, the -Xfragments structure and the compiler
plugin options are read as kotlinc reads them.
";

/// What a `kotlinc-native` command line asks for.
#[derive(Debug, PartialEq, Eq)]
pub enum Invocation {
    Help,
    /// A program to compile; its features say whether it reproduces kotlinc's defects.
    Compile(Box<NativeCompileOptions>),
}

/// Read the arguments that follow `krusty kotlinc-native`.
pub fn parse(arguments: &[String]) -> Result<Invocation, String> {
    // The driver chooses the reproduced release once; its argument table reads every option.
    let release = crate::cli::configured_reference()?;
    // The shared compiler arguments and the sources, in command-line order, for kotlinc's reader.
    let mut shared = Vec::new();
    let mut has_sources = false;
    let mut libraries = Vec::new();
    let mut output = None;
    let mut target = None;
    let mut library = false;
    let mut nopack = false;
    let mut parallel = false;
    let mut module_name = None;
    let mut fixes = QuirkFixes::NONE;
    let mut arguments = arguments.iter();
    while let Some(argument) = arguments.next() {
        if argument == krusty::kotlin_version::KOTLINC_COMPATIBLE {
            // The shared reader takes it, after it has expanded the argument files.
            shared.push(argument.clone());
            continue;
        }
        if let Some(requested) = QuirkFixes::from_argument(argument) {
            fixes = fixes.union(requested?);
            continue;
        }
        let (name, joined) = match argument.split_once('=') {
            Some((name, value)) if name.starts_with('-') => (name, Some(value.to_string())),
            _ => (argument.as_str(), None),
        };
        let mut value = || -> Result<String, String> {
            match &joined {
                Some(value) => Ok(value.clone()),
                None => arguments
                    .next()
                    .cloned()
                    .ok_or_else(|| format!("option {name} needs a value")),
            }
        };
        match name {
            "-help" | "-h" => return Ok(Invocation::Help),
            "-library" | "-l" => libraries.push(PathBuf::from(value()?)),
            "-produce" | "-p" => match value()?.as_str() {
                "program" => library = false,
                "library" => library = true,
                other => {
                    return Err(format!(
                        "-produce {other} is not supported: krusty kotlinc-native produces a \
                         program or a library"
                    ))
                }
            },
            "-nopack" => nopack = true,
            "-Xnative-parallel" => parallel = true,
            "-output" | "-o" => output = Some(PathBuf::from(value()?)),
            "-target" => target = Some(value()?),
            "-module-name" => module_name = Some(value()?),
            // krusty never links the platform libraries implicitly: a compilation is always what
            // `-no-default-libs` makes.
            "-no-default-libs" | "-nodefaultlibs" => {}
            // The compilation's standard library is always the distribution's, so the one a command
            // line names with `-library` beside this is the same KLIB, not a replacement.
            "-nostdlib" => {}
            "-Xbinary" => {
                let selected = value()?;
                let Some((option, setting)) = selected.split_once('=') else {
                    return Err("-Xbinary requires an option and value".to_owned());
                };
                if !krusty_native::supports_binary_option(option, setting) {
                    return Err(format!("unsupported Native binary option {selected}"));
                }
            }
            other if other.starts_with('-') => {
                let occupancy = if SHARED_ARGUMENTS.contains(&other) {
                    crate::cli::argument_occupancy(release, argument)
                } else {
                    crate::cli::language_argument(release, argument)
                };
                match occupancy {
                    Some(LanguageArgument::Alone) => shared.push(argument.clone()),
                    Some(LanguageArgument::WithValue) => {
                        shared.push(argument.clone());
                        shared.push(value()?);
                    }
                    None => {
                        return Err(format!(
                            "option {other} is not supported by krusty kotlinc-native"
                        ))
                    }
                }
            }
            source => {
                has_sources = true;
                shared.push(source.to_string());
            }
        }
    }
    let target = match target.as_deref() {
        None | Some("host") => NativeTarget::host()
            .filter(|host| host.konan_name().is_some())
            .ok_or("this host is not a Kotlin/Native target; name one with -target")?,
        Some(name) => NativeTarget::from_konan_name(name).ok_or_else(|| {
            format!(
                "unknown target {name}; krusty kotlinc-native supports linux_x64 and linux_arm64"
            )
        })?,
    };
    if parallel && target.konan_name() != Some("linux_x64") {
        return Err(format!(
            "-Xnative-parallel is supported on linux_x64 only, not {}",
            target.konan_name().unwrap_or("this target")
        ));
    }
    if !has_sources {
        return Err("no source files".to_string());
    }
    let read = crate::cli::parse_native(shared);
    let problems = read
        .argument_errors
        .iter()
        .map(|error| crate::kotlinc_arguments::render(error))
        .chain(read.errors.iter().cloned())
        .chain(
            read.language_feature_problems
                .iter()
                .filter(|problem| problem.is_error)
                .map(|problem| crate::kotlinc_arguments::render(&problem.message)),
        )
        .chain(read.configuration_errors.iter().cloned())
        .chain(read.retired_version_error)
        .collect::<Vec<_>>();
    if !problems.is_empty() {
        return Err(problems.join("\n"));
    }
    let sources = read
        .sources
        .iter()
        .map(|path| NativeSource {
            path: PathBuf::from(path),
            fragment: read.source_fragments.get(path).copied(),
            common: read.common_sources.contains(path),
        })
        .collect();
    let mut options = NativeCompileOptions::new(sources, target);
    // Kotlin/Native follows the language and the declared library contracts by default; only
    // `-Xkotlinc-compatible` reproduces kotlinc-native's defects and platform behaviors. The
    // shared reader has also read the quirk arguments of argument files.
    let fixes = fixes.union(read.quirk_fixes);
    let fixes = if read.kotlinc_compatible {
        fixes
    } else {
        QuirkFixes::contract().union(fixes)
    };
    options.features = read.language_settings.features.with_fixes(fixes);
    options.api_version = read.language_settings.api_version;
    options.libraries = libraries;
    options.plugins = read.plugins;
    options.worker_threads = read.worker_threads;
    options.report_all_warnings = read.report_all_warnings;
    options.parallel = parallel;
    options.output = output;
    options.module_name = module_name;
    options.separate_fragment_libraries = read.separate_fragment_libraries.clone();
    // `-nopack` only shapes a library; a program has no packed form to decline.
    if library {
        options.produce = NativeProduct::Library { packed: !nopack };
    }
    Ok(Invocation::Compile(Box::new(options)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arguments(text: &str) -> Vec<String> {
        text.split(' ').map(str::to_string).collect()
    }

    #[test]
    fn native_parallel_is_refused_where_it_is_not_supported() {
        assert_eq!(
            parse(&arguments("-target linux_arm64 -Xnative-parallel a.kt")).unwrap_err(),
            "-Xnative-parallel is supported on linux_x64 only, not linux_arm64"
        );
    }

    #[test]
    fn native_parallel_is_off_unless_asked_for() {
        let Invocation::Compile(plain) =
            parse(&arguments("-target linux_x64 a.kt")).expect("parses")
        else {
            panic!("a compilation")
        };
        assert!(!plain.parallel);
        let Invocation::Compile(parallel) =
            parse(&arguments("-target linux_x64 -Xnative-parallel a.kt")).expect("parses")
        else {
            panic!("a compilation")
        };
        assert!(parallel.parallel);
    }

    #[test]
    fn kotlin_native_spellings_build_the_options() {
        let Invocation::Compile(options) = parse(&arguments(
            "-p program -o out/app -target linux_arm64 -l a.klib -library=b -module-name app \
             -no-default-libs a.kt b.kt",
        ))
        .expect("parses") else {
            panic!("not a compilation");
        };
        assert_eq!(options.features.reference().fixes(), QuirkFixes::contract());
        let mut expected = NativeCompileOptions::new(
            vec![
                NativeSource::plain(PathBuf::from("a.kt")),
                NativeSource::plain(PathBuf::from("b.kt")),
            ],
            NativeTarget::from_konan_name("linux_arm64").expect("a target"),
        );
        expected.features = crate::cli::language_settings(Vec::<String>::new())
            .settings
            .features
            .with_fixes(QuirkFixes::contract());
        expected.libraries = vec![PathBuf::from("a.klib"), PathBuf::from("b")];
        expected.output = Some(PathBuf::from("out/app"));
        expected.module_name = Some("app".to_string());
        assert_eq!(*options, expected);
    }

    #[test]
    fn backend_threads_is_read_as_kotlinc_native_reads_it() {
        for line in [
            "-Xbackend-threads=4 a.kt",
            "-Xbackend-threads 0 a.kt",
            "a.kt -Xbackend-threads=2",
        ] {
            assert!(
                matches!(parse(&arguments(line)), Ok(Invocation::Compile(_))),
                "{line}"
            );
        }
        let threads = |line: &str| match parse(&arguments(line)) {
            Ok(Invocation::Compile(options)) => options.worker_threads.map(|n| n.get()),
            other => panic!("{line}: {other:?}"),
        };
        assert_eq!(threads("-Xbackend-threads=4 a.kt"), Some(4));
        assert_eq!(threads("-Xbackend-threads 0 a.kt"), None);
        assert_eq!(
            parse(&arguments("-Xbackend-threads=-1 a.kt")),
            Err("-Xbackend-threads value cannot be negative".to_string())
        );
        assert_eq!(
            parse(&arguments("-Xbackend-threads=many a.kt")),
            Err(
                "cannot parse -Xbackend-threads value: \"many\". Please use an integer number"
                    .to_string()
            )
        );
    }

    #[test]
    fn a_library_is_packed_unless_asked_not_to() {
        let produced = |line: &str| {
            let Invocation::Compile(options) = parse(&arguments(line)).expect("parses") else {
                panic!("not a compilation");
            };
            (options.produce, options.output_path())
        };
        assert_eq!(
            produced("-p library -o out/lib lib.kt"),
            (
                NativeProduct::Library { packed: true },
                PathBuf::from("out/lib.klib")
            )
        );
        assert_eq!(
            produced("-produce=library -nopack -o out/lib lib.kt"),
            (
                NativeProduct::Library { packed: false },
                PathBuf::from("out/lib")
            )
        );
        assert_eq!(
            produced("-p library lib.kt"),
            (
                NativeProduct::Library { packed: true },
                PathBuf::from("library.klib")
            )
        );
        // A later `-produce program` wins, and a program has no packed form to decline.
        assert_eq!(
            produced("-p library -p program -nopack -o app main.kt"),
            (NativeProduct::Program, PathBuf::from("app.kexe"))
        );
    }

    #[test]
    fn a_common_fragments_libraries_are_kept_for_a_separate_compilation() {
        let structure = "-Xmulti-platform -Xfragments=common -Xfragment-sources=common:a.kt \
                         -Xfragments=main -Xfragment-sources=main:b.kt \
                         -Xfragment-refines=main:common a.kt b.kt";
        let Invocation::Compile(options) = parse(&arguments(&format!(
            "-Xseparate-kmp-compilation -Xfragment-dependency=common:lib.klib \
             -Xfragment-friend-dependency=common:friend.klib {structure}"
        )))
        .expect("parses") else {
            panic!("not a compilation");
        };
        assert_eq!(
            options.separate_fragment_libraries,
            vec![PathBuf::from("lib.klib"), PathBuf::from("friend.klib")]
        );
        let Invocation::Compile(options) = parse(&arguments(structure)).expect("parses") else {
            panic!("not a compilation");
        };
        assert_eq!(options.separate_fragment_libraries, Vec::<PathBuf>::new());
        assert_eq!(
            parse(&arguments(&format!(
                "-Xfragment-dependency=common:lib.klib {structure}"
            ))),
            Err(
                "-Xfragment-dependency flag could be used only with -Xseparate-kmp-compilation"
                    .to_string()
            )
        );
    }

    #[test]
    fn the_kotlin_package_opt_in_is_a_shared_flag() {
        let Invocation::Compile(options) =
            parse(&arguments("-Xallow-kotlin-package a.kt")).expect("parses")
        else {
            panic!("not a compilation");
        };
        assert_eq!(
            options.sources,
            vec![NativeSource::plain(PathBuf::from("a.kt"))]
        );
    }

    #[test]
    fn a_shared_flag_stands_alone_and_a_shared_value_follows_its_option() {
        let Invocation::Compile(options) = parse(&arguments(
            "-Xexpect-actual-classes a.kt -opt-in kotlin.ExperimentalStdlibApi b.kt",
        ))
        .expect("parses") else {
            panic!("not a compilation");
        };
        assert_eq!(
            options.sources,
            vec![
                NativeSource::plain(PathBuf::from("a.kt")),
                NativeSource::plain(PathBuf::from("b.kt")),
            ]
        );
        let Invocation::Compile(options) = parse(&arguments(
            "a.kt -Xexpect-actual-classes -o app -Xexpect-actual-classes",
        ))
        .expect("parses") else {
            panic!("not a compilation");
        };
        assert_eq!(
            options.sources,
            vec![NativeSource::plain(PathBuf::from("a.kt"))]
        );
        assert_eq!(options.output, Some(PathBuf::from("app")));
    }

    #[test]
    fn kotlin_native_follows_the_contract_unless_it_asks_to_be_kotlinc_compatible() {
        let fixes = |line: &str| {
            let Invocation::Compile(options) = parse(&arguments(line)).expect("parses") else {
                panic!("not a compilation");
            };
            options.features.reference().fixes()
        };
        assert_eq!(fixes("-target linux_x64 a.kt"), QuirkFixes::contract());
        assert_eq!(
            fixes("-Xkotlinc-compatible -target linux_x64 a.kt"),
            QuirkFixes::NONE
        );
    }

    #[test]
    fn an_argument_file_can_ask_for_kotlinc_compatibility() {
        let directory = std::env::temp_dir().join(format!("compat-args-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("a scratch directory");
        let file = directory.join("compat.args");
        std::fs::write(&file, "-Xkotlinc-compatible\n").expect("an argument file");
        let Invocation::Compile(options) = parse(&[
            "-target".to_string(),
            "linux_x64".to_string(),
            "a.kt".to_string(),
            format!("@{}", file.display()),
        ])
        .expect("parses") else {
            panic!("not a compilation");
        };
        assert_eq!(options.features.reference().fixes(), QuirkFixes::NONE);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn fixing_kotlinc_quirks_is_asked_by_name() {
        use krusty::kotlin_version::{Quirk, QuirkKind};
        let fixes = |line: &str| {
            let Invocation::Compile(options) = parse(&arguments(line)).expect("parses") else {
                panic!("not a compilation");
            };
            options.features.reference().fixes()
        };
        // Compatible with kotlinc, so that only the fixes a line names are asked for.
        let fixes = |line: &str| {
            fixes(&format!(
                "{} {line}",
                krusty::kotlin_version::KOTLINC_COMPATIBLE
            ))
        };
        assert_eq!(
            fixes("-Xfix-kotlinc-defects -target linux_x64 a.kt"),
            QuirkFixes::all(QuirkKind::Defect)
        );
        assert_eq!(
            fixes("-Xjvm-platform-behavior -Xfix-kotlinc-defects -target linux_x64 a.kt"),
            QuirkFixes::all(QuirkKind::Defect).union(QuirkFixes::all(QuirkKind::PlatformBehavior))
        );
        let named = fixes(
            "-Xjvm-platform-behavior=ArrayListAddAllGrowsBeforeReadingItsArgument \
             -target linux_x64 a.kt",
        );
        assert!(named.fixes(Quirk::ArrayListAddAllGrowsBeforeReadingItsArgument));
        assert_eq!(
            fixes("-Xkotlinc-native-runtime -target linux_x64 a.kt"),
            QuirkFixes::all(QuirkKind::NativeRuntime)
        );
        let reproduced =
            fixes("-Xkotlinc-native-runtime=SingleElementListIsArrayList -target linux_x64 a.kt");
        assert!(reproduced.reproduces(Quirk::SingleElementListIsArrayList));
        let Err(error) = parse(&arguments(
            "-Xfix-kotlinc-defects=true -target linux_x64 a.kt",
        )) else {
            panic!("an unknown quirk is refused");
        };
        let refusal = QuirkFixes::from_argument("-Xfix-kotlinc-defects=true")
            .expect("a fix argument")
            .expect_err("no quirk is named true");
        assert_eq!(error, refusal);
    }

    #[test]
    fn what_krusty_cannot_honor_is_refused_by_name() {
        assert_eq!(
            parse(&arguments("-g main.kt")),
            Err("option -g is not supported by krusty kotlinc-native".to_string())
        );
        assert_eq!(
            parse(&arguments("-p dynamic main.kt")),
            Err(
                "-produce dynamic is not supported: krusty kotlinc-native produces a program or \
                 a library"
                    .to_string()
            )
        );
        assert_eq!(
            parse(&arguments("-target mingw_x64 main.kt")),
            Err(
                "unknown target mingw_x64; krusty kotlinc-native supports linux_x64 and \
                 linux_arm64"
                    .to_string()
            )
        );
        assert_eq!(
            parse(&arguments("-o app")),
            Err("no source files".to_string())
        );
        assert_eq!(
            parse(&arguments("main.kt -l")),
            Err("option -l needs a value".to_string())
        );
        assert_eq!(parse(&arguments("-h")), Ok(Invocation::Help));
    }

    /// `kotlinc-native` reads `-progressive` through the Native parser: a feature neither modeled
    /// nor inert for Native is refused there, by name, before any compilation starts.
    #[test]
    fn progressive_refusal_comes_through_the_native_parser() {
        let feature = "ReportExposedTypeForInternalTypeParameterBounds";
        assert_eq!(
            parse(&arguments("-progressive -language-version 2.2 a.kt")).err(),
            Some(format!(
                "krusty does not implement the language feature '{feature}' selected by \
                 '-progressive'"
            ))
        );
        let release = crate::cli::configured_reference().expect("a configured reference");
        let stable = krusty::language_version::LanguageVersion::default_for(release);
        assert!(parse(&arguments(&format!(
            "-progressive -language-version {stable} a.kt"
        )))
        .is_ok());
    }
}
