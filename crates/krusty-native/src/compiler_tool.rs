//! The Native compiler tool: Kotlin sources and their KLIBs to a static program on disk, taking
//! the options Kotlin/Native's `kotlinc-native` takes.
//!
//! The program is compiled against the Native stdlib and the `-library` KLIBs, whose bodies it
//! compiles too, then linked by krusty's own linker with the shared libraries those KLIBs' link
//! facts name. A library (`-produce library`) is the same analysis written as a KLIB instead of
//! code, recording the `-library` KLIBs it compiled against as its dependencies. Nothing here
//! searches for another compiler: the stdlib is the provisioned Kotlin/Native distribution's
//! ([`krusty::toolchain::kotlin_stdlib_klib`]).

use std::path::{Path, PathBuf};

use crate::codegen::{CraneliftBackend, DependencyOperations, Entry};
use crate::interop_libraries::NativeKlibInputs;
use crate::NativeTarget;
use krusty::backend::fragment_actualization::SeparateActualization;
use krusty::compilation_target::CompilationTarget;
use krusty::diag::DiagSink;
use krusty::features::LangFeatures;
use krusty::klib::write::{
    write_entries_archive, write_entries_directory, KlibPlatform, KlibStamp,
};
use krusty::klib_libraries::{KlibLibraryInput, KlibStdlibSemantics};
use krusty::klib_writer::backend::KlibBackend;
use krusty::kotlin_version::Quirk;
use krusty::language_version::LanguageVersion;
use krusty::plugins::cli::PluginConfig;
use krusty::source::{SourceFragment, SourceInput};

/// One program compilation, as Kotlin/Native's `kotlinc-native` takes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeCompileOptions {
    /// The Kotlin source files.
    pub sources: Vec<NativeSource>,
    /// `-library`/`-l`: the KLIBs the sources compile against, besides the stdlib.
    pub libraries: Vec<PathBuf>,
    /// `-output`/`-o`: the program to write; `.kexe` is appended unless it is already there.
    pub output: Option<PathBuf>,
    /// `-target`.
    pub target: NativeTarget,
    /// `-module-name`: the program's module, in place of the output's file name.
    pub module_name: Option<String>,
    /// The language features the language settings select.
    pub features: LangFeatures,
    /// `-api-version`. It withholds `@SinceKotlin` declarations newer than this level.
    pub api_version: LanguageVersion,
    /// What the compilation writes: a program, or a library.
    pub produce: NativeProduct,
    /// The libraries the common fragments of a separately compiled multiplatform unit name with
    /// `-Xfragment-dependency`: the ones a platform fragment's class may not redeclare, because
    /// kotlinc-native cannot actualize it.
    pub separate_fragment_libraries: Vec<PathBuf>,
    /// `-Xplugin`, `-P`: the compiler plugins, which krusty runs as its own implementations.
    pub plugins: PluginConfig,
    /// `-Xbackend-threads`: the threads the compilation spends on independent work, such as a
    /// module's files. `None` is one per core.
    pub worker_threads: Option<std::num::NonZeroUsize>,
    /// `-Xreport-all-warnings`: a failed compilation reports its warnings beside its errors.
    pub report_all_warnings: bool,
    /// `-Xnative-parallel`: the program's threads may run on several cores.
    pub parallel: bool,
}

/// What a Kotlin/Native compilation writes (`-produce`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeProduct {
    /// A static executable, `<output>.kexe`.
    Program,
    /// A KLIB other compilations read: `<output>.klib`, or with `-nopack` the directory `<output>`.
    Library { packed: bool },
}

/// One Kotlin source file of a compilation, with its place in a multiplatform source set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeSource {
    pub path: PathBuf,
    /// The `-Xfragments` fragment that lists the file; none outside a fragment structure.
    pub fragment: Option<SourceFragment>,
    /// The file belongs to a fragment the platform leaf refines: a common source.
    pub common: bool,
}

