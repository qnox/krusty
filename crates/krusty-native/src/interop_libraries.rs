//! The C libraries a Native program imports from, as its interop KLIBs name them.
//!
//! An interop KLIB (`interop=true`) carries the link facts of the C libraries its `.def` file
//! links (`cinterop::link_facts`), captured when it was made. A program built against it links
//! with those facts as its [`ImportLibrary`] list; the C library file itself is never read again.
//! [`NativeKlibInputs`] freezes them beside the declarations from the same open, so program linking
//! cannot reopen a selected KLIB path as a different generation. A KLIB that is not an interop
//! library links no C library.

use super::cinterop::link_facts;
use super::linker::{runtime_weak_symbols, ImportLibrary, ProgramLinkError};
use super::platform_libraries::{self, PlatformLibraries, PlatformLibraryMismatch};
use crate::interop_stubs::BitcodeStubs;
use crate::NativeTarget;
use krusty::klib_libraries::{
    KlibLibraries, KlibLibrariesOpenError, KlibLibraryInput, KlibSignatureLink, OpenedKlibLibraries,
};
use std::path::{Path, PathBuf};

/// The complete Native view of one selected set of KLIB inputs.
///
/// Declarations, bodies, and C-library imports all come from the same opened archives. Splitting
/// this value transfers those two views to the frontend and linker without leaving a path that can
/// be reopened as a different archive generation.
pub struct NativeKlibInputs {
    libraries: KlibLibraries,
    imports: Vec<ImportLibrary>,
    /// Each opened archive's path and its manifest's `unique_name`, read from the same snapshot.
    modules: Vec<(PathBuf, String)>,
    stubs: BitcodeStubs,
    /// The relocatable objects of every interop library's `included/` static libraries.
    included: Vec<Vec<u8>>,
}

/// How a program compiled under `profile` links a signature several of its libraries declare: as
/// kotlinc-native does, to the last library declaring it
/// ([`krusty::kotlin_version::Quirk::LinkBindsASignatureToTheLastLibraryDeclaringIt`]), to the
/// first library declaring it unless the function is inline
/// ([`krusty::kotlin_version::Quirk::NativeLinkBindsANonInlineSignatureToTheFirstLibraryDeclaringIt`]),
/// or to the declaration each call was bound to.
pub fn signature_link(
    profile: krusty::kotlin_version::ReferenceProfile,
) -> krusty::klib_libraries::KlibSignatureLink {
    if profile.has(krusty::kotlin_version::Quirk::LinkBindsASignatureToTheLastLibraryDeclaringIt) {
        krusty::klib_libraries::KlibSignatureLink::LastLibrary
    } else if profile.has(
        krusty::kotlin_version::Quirk::NativeLinkBindsANonInlineSignatureToTheFirstLibraryDeclaringIt,
    ) {
        krusty::klib_libraries::KlibSignatureLink::FirstLibraryExceptInline
    } else {
        krusty::klib_libraries::KlibSignatureLink::DeclaringModule
    }
}

impl NativeKlibInputs {
    /// Open `inputs` once for `target`, for a program that links a signature several of them
    /// serialize as `link` says, refusing malformed declarations or Native link facts.
    pub fn open(
        inputs: &[KlibLibraryInput],
        target: NativeTarget,
        link: KlibSignatureLink,
    ) -> Result<Self, NativeKlibInputsOpenError> {
        Self::assemble(inputs, target, link, None, |_| Ok(()))
    }

