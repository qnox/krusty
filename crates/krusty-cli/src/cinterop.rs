//! `krusty cinterop`: Kotlin/Native's `cinterop` tool, taking its options.
//!
//! The options are spelled as Kotlin/Native 2.4.20's `cinterop -help` lists them, and an option's
//! value follows it (`-o zlib`) or is joined to it by `=` (`-linker-option=-lz`). An option krusty
//! cannot honor is refused by name rather than ignored, since the library would silently differ.

use std::path::PathBuf;

use krusty::kotlin_version::QuirkFixes;
use krusty_native::cinterop::CinteropOptions;
use krusty_native::NativeTarget;

pub const HELP: &str = "\
Usage: krusty cinterop options_list
Options:
    -def -> the library definition file { String }
    -header -> header file to produce kotlin bindings for { String }
    -pkg -> place generated bindings to the package { String }
    -output, -o [nativelib] -> specifies the resulting library file { String }
    -target [host] -> native target to compile to (linux_x64, linux_arm64) { String }
    -compiler-option -> additional compiler option { String }
    -compiler-options -> additional compiler options (allows to add several options separated by spaces) { String }
    -linker-option -> additional linker option { String }
    -linker-options -> additional linker options (allows to add several options separated by spaces) { String }
    -nopack [false] -> Don't pack the produced library into a klib file
    -no-default-libs [false] -> don't link the libraries from dist/klib automatically
    -library, -l -> a library the .def file's `depends` names, whose types this library refers to { String }
    -Xmodule-name -> A full name of the library used for dependency resolution { String }
    -Xccall-mode [direct] -> CCall mode; krusty generates @CCall.Direct only { direct }
    -Xstock-only-signatures -> for a replacement of a Kotlin/Native platform library, the file of the
        signatures only the replaced library declares, as `klib dump-metadata-signatures` lists them
        (krusty's own) { String }
    -Xgenerator-identity -> print what makes krusty's platform libraries and exit; `just
        platform-libraries` records it beside them
    -Xkotlinc-compatible -> reproduce kotlinc-native's defects instead of fixing them
    -Xfix-kotlinc-defects[=<quirk>,...] -> fix kotlinc's defects, or the ones named, when
        -Xkotlinc-compatible reproduces them
    -Xskip-def-code -> leave the C code of the .def file out: building needs no C compiler, and the
        functions that code defines stay declared but not callable
    -help, -h -> Usage info
";

/// What a `cinterop` command line asks for.
#[derive(Debug, PartialEq, Eq)]
pub enum Invocation {
    Help,
    /// `-Xgenerator-identity`: print [`krusty_native::GENERATOR`].
    GeneratorIdentity,
    Build(Box<CinteropOptions>),
}

/// Read the arguments that follow `krusty cinterop`.
pub fn parse(arguments: &[String]) -> Result<Invocation, String> {
    let mut def = None;
    let mut headers = Vec::new();
    let mut package = None;
    let mut output = None;
    let mut target = None;
    let mut compiler_options = Vec::new();
    let mut linker_options = Vec::new();
    let mut no_pack = false;
    let mut module_name = None;
    let mut stock_only_signatures = None;
    let mut fixes = QuirkFixes::NONE;
    let mut compatible = false;
    let mut disable_experimental_annotation = false;
    let mut skip_def_code = false;
    let mut libraries = Vec::new();
    let mut arguments = arguments.iter();
    while let Some(argument) = arguments.next() {
        if argument == krusty::kotlin_version::KOTLINC_COMPATIBLE {
            compatible = true;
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
            "-Xgenerator-identity" => return Ok(Invocation::GeneratorIdentity),
            "-def" => def = Some(PathBuf::from(value()?)),
            "-header" => headers.push(value()?),
            "-pkg" => package = Some(value()?),
            "-output" | "-o" => output = Some(PathBuf::from(value()?)),
            "-target" => target = Some(value()?),
            "-compiler-option" => compiler_options.push(value()?),
            "-compiler-options" | "-compilerOpts" => {
                compiler_options.extend(value()?.split_whitespace().map(str::to_string))
            }
            "-linker-option" => linker_options.push(value()?),
            "-linker-options" | "-linkerOpts" => {
                linker_options.extend(value()?.split_whitespace().map(str::to_string))
            }
            "-nopack" => no_pack = true,
            // krusty's library never depends on the platform libraries: it is always what
            // `-no-default-libs` makes.
            "-no-default-libs" | "-nodefaultlibs" => {}
            "-Xmodule-name" => module_name = Some(value()?),
            "-library" | "-l" => libraries.push(PathBuf::from(value()?)),
            "-Xdisable-experimental-annotation" => disable_experimental_annotation = true,
            "-Xstock-only-signatures" => stock_only_signatures = Some(PathBuf::from(value()?)),
            "-Xskip-def-code" => skip_def_code = true,
            "-Xccall-mode" => match value()?.as_str() {
                "direct" => {}
                other => {
                    return Err(format!(
                        "-Xccall-mode {other} is not supported: krusty calls C directly and \
                         generates @CCall.Direct only"
                    ))
                }
            },
            other if other.starts_with('-') => {
                return Err(format!(
                    "option {other} is not supported by krusty cinterop"
                ))
            }
            other => return Err(format!("unexpected argument {other}")),
        }
    }
    let target = match target.as_deref() {
        None | Some("host") => NativeTarget::host()
            .filter(|host| host.konan_name().is_some())
            .ok_or("this host is not a Kotlin/Native target; name one with -target")?,
        Some(name) => NativeTarget::from_konan_name(name).ok_or_else(|| {
            format!("unknown target {name}; krusty cinterop supports linux_x64 and linux_arm64")
        })?,
    };
    if def.is_none() && headers.is_empty() {
        return Err("cinterop needs a -def file or a -header".to_string());
    }
    // The driver chooses the reproduced release once; an invalid environment fails here.
    let release = crate::cli::configured_reference()?;
    let mut options = CinteropOptions::new(
        output.unwrap_or_else(|| PathBuf::from("nativelib")),
        target,
        release,
    );
    options.def = def;
    options.headers = headers;
    options.package = package;
    options.compiler_options = compiler_options;
    options.linker_options = linker_options;
    options.no_pack = no_pack;
    options.module_name = module_name;
    options.stock_only_signatures = stock_only_signatures;
    options.disable_experimental_annotation = disable_experimental_annotation;
    options.skip_def_code = skip_def_code;
    options.libraries = libraries;
    // Like a Kotlin/Native compilation, cinterop follows the language and the C library by
    // default, and only `-Xkotlinc-compatible` reproduces kotlinc-native's defects.
    options.fixes = if compatible {
        fixes
    } else {
        QuirkFixes::contract().union(fixes)
    };
    Ok(Invocation::Build(Box::new(options)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arguments(text: &str) -> Vec<String> {
        text.split(' ').map(str::to_string).collect()
    }

    #[test]
    fn kotlin_native_spellings_build_the_options() {
        let mut command = arguments(
            "-def zlib.def -o out/zlib -target linux_arm64 -pkg z -compiler-option -DX=1 \
             -linker-option=-lm -header extra.h -nopack -no-default-libs -Xccall-mode direct \
             -Xmodule-name zz -Xstock-only-signatures stock.sigs -Xdisable-experimental-annotation \
             -Xskip-def-code -compiler-options",
        );
        command.push("-I/a -I/b".to_string());
        let Invocation::Build(options) = parse(&command).expect("parses") else {
            panic!("not a build");
        };
        let mut expected = CinteropOptions::new(
            PathBuf::from("out/zlib"),
            NativeTarget::from_konan_name("linux_arm64").expect("a target"),
            krusty::kotlin_version::environment_release(),
        );
        expected.def = Some(PathBuf::from("zlib.def"));
        expected.headers = vec!["extra.h".to_string()];
        expected.package = Some("z".to_string());
        expected.compiler_options =
            vec!["-DX=1".to_string(), "-I/a".to_string(), "-I/b".to_string()];
        expected.linker_options = vec!["-lm".to_string()];
        expected.no_pack = true;
        expected.module_name = Some("zz".to_string());
        expected.stock_only_signatures = Some(PathBuf::from("stock.sigs"));
        expected.disable_experimental_annotation = true;
        expected.skip_def_code = true;
        assert_eq!(*options, expected);
    }

    #[test]
    fn a_library_is_made_with_the_defects_fixed_unless_kotlinc_compatible_is_asked() {
        use krusty::kotlin_version::Quirk;
        let fixes = |line: &str| {
            let Invocation::Build(options) = parse(&arguments(line)).expect("parses") else {
                panic!("not a build");
            };
            options.fixes
        };
        assert_eq!(fixes("-def z.def"), QuirkFixes::contract());
        assert_eq!(fixes("-def z.def -Xkotlinc-compatible"), QuirkFixes::NONE);
        let named = fixes(
            "-def z.def -Xkotlinc-compatible \
             -Xfix-kotlinc-defects=NativeCinteropDirectModeLeavesAnExternInlineFunctionUncallable",
        );
        assert!(named.fixes(Quirk::NativeCinteropDirectModeLeavesAnExternInlineFunctionUncallable));
        let refusal = QuirkFixes::from_argument("-Xfix-kotlinc-defects=NoSuchQuirk")
            .expect("a fix argument")
            .expect_err("no quirk has that name");
        assert_eq!(
            parse(&arguments("-def z.def -Xfix-kotlinc-defects=NoSuchQuirk")),
            Err(refusal)
        );
    }

    #[test]
    fn what_krusty_cannot_honor_is_refused_by_name() {
        assert_eq!(
            parse(&arguments("-def z.def -staticLibrary libz.a")),
            Err("option -staticLibrary is not supported by krusty cinterop".to_string())
        );
        assert_eq!(
            parse(&arguments("-def z.def -Xccall-mode indirect")),
            Err(
                "-Xccall-mode indirect is not supported: krusty calls C directly and generates \
                 @CCall.Direct only"
                    .to_string()
            )
        );
        assert_eq!(
            parse(&arguments("-def z.def -Xccall-mode both")),
            Err(
                "-Xccall-mode both is not supported: krusty calls C directly and generates \
                 @CCall.Direct only"
                    .to_string()
            )
        );
        assert_eq!(
            parse(&arguments("-def z.def -target mingw_x64")),
            Err(
                "unknown target mingw_x64; krusty cinterop supports linux_x64 and linux_arm64"
                    .to_string()
            )
        );
        assert_eq!(
            parse(&arguments("-o z")),
            Err("cinterop needs a -def file or a -header".to_string())
        );
        assert_eq!(
            parse(&arguments("-def")),
            Err("option -def needs a value".to_string())
        );
        assert_eq!(parse(&arguments("-h")), Ok(Invocation::Help));
        assert_eq!(
            parse(&arguments("-Xgenerator-identity")),
            Ok(Invocation::GeneratorIdentity)
        );
    }
}