impl NativeSource {
    /// A source file outside any multiplatform source set.
    pub fn plain(path: PathBuf) -> Self {
        Self {
            path,
            fragment: None,
            common: false,
        }
    }
}

impl NativeCompileOptions {
    /// The options of a compilation of `sources` into a program for `target`.
    pub fn new(sources: Vec<NativeSource>, target: NativeTarget) -> Self {
        Self {
            sources,
            libraries: Vec::new(),
            output: None,
            target,
            module_name: None,
            features: LangFeatures::new(),
            api_version: LanguageVersion::default(),
            produce: NativeProduct::Program,
            separate_fragment_libraries: Vec::new(),
            plugins: PluginConfig::default(),
            worker_threads: None,
            report_all_warnings: false,
            parallel: false,
        }
    }

    /// Where the result goes: the output named, else kotlinc-native's `program` or `library`, with
    /// the suffix its kind takes (`.kexe`, `.klib`; none for an unpacked library).
    pub fn output_path(&self) -> PathBuf {
        let (default, suffix) = match self.produce {
            NativeProduct::Program => ("program", Some("kexe")),
            NativeProduct::Library { packed: true } => ("library", Some("klib")),
            NativeProduct::Library { packed: false } => ("library", None),
        };
        let output = self
            .output
            .clone()
            .unwrap_or_else(|| PathBuf::from(default));
        let Some(suffix) = suffix else {
            return output;
        };
        if output
            .extension()
            .is_some_and(|extension| extension == suffix)
        {
            return output;
        }
        let mut name = output.into_os_string();
        name.push(".");
        name.push(suffix);
        PathBuf::from(name)
    }
}

/// Why no program was written.
#[derive(Debug, PartialEq, Eq)]
pub enum NativeCompileError {
    /// The sources have errors: every diagnostic, rendered.
    Diagnostics(String),
    /// What went wrong around the compilation itself: an input, a library, the link, the output.
    Failed(String),
}

impl std::fmt::Display for NativeCompileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Diagnostics(report) => f.write_str(report),
            Self::Failed(message) => writeln!(f, "error: {message}"),
        }
    }
}

impl std::error::Error for NativeCompileError {}

/// A program that was written: where, and the warnings its compilation reported, rendered.
#[derive(Debug)]
pub struct NativeCompiled {
    pub output: PathBuf,
    pub warnings: String,
}