    /// Open `inputs`, let `verify` refuse the frozen archives, and only then publish them.
    fn assemble(
        inputs: &[KlibLibraryInput],
        target: NativeTarget,
        link: KlibSignatureLink,
        platform: Option<&PlatformLibraries>,
        verify: impl FnOnce(&OpenedKlibLibraries<'_>) -> Result<(), NativeKlibInputsOpenError>,
    ) -> Result<Self, NativeKlibInputsOpenError> {
        // The platform libraries the inputs depend on are read from the same opened archives the
        // published declarations come from: a library added is opened and its own `depends`
        // read before the set is published, so the closure always matches what is assembled.
        let mut selected = inputs.to_vec();
        loop {
            let opened = OpenedKlibLibraries::open_native(&selected)
                .map_err(|error| NativeKlibInputsOpenError::Klib(Box::new(error)))?;
            let missing = match platform {
                Some(platform) => missing_distribution_libraries(&opened, platform)
                    .map_err(|error| NativeKlibInputsOpenError::Klib(Box::new(error)))?,
                None => Vec::new(),
            };
            if missing.is_empty() {
                return Self::publish(opened, target, link, verify);
            }
            drop(opened);
            selected.extend(missing);
        }
    }

    fn publish(
        opened: OpenedKlibLibraries<'_>,
        target: NativeTarget,
        link: KlibSignatureLink,
        verify: impl FnOnce(&OpenedKlibLibraries<'_>) -> Result<(), NativeKlibInputsOpenError>,
    ) -> Result<Self, NativeKlibInputsOpenError> {
        verify(&opened)?;
        let imports = interop_link_libraries(&opened, target)
            .map_err(|error| NativeKlibInputsOpenError::Link(Box::new(error)))?;
        let stubs = interop_bitcode(&opened, target)
            .map_err(|error| NativeKlibInputsOpenError::Link(Box::new(error)))?;
        let included = included_objects(&opened, target)
            .map_err(|error| NativeKlibInputsOpenError::Link(Box::new(error)))?;
        let modules = opened
            .input_modules()
            .map(|(path, module)| (path.to_path_buf(), module.to_owned()))
            .collect();
        let libraries = opened
            .linking_signatures(link)
            .into_libraries()
            .map_err(|error| NativeKlibInputsOpenError::Klib(Box::new(error)))?
            .with_runtime_exports(
                runtime_weak_symbols(target)
                    .map_err(|error| NativeKlibInputsOpenError::Link(Box::new(error)))?,
            );
        Ok(Self {
            libraries,
            imports,
            modules,
            stubs,
            included,
        })
    }

    /// Open `inputs` as [`open`](Self::open) does, reading every interop library whose module
    /// `platform` has krusty's own library for from that library instead, in the same role.
    ///
    /// The selected input's manifest and the frozen manifest of the library read in its place
    /// must agree on every identity field, or the open is refused naming the first that differs.
    /// [`module_name`](Self::module_name) still answers for the selected path.
    pub fn open_with_platform(
        inputs: &[KlibLibraryInput],
        target: NativeTarget,
        link: KlibSignatureLink,
        platform: &PlatformLibraries,
    ) -> Result<Self, NativeKlibInputsOpenError> {
        if platform.is_empty() {
            return Self::open(inputs, target, link);
        }
        let klib_error = |error| NativeKlibInputsOpenError::Klib(Box::new(error));
        let mut stock = Vec::new();
        let substituted = inputs
            .iter()
            .map(|input| {
                let manifest = input
                    .manifest()
                    .map_err(|error| klib_error(KlibLibrariesOpenError::Archive(error)))?;
                let replacement = manifest
                    .unique_name()
                    .filter(|_| manifest.get("interop") == Some("true"))
                    .and_then(|module| platform.replacement(module));
                Ok(match replacement {
                    Some(replacement) => {
                        stock.push((input.path().to_path_buf(), manifest));
                        input.substituted(replacement.to_path_buf())
                    }
                    None => input.clone(),
                })
            })
            .collect::<Result<Vec<_>, NativeKlibInputsOpenError>>()?;
        let mut opened = Self::assemble(&substituted, target, link, Some(platform), |opened| {
            for (stock_path, stock_manifest) in &stock {
                let module = stock_manifest.unique_name().unwrap_or_default();
                let replacement = platform
                    .replacement(module)
                    .expect("a substituted module has a replacement");
                let frozen = opened
                    .archives()
                    .find(|(path, _)| *path == replacement)
                    .map(|(_, archive)| archive.manifest())
                    .expect("the substituted library was opened")
                    .map_err(|error| klib_error(KlibLibrariesOpenError::Archive(error)))?;
                if let Some(mismatch) = platform_libraries::mismatch(
                    module,
                    (stock_path, stock_manifest),
                    (replacement, &frozen),
                ) {
                    return Err(NativeKlibInputsOpenError::Platform(Box::new(mismatch)));
                }
            }
            Ok(())
        })?;
        for ((path, _), input) in opened.modules.iter_mut().zip(inputs) {
            *path = input.path().to_path_buf();
        }
        Ok(opened)
    }

    /// The module name (manifest `unique_name`) of the library opened from `path`, read from the
    /// same archive generation the declarations came from.
    pub fn module_name(&self, path: &Path) -> Option<&str> {
        let identity = std::fs::canonicalize(path).ok();
        self.modules
            .iter()
            .find(|(opened, _)| {
                opened == path
                    || identity.as_ref().is_some_and(|identity| {
                        std::fs::canonicalize(opened).ok().as_ref() == Some(identity)
                    })
            })
            .map(|(_, name)| name.as_str())
    }

    /// Transfer the common semantic provider and frozen Native linker inputs together.
    pub fn into_parts(self) -> (KlibLibraries, Vec<ImportLibrary>) {
        (self.libraries, self.imports)
    }

    /// The C helpers the interop libraries carry as bitcode, for the link of a program built
    /// against them.
    pub fn bitcode_stubs(&self) -> BitcodeStubs {
        self.stubs.clone()
    }

    /// The objects of the static libraries the interop libraries carry (`included/*.a`), which a
    /// program built against them links whole.
    pub fn included_objects(&self) -> &[Vec<u8>] {
        &self.included
    }

    /// The common semantic provider decoded from this input snapshot.
    pub fn libraries(&self) -> &KlibLibraries {
        &self.libraries
    }

    /// The frozen libraries the Native link imports from.
    pub fn imports(&self) -> &[ImportLibrary] {
        &self.imports
    }
}

/// The platform libraries the opened archives depend on without selecting them, as kotlinc-native
/// resolves a manifest's `depends` against the distribution's platform libraries: krusty's build
/// of each one, one dependency level at a time.
fn missing_distribution_libraries(
    opened: &OpenedKlibLibraries<'_>,
    platform: &PlatformLibraries,
) -> Result<Vec<KlibLibraryInput>, KlibLibrariesOpenError> {
    let mut present = std::collections::HashSet::new();
    let mut wanted = Vec::new();
    for (_, archive) in opened.archives() {
        let manifest = archive
            .manifest()
            .map_err(KlibLibrariesOpenError::Archive)?;
        present.extend(manifest.unique_name().map(str::to_owned));
        wanted.extend(manifest.depends().into_iter().map(str::to_owned));
    }
    let mut missing = Vec::new();
    for module in wanted {
        if present.contains(&module) {
            continue;
        }
        if let Some(library) = platform.replacement(&module) {
            present.insert(module);
            missing.push(KlibLibraryInput::dependency(library.to_path_buf()));
        }
    }
    Ok(missing)
}

/// Why a selected Native KLIB input set could not be assembled.
#[derive(Debug)]
pub enum NativeKlibInputsOpenError {
    /// The KLIB containers or their semantic channels are invalid.
    Klib(Box<KlibLibrariesOpenError>),
    /// A Native interop library's target or captured link facts are invalid.
    Link(Box<ProgramLinkError>),
    /// krusty's platform library is not the same library as the stock one it would stand in for.
    Platform(Box<PlatformLibraryMismatch>),
}

impl std::fmt::Display for NativeKlibInputsOpenError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Klib(error) => error.fmt(formatter),
            Self::Link(error) => error.fmt(formatter),
            Self::Platform(mismatch) => mismatch.fmt(formatter),
        }
    }
}

