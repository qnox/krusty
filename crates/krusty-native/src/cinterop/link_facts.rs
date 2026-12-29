//! What linking a program against an interop library's C libraries needs, captured when the
//! library is made and carried inside it.
//!
//! A `.def` file names its C libraries in `linkerOpts` (`-lz`). When the interop library is built,
//! each one is found and read once ([`capture`]): the name the loader finds it by and the functions
//! it exports at their default versions, which is all krusty's linker needs (`ImportLibrary`). The
//! facts are written into the library, beside its metadata, under
//! `default/targets/<target>/imports` ([`entry`]), so a program built against the library later
//! links with no C library on the build machine: the program's link reads them back ([`decode`])
//! and never the C library itself. See `docs/NATIVE.md`, "What a link needs from a library".
//!
//! Today the library files are read from the build machine's own library directories, so an
//! interop library is made where its C libraries are installed.

use std::path::{Path, PathBuf};

mod ld_script;

use super::library::CinteropError;
use crate::linker::{Export, ExportKind, ImportLibrary, ProgramLinkError};
use crate::{Arch, NativeTarget, Os};

/// The library-relative path of the captured facts for the Kotlin/Native target `konan_target`.
pub(crate) fn entry(konan_target: &str) -> String {
    format!("default/targets/{konan_target}/imports")
}

/// The `-l` and `-L` options of `linkerOpts`, in order.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct LinkerOptions {
    /// Each `-l` operand: a name (`z`, found as `libz.so`), or after `:` a file name.
    libraries: Vec<String>,
    /// Each `-L` directory, searched before the target's own library directories.
    search_dirs: Vec<PathBuf>,
}

impl LinkerOptions {
    /// Read linker options. Anything but `-l` and `-L` is refused: krusty's linker cannot honor a
    /// system linker's flag it does not implement.
    pub(crate) fn parse(words: &[String]) -> Result<Self, CinteropError> {
        let mut options = Self::default();
        let mut words = words.iter();
        while let Some(word) = words.next() {
            let mut operand = |flag: &str| match word.strip_prefix(flag) {
                Some("") => words.next().cloned().ok_or_else(|| {
                    CinteropError(format!("linker option `{flag}` needs an operand"))
                }),
                Some(rest) => Ok(rest.to_string()),
                None => unreachable!("the flag was matched"),
            };
            if word.starts_with("-l") {
                options.libraries.push(operand("-l")?);
            } else if word.starts_with("-L") {
                options.search_dirs.push(PathBuf::from(operand("-L")?));
            } else {
                return Err(CinteropError(format!(
                    "unsupported linker option `{word}`: krusty links C libraries named by `-l`, \
                     found in `-L` directories"
                )));
            }
        }
        Ok(options)
    }
}

/// Find and read each library `options` names, for `target`. A library of the target's C library
/// ([`NativeTarget::c_library_names`]) is not captured: a program gets it from the runtime, or, once
/// it links another C library, from the target's own C library facts. A `lib<name>.so` that is a
/// GNU ld script stands for the inputs it names ([`ld_script`]).
pub(crate) fn capture(
    options: &LinkerOptions,
    target: NativeTarget,
) -> Result<Vec<ImportLibrary>, CinteropError> {
    let search = Search {
        dirs: options
            .search_dirs
            .iter()
            .cloned()
            .chain(library_dirs(target.arch))
            .collect(),
        sysroot: Path::new("/"),
        target,
    };
    let mut shared_objects = Vec::new();
    for name in &options.libraries {
        search.library(name, &mut Vec::new(), &mut shared_objects)?;
    }
    shared_objects
        .iter()
        .map(|path| read(path, target.arch))
        .collect()
}