/// Compile and link the program `options` describe and write it.
pub fn compile_native(
    options: &NativeCompileOptions,
) -> Result<NativeCompiled, NativeCompileError> {
    let failed = |message: String| NativeCompileError::Failed(message);
    if options.sources.is_empty() {
        return Err(failed("no source files".to_string()));
    }
    let output = options.output_path();
    let module_name = match &options.module_name {
        Some(name) => name.clone(),
        None => output
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .filter(|stem| !stem.is_empty())
            .ok_or_else(|| failed(format!("`{}` names no program", output.display())))?,
    };
    let session = krusty::features::Session::new(options.features.clone(), &module_name);
    let session = match options.worker_threads {
        Some(threads) => session.with_worker_threads(threads),
        None => session,
    };
    let stdlib =
        krusty::toolchain::kotlin_stdlib_klib(CompilationTarget::Native).ok_or_else(|| {
            failed(
                "the Kotlin/Native stdlib KLIB is not available; set KRUSTY_KOTLIN_NATIVE to a \
             Kotlin/Native distribution"
                    .to_string(),
            )
        })?;
    let mut inputs = options
        .libraries
        .iter()
        .cloned()
        .map(KlibLibraryInput::dependency)
        .collect::<Vec<_>>();
    inputs.push(KlibLibraryInput::platform_stdlib(
        stdlib,
        KlibStdlibSemantics::Native,
    ));
    let phase_clock = krusty::trace::Stopwatch::start();
    let platform =
        crate::PlatformLibraries::prebuilt(session.reference().release(), options.target)
            .map_err(|error| failed(error.to_string()))?;
    let opened = NativeKlibInputs::open_with_platform(
        &inputs,
        options.target,
        crate::signature_link(session.reference()),
        &platform,
    )
    .map_err(|error| failed(error.to_string()))?;
    krusty::trace_compiler!("phase", "open libraries {:?}", phase_clock.elapsed());
    let module_of = |library: &PathBuf| {
        opened
            .module_name(library)
            .map(str::to_owned)
            .ok_or_else(|| {
                failed(format!(
                    "library {} has no manifest unique_name",
                    library.display()
                ))
            })
    };
    let dependencies = options
        .libraries
        .iter()
        .map(module_of)
        .collect::<Result<Vec<_>, _>>()?;
    // kotlinc-native cannot actualize a platform class over one of a common fragment's libraries
    // when the unit is compiled one session per fragment (KT-89466); a compilation that fixes
    // kotlinc's defects links it.
    let separate_actualization = if options.separate_fragment_libraries.is_empty()
        || !session
            .reference()
            .has(Quirk::SeparateKmpCompilationCannotActualizeAFragmentLibraryClass)
    {
        None
    } else {
        Some(SeparateActualization::new(
            options
                .sources
                .iter()
                .enumerate()
                .filter(|(_, source)| !source.common)
                .map(|(index, _)| index as u32),
            options
                .separate_fragment_libraries
                .iter()
                .map(module_of)
                .collect::<Result<Vec<_>, _>>()?,
        ))
    };
    let stubs = opened.bitcode_stubs();
    let included = opened.included_archives().clone();
    let (libraries, imports) = opened.into_parts();
    let libraries = libraries.with_api_version(options.api_version);

    let mut texts = Vec::new();
    let mut stems = Vec::new();
    let mut paths = Vec::new();
    for source in &options.sources {
        let path = &source.path;
        texts.push(
            std::fs::read_to_string(path)
                .map_err(|error| failed(format!("cannot read {}: {error}", path.display())))?,
        );
        stems.push(
            path.file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_default(),
        );
        paths.push(path.display().to_string());
    }
    let source_inputs = texts
        .iter()
        .zip(&stems)
        .zip(&options.sources)
        .map(|((text, stem), source)| {
            let input = SourceInput::kotlin(text).with_file_stem(stem);
            let input = match source.fragment {
                Some(fragment) => input.with_fragment(fragment),
                None => input,
            };
            if source.common {
                input.common()
            } else {
                input
            }
        })
        .collect::<Vec<_>>();

    let supported = krusty::kotlin_version::KotlinVersion::supported()
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>();
    let reproduced_releases = supported.iter().map(String::as_str).collect::<Vec<_>>();
    let plugins = krusty::plugins::command_line::resolve(
        &options.plugins,
        &[],
        session.module_name(),
        &reproduced_releases,
    );
    if !plugins.errors.is_empty() {
        return Err(failed(plugins.errors.join("\nerror: ")));
    }
    let notes = plugins
        .notes
        .iter()
        .map(|note| format!("info: {note}\n"))
        .collect::<String>();

    let mut diags = DiagSink::new();
    let phase_clock = krusty::trace::Stopwatch::start();
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &source_inputs,
        krusty::frontend::PlatformProvider::new(CompilationTarget::Native, Box::new(libraries))
            .with_native_plugins(plugins.native),
        &session,
        &mut diags,
    );
    krusty::trace_compiler!("phase", "analysis {:?}", phase_clock.elapsed());
    let phase_clock = krusty::trace::Stopwatch::start();
    let artifacts = match options.produce {
        NativeProduct::Program => {
            let mut backend = CraneliftBackend::new(options.target)
                .with_entry(Entry::Main)
                .with_parallel(options.parallel)
                .with_dependency_operations(DependencyOperations::reproducing(session.reference()));
            if let Some(actualization) = separate_actualization {
                backend = backend.with_separate_actualization(actualization);
            }
            backend = backend.with_non_blocking_c_functions(
                stubs
                    .non_blocking_symbols()
                    .map_err(|error| failed(format!("link: {error}")))?,
            );
            krusty::compiler::emit_analyzed(analysis, &stems, &backend, &mut diags)
        }
        NativeProduct::Library { .. } => {
            let backend = KlibBackend::new(
                KlibPlatform::Native,
                KlibStamp::new(
                    session.features().release(),
                    session.features().language_version(),
                ),
            )
            .with_native_target(options.target)
            .map_err(|error| failed(error.to_string()))?
            .with_dependencies(dependencies)
            .requiring_executable_ir();
            krusty::compiler::emit_analyzed(analysis, &stems, &backend, &mut diags)
        }
    };
    krusty::trace_compiler!(
        "phase",
        "lowering and code generation {:?}",
        phase_clock.elapsed()
    );
    let rendered = paths
        .iter()
        .zip(&texts)
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect::<Vec<_>>();
    if diags.has_errors() && !options.report_all_warnings {
        diags.retain_errors();
    }
    let report = diags.render_all(&rendered, krusty::diag::DiagnosticNames::Hidden);
    if diags.has_errors() {
        return Err(NativeCompileError::Diagnostics(report));
    }
    if let NativeProduct::Library { packed } = options.produce {
        write_library(&output, packed, &artifacts)
            .map_err(|error| failed(format!("cannot write {}: {error}", output.display())))?;
        return Ok(NativeCompiled {
            output,
            warnings: notes + &report,
        });
    }

    let mut objects = artifacts
        .iter()
        .filter(|(name, _)| name.ends_with(".o"))
        .map(|(_, bytes)| bytes.as_slice())
        .collect::<Vec<_>>();
    let phase_clock = krusty::trace::Stopwatch::start();
    let helper_objects = stubs
        .objects_for(&objects)
        .map_err(|error| failed(format!("link: {error}")))?;
    objects.extend(helper_objects.iter().map(Vec::as_slice));
    let archive_objects = included
        .objects_for(&objects)
        .map_err(|error| failed(format!("link: {error}")))?;
    objects.extend(archive_objects.iter().map(Vec::as_slice));
    let image = crate::linker::link_program_with_libraries(&objects, &imports, options.target)
        .map_err(|error| failed(format!("link: {error}")))?;
    krusty::trace_compiler!("phase", "link {:?}", phase_clock.elapsed());
    let written =
        |error: std::io::Error| failed(format!("cannot write {}: {error}", output.display()));
    if let Some(parent) = output
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent).map_err(written)?;
    }
    std::fs::write(&output, image).map_err(written)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&output, std::fs::Permissions::from_mode(0o755))
            .map_err(written)?;
    }
    Ok(NativeCompiled {
        output,
        warnings: notes + &report,
    })
}