impl std::error::Error for NativeKlibInputsOpenError {}

/// Read C-library facts from the same selected archives that own semantic publication.
fn interop_link_libraries(
    opened: &OpenedKlibLibraries<'_>,
    target: NativeTarget,
) -> Result<Vec<ImportLibrary>, ProgramLinkError> {
    let mut libraries = Vec::new();
    for (path, archive) in opened.archives() {
        let what = path.display().to_string();
        let unreadable =
            |error: krusty::klib::KlibError| ProgramLinkError::InvalidLibrary(error.to_string());
        let manifest = archive.manifest().map_err(unreadable)?;
        if manifest.get("interop") != Some("true") {
            continue;
        }
        let Some(konan_target) = target.konan_name() else {
            return Err(ProgramLinkError::InvalidLibrary(format!(
                "the interop library {what} cannot be linked for {target}, which Kotlin/Native \
                 has no interop libraries for"
            )));
        };
        if !manifest.targets().contains(&konan_target) {
            return Err(ProgramLinkError::InvalidLibrary(format!(
                "the interop library {what} was made for {}, not {konan_target}",
                manifest.targets().join(", ")
            )));
        }
        let entry = link_facts::entry(konan_target);
        if archive.entries().binary_search(&entry).is_err() {
            continue;
        }
        let facts = archive.read(&entry).map_err(unreadable)?;
        libraries.extend(link_facts::decode(&facts, &what)?);
    }
    Ok(libraries)
}