/// The facts of the target's own C library, read from the pinned `sysroot` the library's headers
/// are read from, or none for a target whose C library is not a shared object krusty reads.
///
/// Every interop library carries them, because every C function it declares is one of the
/// runtime's, one of a library it names, or one the target's C library provides, and only the link
/// can tell which. The link imports a name from them only when nothing else defines it, so a
/// program none of whose C calls reach the C library stays the static image it was. They are read
/// from the sysroot, whose glibc is the oldest the target supports, so every version a call binds
/// to exists on any newer C library at run time.
pub(crate) fn target_c_library(
    sysroot: &Path,
    target: NativeTarget,
) -> Result<Vec<ImportLibrary>, CinteropError> {
    if target.os != Os::Linux {
        return Ok(Vec::new());
    }
    let multiarch = format!("{}-linux-gnu", target.arch.triple_name());
    let directories = [
        PathBuf::from("lib"),
        PathBuf::from("lib64"),
        Path::new("lib").join(&multiarch),
        Path::new("usr/lib").join(&multiarch),
    ];
    // `libpthread` too: before glibc 2.34 it holds `pthread_create`, which the runtime starts its
    // threads with when the C library is loaded. `libdl` likewise holds `dlopen` and `dlsym`.
    // Later releases keep both as stubs of the same symbols, so a program built against these
    // loads on any newer C library.
    ["libc.so.6", "libpthread.so.0", "libdl.so.2"]
        .into_iter()
        .map(|name| {
            let Some(path) = directories
                .iter()
                .map(|directory| sysroot.join(directory).join(name))
                .find(|path| path.is_file())
            else {
                return Err(CinteropError(format!(
                    "cannot find the target's `{name}` below the sysroot {}",
                    sysroot.display()
                )));
            };
            read(&path, target.arch)
        })
        .collect()
}

/// Where the libraries a link names are found.
struct Search<'a> {
    /// The `-L` directories, then the target's own library directories.
    dirs: Vec<PathBuf>,
    /// The root an absolute path in an ld script is below.
    sysroot: &'a Path,
    target: NativeTarget,
}

