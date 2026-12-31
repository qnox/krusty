//! The `cinterop` tool: a `.def` file and its headers to an interop library on disk, taking the
//! options Kotlin/Native's `cinterop` takes.
//!
//! The library is the one [`super::library`] builds, in Kotlin/Native's direct-call format, plus
//! the link facts of the C libraries the `.def` file's `linkerOpts` name ([`super::link_facts`]),
//! so that a Native program built against it later links with nothing but its libraries. The
//! headers are read below the target's own sysroot, a pinned C library archive that krusty
//! downloads and caches, not the build machine's root.

use std::path::{Path, PathBuf};

use super::def_file::DefFile;
use super::library::{interop_library, CinteropError, DefCode, InteropDependency, InteropRequest};
use super::link_facts::{self, LinkerOptions};
use super::preprocessor::IncludeDir;
use crate::linker::ImportLibrary;
use crate::NativeTarget;
use krusty::klib::write::KlibStamp;
use krusty::kotlin_version::{KotlinVersion, QuirkFixes};
use krusty::language_version::LanguageVersion;

/// One `cinterop` invocation, as Kotlin/Native's tool takes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CinteropOptions {
    /// `-def`: the library definition file.
    pub def: Option<PathBuf>,
    /// `-header`: headers read after the `.def` file's own.
    pub headers: Vec<String>,
    /// `-pkg`: the package of the declarations, in place of the `.def` file's `package`.
    pub package: Option<String>,
    /// `-o`/`-output`: the library to write. `.klib` is appended unless it is already there or
    /// the library is written unpacked.
    pub output: PathBuf,
    /// `-target`.
    pub target: NativeTarget,
    /// `-compiler-option` (and the words of `-compiler-options`): after the `.def` file's
    /// `compilerOpts`.
    pub compiler_options: Vec<String>,
    /// `-linker-option` (and the words of `-linker-options`): after the `.def` file's
    /// `linkerOpts`.
    pub linker_options: Vec<String>,
    /// `-nopack`: write the library as a directory instead of a `.klib` archive.
    pub no_pack: bool,
    /// `-Xmodule-name`: the library's unique name, in place of the output's file name.
    pub module_name: Option<String>,
    /// `-Xstock-only-signatures`: for krusty's replacement of a Kotlin/Native platform library,
    /// the signatures only the replaced library declares, one per line as Kotlin/Native's
    /// `klib dump-metadata-signatures` renders them. The library records them so that a call of one
    /// is declined by saying so.
    pub stock_only_signatures: Option<PathBuf>,
    /// The kotlinc quirks this invocation fixes: a defect kotlinc-native's `cinterop` has is fixed
    /// unless the invocation asks to be kotlinc-compatible, as a Kotlin/Native compilation is.
    pub fixes: QuirkFixes,
    /// `-Xdisable-experimental-annotation`: leave the library's declarations without
    /// `@ExperimentalForeignApi`, as the Kotlin/Native distribution's platform libraries are.
    pub disable_experimental_annotation: bool,
    /// `-Xskip-def-code`: leave the C code of the `.def` file out, so that building the library
    /// needs no C compiler and does not depend on one. Its functions stay declared but not callable.
    pub skip_def_code: bool,
    /// `-library` (`-l`): the interop libraries the `.def` file's `depends` names. What a
    /// dependency's headers declare is referred to as that library declares it.
    pub libraries: Vec<PathBuf>,
    /// The kotlinc release this invocation reproduces, chosen once by its driver. The library is
    /// stamped as that release's cinterop writes it.
    pub release: KotlinVersion,
}

impl CinteropOptions {
    /// The options of an invocation that names only `output`, for `target`, reproducing
    /// `release`.
    pub fn new(output: PathBuf, target: NativeTarget, release: KotlinVersion) -> Self {
        Self {
            def: None,
            headers: Vec::new(),
            package: None,
            output,
            target,
            compiler_options: Vec::new(),
            linker_options: Vec::new(),
            no_pack: false,
            module_name: None,
            stock_only_signatures: None,
            fixes: QuirkFixes::contract(),
            disable_experimental_annotation: false,
            skip_def_code: false,
            libraries: Vec::new(),
            release,
        }
    }
}