/// The `cstubs.bc` of every interop library made for `target`: the code behind its stub-mode
/// declarations. A library without one links none.
fn interop_bitcode(
    opened: &OpenedKlibLibraries<'_>,
    target: NativeTarget,
) -> Result<BitcodeStubs, ProgramLinkError> {
    let mut modules = Vec::new();
    if let Some(konan_target) = target.konan_name() {
        let entry = format!("default/targets/{konan_target}/native/cstubs.bc");
        for (path, archive) in opened.archives() {
            let unreadable = |error: krusty::klib::KlibError| {
                ProgramLinkError::InvalidLibrary(error.to_string())
            };
            let manifest = archive.manifest().map_err(unreadable)?;
            if manifest.get("interop") != Some("true")
                || archive.entries().binary_search(&entry).is_err()
            {
                continue;
            }
            modules.push((
                path.display().to_string(),
                archive.read(&entry).map_err(unreadable)?,
            ));
        }
    }
    Ok(BitcodeStubs::new(target, modules))
}

/// The relocatable objects of every `included/*.a` of the interop libraries made for `target`.
fn included_objects(
    opened: &OpenedKlibLibraries<'_>,
    target: NativeTarget,
) -> Result<Vec<Vec<u8>>, ProgramLinkError> {
    let mut objects = Vec::new();
    let Some(konan_target) = target.konan_name() else {
        return Ok(objects);
    };
    let prefix = format!("default/targets/{konan_target}/included/");
    for (path, archive) in opened.archives() {
        let unreadable =
            |error: krusty::klib::KlibError| ProgramLinkError::InvalidLibrary(error.to_string());
        let manifest = archive.manifest().map_err(unreadable)?;
        if manifest.get("interop") != Some("true") {
            continue;
        }
        for entry in archive.entries() {
            if !entry.starts_with(&prefix) || !entry.ends_with(".a") {
                continue;
            }
            let bytes = archive.read(entry).map_err(unreadable)?;
            let members = static_library_objects(&bytes).map_err(|detail| {
                ProgramLinkError::InvalidLibrary(format!("{} {entry}: {detail}", path.display()))
            })?;
            objects.extend(members);
        }
    }
    Ok(objects)
}