impl Search<'_> {
    /// Append the shared objects `-l<name>` links to `found`. `scripts` are the ld scripts being
    /// read, outermost first.
    fn library(
        &self,
        name: &str,
        scripts: &mut Vec<PathBuf>,
        found: &mut Vec<PathBuf>,
    ) -> Result<(), CinteropError> {
        if self.target.c_library_names().contains(&name) {
            return Ok(());
        }
        let file = match name.strip_prefix(':') {
            Some(file) => file.to_string(),
            None => format!("lib{name}.so"),
        };
        let Some(path) = self.find(&file) else {
            return Err(CinteropError(format!(
                "cannot find `{file}` for `-l{name}` in {}",
                self.searched()
            )));
        };
        self.input(path, scripts, found)
    }

    fn find(&self, file: &str) -> Option<PathBuf> {
        self.dirs
            .iter()
            .map(|dir| dir.join(file))
            .find(|path| path.is_file())
    }

    fn searched(&self) -> String {
        self.dirs
            .iter()
            .map(|dir| dir.display().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Append the shared objects the file `path` links to `found`: itself, when it is one, or
    /// those of the inputs it names, when it is an ld script.
    fn input(
        &self,
        path: PathBuf,
        scripts: &mut Vec<PathBuf>,
        found: &mut Vec<PathBuf>,
    ) -> Result<(), CinteropError> {
        let what = path.display().to_string();
        let bytes = std::fs::read(&path)
            .map_err(|error| CinteropError(format!("cannot read {what}: {error}")))?;
        if bytes.starts_with(b"\x7fELF") {
            found.push(path);
            return Ok(());
        }
        if bytes.starts_with(b"!<arch>\n") {
            return Err(CinteropError(format!(
                "{what} is a static archive: krusty links a C library only as a shared object"
            )));
        }
        let Ok(text) = std::str::from_utf8(&bytes) else {
            return Err(CinteropError(format!(
                "{what} is neither an ELF shared object nor a GNU ld script"
            )));
        };
        if scripts.contains(&path) {
            return Err(CinteropError(format!(
                "the ld script {what} includes itself"
            )));
        }
        let inputs = ld_script::inputs(text)
            .map_err(|detail| CinteropError(format!("the ld script {what} {detail}")))?;
        scripts.push(path);
        for input in inputs {
            match input {
                ld_script::ScriptInput::Library(name) => self.library(&name, scripts, found)?,
                ld_script::ScriptInput::File(file) => {
                    let resolved = match file.strip_prefix('/') {
                        Some(relative) => self.sysroot.join(relative),
                        None => self.find(&file).ok_or_else(|| {
                            CinteropError(format!(
                                "cannot find `{file}`, which the ld script {what} names, in {}",
                                self.searched()
                            ))
                        })?,
                    };
                    self.input(resolved, scripts, found)?;
                }
            }
        }
        scripts.pop();
        Ok(())
    }
}

/// The directories a C library for `arch` is installed in: the Debian multiarch ones first, then
/// those of other distributions.
fn library_dirs(arch: Arch) -> Vec<PathBuf> {
    let multiarch = format!("{}-linux-gnu", arch.triple_name());
    ["/lib", "/usr/lib", "/usr/local/lib"]
        .iter()
        .map(|root| Path::new(root).join(&multiarch))
        .chain(
            ["/lib64", "/usr/lib64", "/lib", "/usr/lib", "/usr/local/lib"]
                .iter()
                .map(PathBuf::from),
        )
        .collect()
}

fn read(path: &Path, arch: Arch) -> Result<ImportLibrary, CinteropError> {
    let what = path.display().to_string();
    let bytes = std::fs::read(path)
        .map_err(|error| CinteropError(format!("cannot read {what}: {error}")))?;
    ImportLibrary::from_elf_shared_object(&what, &bytes, arch, None)
        .map_err(|error| CinteropError(error.to_string()))
}

/// The facts as the library carries them: per library, a `library <soname>` line, then one
/// `function <name> [<version>]` or `data <name> [<version>]` line per export, in name order.
/// Fields are separated by spaces, so a soname, export or version containing whitespace is
/// refused rather than written as facts [`decode`] would misread.
pub(crate) fn encode(libraries: &[ImportLibrary]) -> Result<Vec<u8>, CinteropError> {
    let field = |text: &str, what: &str, soname: &str| {
        if text.chars().any(char::is_whitespace) {
            Err(CinteropError(format!(
                "{soname}: the {what} {text:?} contains whitespace, which an interop library \
                 cannot record"
            )))
        } else {
            Ok(())
        }
    };
    let mut out = String::new();
    for library in libraries {
        let soname = library.soname();
        field(soname, "soname", soname)?;
        out.push_str(&format!("library {soname}\n"));
        for (name, export) in library.exports() {
            field(name, "export", soname)?;
            let kind = match export.kind {
                ExportKind::Function => "function",
                ExportKind::Data => "data",
            };
            out.push_str(&format!("{kind} {name}"));
            if let Some(version) = &export.version {
                field(version, "symbol version", soname)?;
                out.push_str(&format!(" {version}"));
            }
            out.push('\n');
        }
    }
    Ok(out.into_bytes())
}

/// Read the facts [`encode`] wrote. `what` names the library that carries them, in errors. A line
/// that is not one [`encode`] writes is refused, never skipped: the facts are all the link knows.
pub(crate) fn decode(bytes: &[u8], what: &str) -> Result<Vec<ImportLibrary>, ProgramLinkError> {
    let malformed = |detail: String| {
        ProgramLinkError::InvalidLibrary(format!("the link facts of {what} {detail}"))
    };
    let text = std::str::from_utf8(bytes).map_err(|_| malformed("are not UTF-8".to_string()))?;
    let mut libraries = Vec::new();
    let mut current: Option<(String, Vec<(String, Export)>)> = None;
    for (index, line) in text.lines().enumerate() {
        let line_number = index + 1;
        match line.split(' ').collect::<Vec<_>>().as_slice() {
            ["library", soname] => {
                if let Some((soname, exports)) = current.take() {
                    libraries.push(ImportLibrary::new(soname, exports)?);
                }
                current = Some((soname.to_string(), Vec::new()));
            }
            [kind @ ("function" | "data"), name, version @ ..] if version.len() <= 1 => {
                let Some((_, exports)) = current.as_mut() else {
                    return Err(malformed(format!(
                        "name an export before any library on line {line_number}"
                    )));
                };
                let kind = if *kind == "function" {
                    ExportKind::Function
                } else {
                    ExportKind::Data
                };
                exports.push((
                    name.to_string(),
                    Export {
                        kind,
                        version: version.first().map(|version| version.to_string()),
                    },
                ));
            }
            _ => {
                return Err(malformed(format!(
                    "have a malformed line {line_number}: {line:?}"
                )))
            }
        }
    }
    if let Some((soname, exports)) = current {
        libraries.push(ImportLibrary::new(soname, exports)?);
    }
    Ok(libraries)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Vec<String> {
        text.split(' ').map(str::to_string).collect()
    }

    #[test]
    fn linker_options_name_libraries_and_directories() {
        assert_eq!(
            LinkerOptions::parse(&words("-lz -L /opt/lib -lsqlite3 -L/usr/x -l :libm.so.6"))
                .expect("parses"),
            LinkerOptions {
                libraries: vec!["z".into(), "sqlite3".into(), ":libm.so.6".into()],
                search_dirs: vec!["/opt/lib".into(), "/usr/x".into()],
            }
        );
        assert_eq!(
            LinkerOptions::parse(&words("-lz -Wl,--as-needed")).expect_err("refused"),
            CinteropError(
                "unsupported linker option `-Wl,--as-needed`: krusty links C libraries named by \
                 `-l`, found in `-L` directories"
                    .to_string()
            )
        );
        assert_eq!(
            LinkerOptions::parse(&words("-L")).expect_err("refused"),
            CinteropError("linker option `-L` needs an operand".to_string())
        );
    }

    /// A directory of library files for one test, removed when it is dropped.
    struct Libraries(PathBuf);

    impl Libraries {
        fn new(test: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("krusty-link-facts-{}-{test}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("create the library directory");
            Self(path)
        }

        /// Write `contents` to the file `name`, creating its directories.
        fn file(&self, name: &str, contents: &[u8]) -> PathBuf {
            let path = self.0.join(name);
            std::fs::create_dir_all(path.parent().expect("a parent")).expect("create directories");
            std::fs::write(&path, contents).expect("write a library file");
            path
        }

        /// A shared object, as far as finding one goes: its ELF magic.
        fn shared_object(&self, name: &str) -> PathBuf {
            self.file(name, b"\x7fELF")
        }

        fn search<'a>(&self, sysroot: &'a Path) -> Search<'a> {
            Search {
                dirs: vec![self.0.join("lib")],
                sysroot,
                target: NativeTarget::new(Arch::X86_64, crate::Os::Linux),
            }
        }

        fn found(&self, sysroot: &Path, name: &str) -> Result<Vec<PathBuf>, CinteropError> {
            let mut found = Vec::new();
            self.search(sysroot)
                .library(name, &mut Vec::new(), &mut found)
                .map(|()| found)
        }
    }

    impl Drop for Libraries {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_target_c_library_posix_def_names_is_not_captured() {
        // Kotlin/Native's `platformDef/linux_x64/posix.def`, which names glibc's own libraries.
        let options = LinkerOptions::parse(&words("-lresolv -lm -lpthread -lutil -lcrypt -lrt"))
            .expect("parses");
        assert_eq!(
            capture(&options, NativeTarget::new(Arch::X86_64, crate::Os::Linux)),
            Ok(Vec::new())
        );
    }

    #[test]
    fn an_ld_script_links_the_shared_objects_it_names() {
        let libraries = Libraries::new("script");
        let foo = libraries.shared_object("lib/libfoo.so.1");
        let bar = libraries.shared_object("lib/libbar.so.2");
        let baz = libraries.shared_object("lib/libbaz.so");
        libraries.file(
            "lib/libfoo.so",
            format!(
                "/* GNU ld script */\nOUTPUT_FORMAT(elf64-x86-64)\n\
                 GROUP ( {} AS_NEEDED ( libbar.so.2 ) -lbaz -lc )\n",
                foo.display()
            )
            .as_bytes(),
        );
        assert_eq!(
            libraries.found(Path::new("/"), "foo"),
            Ok(vec![foo, bar, baz])
        );
        // A shared object found directly is itself.
        assert_eq!(
            libraries.found(Path::new("/"), ":libbar.so.2"),
            Ok(vec![libraries.0.join("lib/libbar.so.2")])
        );
    }

    #[test]
    fn an_absolute_path_in_an_ld_script_is_below_the_sysroot() {
        let libraries = Libraries::new("sysroot");
        let sysroot = libraries.0.join("sysroot");
        let shared = libraries.shared_object("sysroot/lib64/libq.so.1");
        libraries.file("lib/libq.so", b"GROUP ( /lib64/libq.so.1 )");
        assert_eq!(libraries.found(&sysroot, "q"), Ok(vec![shared]));
    }

    #[test]
    fn an_ld_script_naming_an_archive_or_itself_is_refused() {
        let libraries = Libraries::new("refused");
        libraries.shared_object("lib/libfoo.so.1");
        let archive = libraries.file("lib/libfoo_nonshared.a", b"!<arch>\n");
        libraries.file("lib/libfoo.so", b"GROUP ( libfoo.so.1 libfoo_nonshared.a )");
        assert_eq!(
            libraries.found(Path::new("/"), "foo"),
            Err(CinteropError(format!(
                "{} is a static archive: krusty links a C library only as a shared object",
                archive.display()
            )))
        );
        let looping = libraries.file("lib/libloop.so", b"INPUT ( -lloop )");
        assert_eq!(
            libraries.found(Path::new("/"), "loop"),
            Err(CinteropError(format!(
                "the ld script {} includes itself",
                looping.display()
            )))
        );
        libraries.file("lib/libmissing.so", b"INPUT ( libgone.so.1 )");
        assert_eq!(
            libraries.found(Path::new("/"), "missing"),
            Err(CinteropError(format!(
                "cannot find `libgone.so.1`, which the ld script {} names, in {}",
                libraries.0.join("lib/libmissing.so").display(),
                libraries.0.join("lib").display()
            )))
        );
        libraries.file("lib/libsearch.so", b"SEARCH_DIR(/opt) INPUT(libfoo.so.1)");
        assert_eq!(
            libraries.found(Path::new("/"), "search"),
            Err(CinteropError(format!(
                "the ld script {} uses the command `SEARCH_DIR`, which krusty does not implement",
                libraries.0.join("lib/libsearch.so").display()
            )))
        );
    }

    #[test]
    fn facts_round_trip_through_their_text_one_line_per_library_and_export() {
        let library = |soname: &str, exports: &[(&str, ExportKind, Option<&str>)]| {
            ImportLibrary::new(
                soname.to_string(),
                exports.iter().map(|(name, kind, version)| {
                    (
                        name.to_string(),
                        Export {
                            kind: *kind,
                            version: version.map(str::to_string),
                        },
                    )
                }),
            )
            .expect("a valid library")
        };
        let libraries = vec![
            library(
                "libz.so.1",
                &[
                    ("deflate", ExportKind::Function, Some("ZLIB_1.2.0")),
                    ("compressBound", ExportKind::Function, None),
                ],
            ),
            library(
                "libc.so.6",
                &[("environ", ExportKind::Data, Some("GLIBC_2.2.5"))],
            ),
        ];
        let text = encode(&libraries).expect("encodes");
        assert_eq!(
            String::from_utf8(text.clone()).expect("UTF-8"),
            "library libz.so.1\nfunction compressBound\nfunction deflate ZLIB_1.2.0\n\
             library libc.so.6\ndata environ GLIBC_2.2.5\n"
        );
        assert_eq!(decode(&text, "zlib.klib").expect("decodes"), libraries);
        assert_eq!(decode(b"", "zlib.klib").expect("decodes"), Vec::new());
    }

    #[test]
    fn facts_with_whitespace_are_refused_when_the_library_is_made() {
        let export = |version: Option<&str>| Export {
            kind: ExportKind::Function,
            version: version.map(str::to_string),
        };
        let refused = |soname: &str, name: &str, version: Option<&str>| {
            let library =
                ImportLibrary::new(soname.to_string(), [(name.to_string(), export(version))])
                    .expect("a valid library");
            encode(&[library]).expect_err("refused").0
        };
        assert_eq!(
            refused("libz so.1", "deflate", None),
            "libz so.1: the soname \"libz so.1\" contains whitespace, which an interop library \
             cannot record"
        );
        assert_eq!(
            refused("libz.so.1", "de flate", None),
            "libz.so.1: the export \"de flate\" contains whitespace, which an interop library \
             cannot record"
        );
        assert_eq!(
            refused("libz.so.1", "deflate", Some("ZLIB\t1")),
            "libz.so.1: the symbol version \"ZLIB\\t1\" contains whitespace, which an interop \
             library cannot record"
        );
    }

    #[test]
    fn malformed_facts_are_refused_with_their_line() {
        let refused = |text: &[u8]| match decode(text, "zlib.klib").expect_err("refused") {
            ProgramLinkError::InvalidLibrary(detail) => detail,
            other => panic!("refused as {other:?}"),
        };
        assert_eq!(
            refused(b"function deflate\n"),
            "the link facts of zlib.klib name an export before any library on line 1"
        );
        assert_eq!(
            refused(b"library libz.so.1\nsymbol deflate\n"),
            "the link facts of zlib.klib have a malformed line 2: \"symbol deflate\""
        );
        assert_eq!(
            refused(b"library libz.so.1\nfunction deflate ZLIB_1.2.0 extra\n"),
            "the link facts of zlib.klib have a malformed line 2: \
             \"function deflate ZLIB_1.2.0 extra\""
        );
        assert_eq!(
            refused(b"library libz.so.1\nfunction deflate\nfunction deflate\n"),
            "libz.so.1 exports `deflate` twice"
        );
        assert_eq!(
            refused(b"library \xff\n"),
            "the link facts of zlib.klib are not UTF-8"
        );
    }
}