/// The stock-only signatures listed in `path`, checked to be rendered signatures, sorted.
fn stock_only_signatures(path: &Path) -> Result<Vec<u8>, CinteropError> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| CinteropError(format!("cannot read {}: {error}", path.display())))?;
    let mut lines = Vec::new();
    for (index, line) in text.lines().enumerate() {
        if krusty::metadata::id_signature::KlibPublicIdSignature::from_rendered(line).is_none() {
            return Err(CinteropError(format!(
                "line {} of {} is not a signature: {line:?}",
                index + 1,
                path.display()
            )));
        }
        lines.push(line);
    }
    lines.sort_unstable();
    lines.dedup();
    Ok(lines
        .iter()
        .map(|line| format!("{line}\n"))
        .collect::<String>()
        .into_bytes())
}

/// The libraries among `libraries` that the `.def` file's `depends` names, in its order. A name
/// is a library's `unique_name` or the last segment of it (`posix` for
/// `org.jetbrains.kotlin.native.platform.posix`).
pub(super) fn dependencies(
    depends: &[String],
    libraries: &[PathBuf],
) -> Result<Vec<InteropDependency>, CinteropError> {
    let opened = libraries
        .iter()
        .map(|path| {
            let unreadable = |error: &dyn std::fmt::Display| {
                CinteropError(format!(
                    "cannot read the library {}: {error}",
                    path.display()
                ))
            };
            let manifest = krusty::klib::KlibArchive::open(path)
                .and_then(|archive| archive.manifest())
                .map_err(|error| unreadable(&error))?;
            let value = |key: &str| {
                manifest
                    .get(key)
                    .map(str::to_owned)
                    .ok_or_else(|| unreadable(&format!("its manifest has no `{key}`")))
            };
            Ok(InteropDependency {
                unique_name: value("unique_name")?,
                package: value("package")?,
                included_headers: manifest
                    .get("includedHeaders")
                    .unwrap_or_default()
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect(),
            })
        })
        .collect::<Result<Vec<_>, CinteropError>>()?;
    let mut opened: Vec<Option<InteropDependency>> = opened.into_iter().map(Some).collect();
    depends
        .iter()
        .map(|name| {
            let index = opened.iter().position(|library| {
                library.as_ref().is_some_and(|library| {
                    library.unique_name == *name
                        || library.unique_name.ends_with(&format!(".{name}"))
                })
            });
            index.and_then(|index| opened[index].take()).ok_or_else(|| {
                CinteropError(format!(
                    "the .def file depends on `{name}`: pass its library with -library"
                ))
            })
        })
        .collect()
}

/// Build the interop library `options` describe and write it; returns where it was written.
pub fn build_interop_library(options: &CinteropOptions) -> Result<PathBuf, CinteropError> {
    let sysroot = target_sysroot(options.target)?;
    let c_library = link_facts::target_c_library(&sysroot, options.target)?;
    build_below_sysroot(options, sysroot, c_library)
}

/// The sysroot of `target`: the C library archive krusty pins for the target
/// (`src/native_sysroots.tsv`), downloaded into its dependency cache on first use. It is the
/// toolchain dependency Kotlin/Native builds the target against, but krusty reads no Kotlin/Native
/// distribution to find it.
pub fn target_sysroot(target: NativeTarget) -> Result<PathBuf, CinteropError> {
    let konan_target = target.konan_name().ok_or_else(|| {
        CinteropError(format!(
            "Kotlin/Native has no interop library format for {target}"
        ))
    })?;
    krusty::toolchain::native_sysroot::native_sysroot(konan_target).map_err(CinteropError)
}