/// The members of a GNU `ar` archive that are relocatable objects, in order. The symbol table and
/// the long-name table are skipped.
fn static_library_objects(bytes: &[u8]) -> Result<Vec<Vec<u8>>, String> {
    let body = bytes
        .strip_prefix(b"!<arch>\n")
        .ok_or("is not an ar archive")?;
    let mut objects = Vec::new();
    let mut at = 0;
    while at + 60 <= body.len() {
        let header = &body[at..at + 60];
        let name = String::from_utf8_lossy(&header[..16]).trim().to_string();
        let size: usize = String::from_utf8_lossy(&header[48..58])
            .trim()
            .parse()
            .map_err(|_| "has a member with an unreadable size".to_string())?;
        let start = at + 60;
        let data = body
            .get(start..start + size)
            .ok_or("has a member that ends past the archive")?;
        if name != "/" && name != "//" && data.starts_with(b"\x7fELF") {
            objects.push(data.to_vec());
        }
        at = start + size + size % 2;
    }
    Ok(objects)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linker::{Export, ExportKind};
    use crate::{Arch, Os};
    use krusty::klib::write::KlibWriter;
    use krusty::klib_libraries::KlibStdlibSemantics;
    use std::path::PathBuf;

    const LINUX_X64: NativeTarget = NativeTarget {
        arch: Arch::X86_64,
        os: Os::Linux,
    };

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "krusty-interop-libraries-{name}-{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("create the scratch directory");
            Self(path)
        }

        /// A metadata-only KLIB named `name` with the manifest `properties` and the `facts`
        /// entry for linux_x64.
        fn klib(&self, name: &str, properties: &[(&str, &str)], facts: Option<&[u8]>) -> PathBuf {
            self.klib_file(name, name, properties, facts)
        }

        /// [`klib`](Self::klib), written to the file `file.klib`.
        fn klib_file(
            &self,
            file: &str,
            name: &str,
            properties: &[(&str, &str)],
            facts: Option<&[u8]>,
        ) -> PathBuf {
            let mut writer = KlibWriter::native_test_fixture(name);
            for (key, value) in properties {
                writer.set_property(key, value);
            }
            if let Some(facts) = facts {
                writer.add_file(&link_facts::entry("linux_x64"), facts.to_vec());
            }
            let path = self.0.join(format!("{file}.klib"));
            writer.write_archive(&path).expect("write the KLIB");
            path
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn interop(target: &'static str) -> [(&'static str, &'static str); 2] {
        [("interop", "true"), ("native_targets", target)]
    }

    fn open_dependencies(
        paths: Vec<PathBuf>,
        target: NativeTarget,
    ) -> Result<NativeKlibInputs, NativeKlibInputsOpenError> {
        let inputs = paths
            .into_iter()
            .map(KlibLibraryInput::dependency)
            .collect::<Vec<_>>();
        NativeKlibInputs::open(&inputs, target, KlibSignatureLink::default())
    }

    #[test]
    fn a_library_is_found_by_any_spelling_of_its_path() {
        let scratch = Scratch::new("spelling");
        let library = scratch.klib("spelled", &[("native_targets", "linux_x64")], None);
        let inputs = open_dependencies(vec![library.clone()], LINUX_X64).expect("assembled");
        let indirect = library
            .parent()
            .expect("a parent directory")
            .join("..")
            .join(
                library
                    .parent()
                    .and_then(Path::file_name)
                    .expect("a directory name"),
            )
            .join("spelled.klib");
        assert_ne!(indirect, library);
        assert_eq!(inputs.module_name(&library), Some("spelled"));
        assert_eq!(inputs.module_name(&indirect), Some("spelled"));
        assert_eq!(inputs.module_name(&scratch.0.join("other.klib")), None);
    }

    #[test]
    fn interop_klibs_contribute_their_facts_in_order_and_others_none() {
        let scratch = Scratch::new("order");
        let plain = scratch.klib(
            "plain",
            &[("native_targets", "linux_x64")],
            Some(b"library libignored.so\n"),
        );
        let first = scratch.klib(
            "first",
            &interop("linux_x64"),
            Some(b"library libfirst.so.1\nfunction first_call\n"),
        );
        let headers_only = scratch.klib("headers", &interop("linux_x64"), None);
        let second = scratch.klib(
            "second",
            &interop("linux_x64 linux_arm64"),
            Some(b"library libsecond.so\nfunction second_call V_2\n"),
        );
        let library = |soname: &str, name: &str, version: Option<&str>| {
            ImportLibrary::new(
                soname.to_string(),
                [(
                    name.to_string(),
                    Export {
                        kind: ExportKind::Function,
                        version: version.map(str::to_string),
                    },
                )],
            )
            .expect("a valid library")
        };
        let inputs = open_dependencies(vec![plain, first, headers_only, second], LINUX_X64)
            .expect("the inputs are assembled");
        assert_eq!(
            inputs.imports(),
            vec![
                library("libfirst.so.1", "first_call", None),
                library("libsecond.so", "second_call", Some("V_2")),
            ]
            .as_slice()
        );
    }

    #[test]
    fn an_interop_klib_for_another_target_or_with_malformed_facts_is_refused() {
        let scratch = Scratch::new("refused");
        let arm = scratch.klib("arm", &interop("linux_arm64"), Some(b"library libarm.so\n"));
        assert_eq!(
            open_dependencies(vec![arm.clone()], LINUX_X64)
                .err()
                .expect("the wrong target is refused")
                .to_string(),
            ProgramLinkError::InvalidLibrary(format!(
                "the interop library {} was made for linux_arm64, not linux_x64",
                arm.display()
            ))
            .to_string()
        );
        let malformed = scratch.klib(
            "malformed",
            &interop("linux_x64"),
            Some(b"library libm.so\nsymbol sqrt\n"),
        );
        assert_eq!(
            open_dependencies(vec![malformed.clone()], LINUX_X64)
                .err()
                .expect("malformed facts are refused")
                .to_string(),
            ProgramLinkError::InvalidLibrary(format!(
                "the link facts of {} have a malformed line 2: \"symbol sqrt\"",
                malformed.display()
            ))
            .to_string()
        );
        let riscv = NativeTarget {
            arch: Arch::Riscv64,
            os: Os::Linux,
        };
        assert_eq!(
            open_dependencies(vec![malformed.clone()], riscv)
                .err()
                .expect("a target without interop is refused")
                .to_string(),
            ProgramLinkError::InvalidLibrary(format!(
                "the interop library {} cannot be linked for {riscv}, which Kotlin/Native has no \
                 interop libraries for",
                malformed.display()
            ))
            .to_string()
        );
    }

    #[test]
    fn replacing_an_unpacked_klib_cannot_mismatch_semantics_and_link_facts() {
        let scratch = Scratch::new("replacement");
        let directory = scratch.0.join("selected");
        let mut first_writer = KlibWriter::native_test_fixture("selected");
        for (key, value) in interop("linux_x64") {
            first_writer.set_property(key, value);
        }
        first_writer.add_file(
            &link_facts::entry("linux_x64"),
            b"library libfirst.so\nfunction selected_first\n".to_vec(),
        );
        first_writer
            .write_directory(&directory)
            .expect("write the first unpacked generation");

        let first_inputs = [KlibLibraryInput::platform_stdlib(
            directory.clone(),
            KlibStdlibSemantics::Native,
        )];
        let first = NativeKlibInputs::open(&first_inputs, LINUX_X64, KlibSignatureLink::default())
            .expect("assemble the first selected generation");
        let first_snapshot = first
            .libraries()
            .dependency_body_snapshot()
            .expect("the platform input owns a snapshot")
            .clone();

        std::fs::remove_dir_all(&directory).expect("remove the first unpacked generation");
        let mut second_writer = KlibWriter::native_test_fixture("selected");
        for (key, value) in interop("linux_x64") {
            second_writer.set_property(key, value);
        }
        second_writer.add_file(
            &link_facts::entry("linux_x64"),
            b"library libsecond.so\nfunction selected_second\n".to_vec(),
        );
        second_writer
            .write_directory(&directory)
            .expect("replace the unpacked generation at the selected path");

        assert_eq!(first.imports()[0].soname(), "libfirst.so");
        assert!(first.imports()[0].export("selected_first").is_some());
        assert!(first.imports()[0].export("selected_second").is_none());

        let second_inputs = [KlibLibraryInput::platform_stdlib(
            directory,
            KlibStdlibSemantics::Native,
        )];
        let second =
            NativeKlibInputs::open(&second_inputs, LINUX_X64, KlibSignatureLink::default())
                .expect("assemble the replacement generation");
        assert_ne!(
            &first_snapshot,
            second
                .libraries()
                .dependency_body_snapshot()
                .expect("the replacement platform input owns a snapshot")
        );
        assert_eq!(second.imports()[0].soname(), "libsecond.so");
        assert!(second.imports()[0].export("selected_second").is_some());
        assert!(second.imports()[0].export("selected_first").is_none());
    }

    fn open_with_platform(
        paths: Vec<PathBuf>,
        replacement: PathBuf,
    ) -> Result<NativeKlibInputs, NativeKlibInputsOpenError> {
        let inputs = paths
            .into_iter()
            .map(KlibLibraryInput::dependency)
            .collect::<Vec<_>>();
        let platform = PlatformLibraries::from_paths([replacement]).expect("a platform library");
        NativeKlibInputs::open_with_platform(
            &inputs,
            LINUX_X64,
            KlibSignatureLink::default(),
            &platform,
        )
    }

    #[test]
    fn a_stock_platform_library_is_read_from_krustys_build_in_its_place() {
        let scratch = Scratch::new("platform");
        let stock = scratch.klib_file("stock", "platform.example", &interop("linux_x64"), None);
        let replacement = scratch.klib_file(
            "replacement",
            "platform.example",
            &interop("linux_x64"),
            Some(b"library libexample.so\nfunction example_call\n"),
        );
        let other = scratch.klib("other", &interop("linux_x64"), None);
        let inputs = open_with_platform(vec![stock.clone(), other.clone()], replacement)
            .expect("the replacement stands in for the stock library");
        assert_eq!(
            inputs.imports(),
            [ImportLibrary::new(
                "libexample.so".to_string(),
                [(
                    "example_call".to_string(),
                    Export {
                        kind: ExportKind::Function,
                        version: None,
                    },
                )],
            )
            .expect("a valid library")]
            .as_slice(),
            "the link facts are the replacement's"
        );
        assert_eq!(inputs.module_name(&stock), Some("platform.example"));
        assert_eq!(inputs.module_name(&other), Some("other"));
    }

    #[test]
    fn a_platform_library_only_replaces_an_interop_library() {
        let scratch = Scratch::new("platform-plain");
        let plain = scratch.klib_file(
            "plain",
            "platform.example",
            &[("native_targets", "linux_x64")],
            None,
        );
        let replacement = scratch.klib_file(
            "replacement",
            "platform.example",
            &interop("linux_x64"),
            Some(b"library libexample.so\nfunction example_call\n"),
        );
        let inputs =
            open_with_platform(vec![plain], replacement).expect("the plain library is read");
        assert_eq!(inputs.imports(), [].as_slice());
    }

    #[test]
    fn a_platform_library_whose_manifest_differs_is_refused_naming_the_field() {
        let scratch = Scratch::new("platform-mismatch");
        let stock = scratch.klib_file(
            "stock",
            "platform.example",
            &[
                ("interop", "true"),
                ("native_targets", "linux_x64"),
                ("linkerOpts", "-lexample"),
            ],
            None,
        );
        let replacement = scratch.klib_file(
            "replacement",
            "platform.example",
            &interop("linux_x64"),
            None,
        );
        let refusal = match open_with_platform(vec![stock.clone()], replacement.clone()) {
            Ok(_) => panic!("a replacement without the stock linkerOpts must be refused"),
            Err(refusal) => refusal.to_string(),
        };
        assert_eq!(
            refusal,
            format!(
                "krusty's platform library {} cannot stand in for Kotlin/Native's \
                 `platform.example` at {}: their manifests' `linkerOpts` differ (Kotlin/Native: \
                 `-lexample`, krusty: absent)",
                replacement.display(),
                stock.display()
            )
        );
    }

    #[test]
    fn a_platform_library_a_manifest_depends_on_is_read_from_krustys_build() {
        let scratch = Scratch::new("platform-depends");
        let consumer = scratch.klib(
            "consumer",
            &[
                ("native_targets", "linux_x64"),
                ("depends", "platform.example"),
            ],
            None,
        );
        let mut properties = interop("linux_x64").to_vec();
        properties.push(("depends", "platform.inner"));
        let outer = scratch.klib_file(
            "outer",
            "platform.example",
            &properties,
            Some(b"library libexample.so\nfunction example_call\n"),
        );
        let inner = scratch.klib_file(
            "inner",
            "platform.inner",
            &interop("linux_x64"),
            Some(b"library libinner.so\nfunction inner_call\n"),
        );
        let inputs = [KlibLibraryInput::dependency(consumer.clone())];
        let platform = PlatformLibraries::from_paths([outer, inner]).expect("platform libraries");
        let opened = NativeKlibInputs::open_with_platform(
            &inputs,
            LINUX_X64,
            KlibSignatureLink::default(),
            &platform,
        )
        .expect("the unselected platform libraries are resolved from the distribution");
        let mut sonames = opened
            .imports()
            .iter()
            .map(|library| library.soname().to_owned())
            .collect::<Vec<_>>();
        sonames.sort();
        assert_eq!(sonames, ["libexample.so", "libinner.so"]);
        assert_eq!(opened.module_name(&consumer), Some("consumer"));
    }

    #[test]
    fn a_dependency_no_platform_library_stands_for_is_left_unresolved() {
        let scratch = Scratch::new("platform-depends-absent");
        let consumer = scratch.klib(
            "consumer",
            &[("native_targets", "linux_x64"), ("depends", "unrelated")],
            None,
        );
        let replacement = scratch.klib_file(
            "replacement",
            "platform.example",
            &interop("linux_x64"),
            Some(b"library libexample.so\nfunction example_call\n"),
        );
        let inputs = open_with_platform(vec![consumer], replacement).expect("assembled");
        assert_eq!(inputs.imports(), [].as_slice());
    }
}