/// Write a library's entries to `output`: the `.klib` archive, or the unpacked directory. A
/// library already at `output` is replaced whole, so no fragment or IR component of the previous
/// one survives into the new one; anything else there is not ours to delete.
fn write_library(
    output: &Path,
    packed: bool,
    entries: &[(String, Vec<u8>)],
) -> std::io::Result<()> {
    if output.is_dir() {
        if !output.join("default/manifest").is_file() {
            return Err(std::io::Error::other(
                "a directory that is not a library is already there",
            ));
        }
        std::fs::remove_dir_all(output)?;
    }
    if let Some(parent) = output
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)?;
    }
    if packed {
        write_entries_archive(&[], entries, output)
    } else {
        write_entries_directory(&[], entries, output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Arch, Os};

    #[test]
    fn the_program_takes_the_kexe_suffix_once() {
        let paths = [None, Some("out/app"), Some("app.kexe")].map(|output| {
            let mut options = NativeCompileOptions::new(
                vec![NativeSource::plain(PathBuf::from("main.kt"))],
                NativeTarget::new(Arch::X86_64, Os::Linux),
            );
            options.output = output.map(PathBuf::from);
            options.output_path()
        });
        assert_eq!(
            paths,
            ["program.kexe", "out/app.kexe", "app.kexe"].map(PathBuf::from)
        );
    }
}