/// [`build_interop_library`] reading the target's headers below `sysroot`, with the target C
/// library's export facts (`c_library`) carried beside the library's own link facts.
fn build_below_sysroot(
    options: &CinteropOptions,
    sysroot: PathBuf,
    c_library: Vec<ImportLibrary>,
) -> Result<PathBuf, CinteropError> {
    let def =
        match &options.def {
            Some(path) => DefFile::parse(&std::fs::read_to_string(path).map_err(|error| {
                CinteropError(format!("cannot read {}: {error}", path.display()))
            })?),
            None => DefFile::default(),
        };
    let Some(konan_target) = options.target.konan_name() else {
        return Err(CinteropError(format!(
            "Kotlin/Native has no interop library format for {}",
            options.target
        )));
    };
    let stem = |path: &Path| {
        path.file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .map(|name| {
                name.strip_suffix(".klib")
                    .map(str::to_string)
                    .unwrap_or(name)
            })
    };
    let library_name = stem(&options.output)
        .filter(|name| !name.is_empty())
        .ok_or_else(|| CinteropError(format!("`{}` names no library", options.output.display())))?;
    let unique_name = options.module_name.clone().unwrap_or(library_name.clone());
    // The package: `-pkg`, else the `.def` file's `package`, else the `.def` file's name, as
    // Kotlin/Native chooses it.
    let default_package = match (&options.package, &options.def) {
        (Some(package), _) => package.clone(),
        (None, Some(path)) if def.value("package", "linux", konan_target).is_none() => stem(path)
            .map(|name| {
                name.strip_suffix(".def")
                    .map(str::to_string)
                    .unwrap_or(name)
            })
            .unwrap_or_default(),
        (None, Some(_)) => String::new(),
        (None, None) => {
            return Err(CinteropError(
                "cinterop needs `-pkg` when no `-def` file names the package".to_string(),
            ))
        }
    };
    let mut def = def;
    if let Some(package) = &options.package {
        def.set_package(package);
    }

    let mut linker_words = def
        .list("linkerOpts", "linux", konan_target)
        .map_err(|error| CinteropError(format!("linkerOpts: {error}")))?;
    linker_words.extend(options.linker_options.iter().cloned());
    let mut imports = link_facts::capture(&LinkerOptions::parse(&linker_words)?, options.target)?;
    imports.extend(c_library);

    let mut writer = interop_library(InteropRequest {
        def: &def,
        unique_name: &unique_name,
        default_package: &default_package,
        target: options.target,
        system_dirs: vec![IncludeDir::Disk(sysroot.join("usr/include"))],
        sysroot: Some(sysroot),
        stamp: KlibStamp::new(
            options.release,
            LanguageVersion::default_for(options.release),
        ),
        extra_headers: options.headers.clone(),
        extra_compiler_options: options.compiler_options.clone(),
        fixes: options.fixes,
        dependencies: dependencies(
            &def.list("depends", "linux", konan_target)
                .map_err(|error| CinteropError(format!("depends: {error}")))?,
            &options.libraries,
        )?,
        experimental_annotation: !options.disable_experimental_annotation,
        def_code: if options.skip_def_code {
            DefCode::Skip
        } else {
            DefCode::Compile(super::library::c_compiler())
        },
    })?;
    if let Some(path) = &options.stock_only_signatures {
        writer.add_file(
            krusty::klib::STOCK_ONLY_SIGNATURES_ENTRY,
            stock_only_signatures(path)?,
        );
    }
    if !imports.is_empty() {
        writer.add_file(
            &link_facts::entry(konan_target),
            link_facts::encode(&imports)?,
        );
    }

    let written = |error: std::io::Error, path: &Path| {
        CinteropError(format!("cannot write {}: {error}", path.display()))
    };
    if options.no_pack {
        let root = options.output.clone();
        if root.exists() {
            std::fs::remove_dir_all(&root).map_err(|error| written(error, &root))?;
        }
        writer
            .write_directory(&root)
            .map_err(|error| written(error, &root))?;
        Ok(root)
    } else {
        let path = if options.output.extension().is_some_and(|ext| ext == "klib") {
            options.output.clone()
        } else {
            let mut name = options.output.clone().into_os_string();
            name.push(".klib");
            PathBuf::from(name)
        };
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent).map_err(|error| written(error, parent))?;
        }
        writer
            .write_archive(&path)
            .map_err(|error| written(error, &path))?;
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Arch, Os};

    /// A library built from a header found only below a fake sysroot: the headers are read from
    /// there, and the manifest names them relative to it, as Kotlin/Native's does.
    #[test]
    fn headers_are_read_below_the_sysroot_and_named_relative_to_it() {
        let root = std::env::temp_dir().join(format!("cinterop-sysroot-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let sysroot = root.join("sysroot");
        std::fs::create_dir_all(sysroot.join("usr/include")).expect("fake sysroot");
        std::fs::write(
            sysroot.join("usr/include/fake.h"),
            "int fake_answer(void);\n",
        )
        .expect("fake header");
        let def = root.join("fake.def");
        std::fs::write(&def, "headers = fake.h\npackage = fake\n").expect("def file");

        let mut options = CinteropOptions::new(
            root.join("out"),
            NativeTarget::new(Arch::X86_64, Os::Linux),
            KotlinVersion::V2_4_21,
        );
        options.def = Some(def);
        options.no_pack = true;
        let written =
            build_below_sysroot(&options, sysroot, Vec::new()).expect("builds the library");
        let manifest =
            std::fs::read_to_string(written.join("default/manifest")).expect("the manifest");
        assert!(
            manifest
                .lines()
                .any(|line| line == "includedHeaders=usr/include/fake.h builtins"),
            "{manifest}"
        );
    }
}
