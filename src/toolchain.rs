//! Locating the Kotlin toolchain jars a faithful drop-in `kotlinc` compiles against: the
//! kotlin-stdlib family (stdlib + test + reflect + jdk8 + coroutines + annotations) and the JDK
//! `lib/modules` bootclasspath jimage. This is the SINGLE source of truth shared by the test harness
//! (`tests/common`) and the box-corpus `survey` binary, so both build the **same** `-classpath` the
//! conformance gate does — a survey run can't drift from the gate by reimplementing jar location.
//!
//! Jars are taken, in order of fidelity: the reference `kotlinc` dist `lib/` (the exact jars the
//! gate runs, located via the provisioned `target/cache` dist), then the local Gradle/Maven caches, then a download
//! from Maven Central (cached under `~/.cache/krusty-deps`). Each is optional — a missing jar just
//! (correctly) leaves the cases needing it blocked, never falsely blocks the rest.

use crate::conformance::directive;
use crate::jvm::classpath::Classpath;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use krusty_download as maven_download;

pub mod native_sysroot;

/// Locate the kotlin-stdlib jar from the dist or standard local caches, mirroring how a drop-in
/// `kotlinc` user supplies it via `-classpath`. Each source names the exact reference release's
/// artifact, and downloads are published atomically, so the jar is selected without reading it:
/// its declarations are authenticated by the compilation that loads them, package by package.
/// `None` if none is found.
pub fn stdlib_jar() -> Option<PathBuf> {
    // Prefer the dist's own stdlib — the exact jar the reference compiler uses.
    dist_jar("kotlin-stdlib.jar").or_else(|| {
        let version = reference_version();
        find_exact_dependency_jar("kotlin-stdlib", &version)
            .or_else(|| ensure_maven("org.jetbrains.kotlin", "kotlin-stdlib", &version))
    })
}

/// A `Classpath` containing the located stdlib jar and the JDK, as kotlinc compiles against them
/// without `-no-jdk`.
pub fn stdlib_and_jdk_classpath() -> Classpath {
    Classpath::new(stdlib_jar().into_iter().chain(jdk_modules()).collect())
}

/// A `Classpath` containing the located stdlib jar, or empty if none was found.
pub fn stdlib_classpath() -> Classpath {
    match stdlib_jar() {
        Some(j) => Classpath::new(vec![j]),
        None => Classpath::empty(),
    }
}

/// Locate the newest jar whose file name starts with `prefix` and ends with `.jar`, excluding
/// source/javadoc/other-target variants and any of `excludes` substrings.
pub fn find_jar(prefix: &str, excludes: &[&str]) -> Option<PathBuf> {
    let home = std::env::var("HOME").ok()?;
    let roots = [
        format!("{home}/.gradle"),
        format!("{home}/.m2/repository/org/jetbrains"),
    ];
    let mut found = Vec::new();
    for r in &roots {
        collect_named_jars(std::path::Path::new(r), prefix, excludes, &mut found, 0);
    }
    // Prefer the shortest name (the plain `<prefix><version>.jar`, not `-junit`/`-jvm`/…).
    found.sort_by_key(|p| {
        p.file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.len())
            .unwrap_or(usize::MAX)
    });
    found.into_iter().next()
}

fn collect_named_jars(
    dir: &std::path::Path,
    prefix: &str,
    excludes: &[&str],
    out: &mut Vec<PathBuf>,
    depth: usize,
) {
    if depth > 9 || out.len() > 8 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect_named_jars(&p, prefix, excludes, out, depth + 1);
        } else if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
            let bad = ["sources", "javadoc", "-js", "wasm", "common", "metadata"];
            if name.starts_with(prefix)
                && name.ends_with(".jar")
                && !bad.iter().any(|b| name.contains(b))
                && !excludes.iter().any(|b| name.contains(b))
            {
                out.push(p);
            }
        }
    }
}

fn nonempty_path(value: Option<OsString>) -> Option<PathBuf> {
    value.filter(|value| !value.is_empty()).map(PathBuf::from)
}

fn jdk_home_from(java_home: Option<OsString>, reference_home: Option<OsString>) -> Option<PathBuf> {
    // Shell parameter expansion treats an empty JAVA_HOME as unset. Keep the library locator on
    // exactly that contract so `run-tests.sh`, integration tests, and survey runs cannot select
    // different boot classpaths solely because the variable is exported with an empty value.
    nonempty_path(java_home).or_else(|| nonempty_path(reference_home))
}

/// The reference version whose provisioned toolchain this process uses: the one it reproduces.
fn reference_version() -> String {
    crate::kotlin_version::environment_release().to_string()
}

/// The `<version>.txt` outcome lists in one directory, as seen by the reference version this
/// process reproduces. A release with no list of its own reads the newest recorded list below it.
pub struct ReleaseList {
    /// The reference version's own list, which recording writes.
    pub own: PathBuf,
    /// The list the reference version reads: its own, or the one it inherits.
    pub read: PathBuf,
    /// The list it would inherit without one of its own.
    pub inherited: Option<PathBuf>,
}

pub fn release_list(directory: &Path) -> ReleaseList {
    let version = crate::kotlin_version::environment_release();
    let path_of = |release| directory.join(format!("{release}.txt"));
    let own = path_of(version);
    ReleaseList {
        read: crate::kotlin_version::recorded_file(version, path_of).unwrap_or_else(|| own.clone()),
        inherited: crate::kotlin_version::inherited_file(version, path_of),
        own,
    }
}

fn find_ancestor(start: &Path, mut matches: impl FnMut(&Path) -> bool) -> Option<PathBuf> {
    start
        .ancestors()
        .find(|path| matches(path))
        .map(Path::to_path_buf)
}

fn workspace_root_from(start: &Path) -> Option<PathBuf> {
    find_ancestor(start, |path| path.join("kotlin-versions").is_file())
}

/// The checkout a test binary runs in, found when it runs.
///
/// A test binary may be built on one machine and run on another, where the checkout lives at a
/// different path, so the path `env!("CARGO_MANIFEST_DIR")` froze into it names a directory that
/// does not exist there. The checkout is the nearest ancestor of the working directory (cargo runs
/// a test in its package directory, and the harness recipes run from the checkout root), else of
/// the executable, that holds `kotlin-versions`.
///
/// # Panics
///
/// If the binary runs outside a checkout, which no test can then read its fixtures from.
pub fn checkout_root() -> &'static str {
    static ROOT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ROOT.get_or_init(|| {
        let from_directory = std::env::current_dir()
            .ok()
            .and_then(|path| workspace_root_from(&path));
        let from_executable = || {
            std::env::current_exe()
                .ok()
                .and_then(|path| workspace_root_from(path.parent()?))
        };
        let root = from_directory.or_else(from_executable).unwrap_or_else(|| {
            panic!("a test runs inside a krusty checkout, found by its `kotlin-versions` file")
        });
        root.into_os_string()
            .into_string()
            .unwrap_or_else(|path| panic!("the checkout path is not UTF-8: {path:?}"))
    })
}

fn workspace_root() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|path| workspace_root_from(path.parent()?))
        .or_else(|| {
            std::env::current_dir()
                .ok()
                .and_then(|path| workspace_root_from(&path))
        })
}

fn provisioned_path(root: &Path, kind: &str, version: &str, suffix: &str) -> PathBuf {
    root.join("target")
        .join("cache")
        .join(kind)
        .join(version)
        .join(suffix)
}

fn toolchain_path(env: Option<OsString>, kind: &str, suffix: &str) -> Option<PathBuf> {
    nonempty_path(env).or_else(|| {
        Some(provisioned_path(
            &workspace_root()?,
            kind,
            &reference_version(),
            suffix,
        ))
    })
}

/// The files of a kotlinc distribution (relative to its root) that count as the distribution being
/// there: the all-in-one compiler jar, the standard library jar, and the build identity. A directory
/// holding less, such as one an interrupted extraction left, is not a distribution.
/// `scripts/provision-kotlinc.sh`, the only writer of the provisioned cache, publishes under the
/// same rule.
pub const KOTLINC_PAYLOAD: [&str; 3] = [
    "lib/kotlin-compiler.jar",
    "lib/kotlin-stdlib.jar",
    "build.txt",
];

/// Whether `root` (the directory holding `bin/` and `lib/`) holds the whole [`KOTLINC_PAYLOAD`].
pub fn kotlinc_distribution_complete(root: &Path) -> bool {
    KOTLINC_PAYLOAD.iter().all(|file| root.join(file).is_file())
}

/// The reference Kotlin/JVM compiler used by differential and conformance-oracle runs.
/// `KRUSTY_KOTLINC` overrides the provisioned distribution. A launcher whose distribution is
/// missing part of its payload is not available.
pub fn kotlinc_path() -> Option<PathBuf> {
    let path = toolchain_path(
        std::env::var_os("KRUSTY_KOTLINC"),
        "kotlinc",
        "kotlinc/bin/kotlinc",
    )?;
    (path.is_file() && kotlinc_distribution_complete(path.parent()?.parent()?)).then_some(path)
}

/// The reference stdlib KLIB a compilation for `target` is analyzed against. JS and wasm-js ship
/// in the kotlinc distribution, wasm-wasi is the exact-version Kotlin Maven KLIB, and Native's is
/// the Kotlin/Native distribution's. `None` for the JVM, whose stdlib is a jar, and for a target
/// library that is not provisioned.
pub fn kotlin_stdlib_klib(target: crate::compilation_target::CompilationTarget) -> Option<PathBuf> {
    use crate::compilation_target::CompilationTarget;
    if matches!(target, CompilationTarget::Jvm) {
        return None;
    }
    kotlin_stdlib_klib_or_reason(target).ok()
}

/// [`kotlin_stdlib_klib`] that says why the library is unavailable: the URL and status or deadline
/// of a failed wasm-wasi download, or the distribution the other targets read it from.
pub fn kotlin_stdlib_klib_or_reason(
    target: crate::compilation_target::CompilationTarget,
) -> Result<PathBuf, String> {
    kotlin_stdlib_klib_for_release(target, crate::kotlin_version::environment_release())
}

/// The exact stdlib for a compilation's release. Installed distribution overrides belong to the
/// environment release. A separate release uses its own provisioned Native distribution or KLIB
/// publication.
pub fn kotlin_stdlib_klib_for_release(
    target: crate::compilation_target::CompilationTarget,
    release: crate::kotlin_version::KotlinVersion,
) -> Result<PathBuf, String> {
    use crate::compilation_target::CompilationTarget;

    let use_environment = release == crate::kotlin_version::environment_release();
    let version = release.to_string();
    let artifact = match target {
        CompilationTarget::Jvm => return Err("the JVM stdlib is a jar, not a KLIB".to_string()),
        CompilationTarget::Js => "kotlin-stdlib-js",
        CompilationTarget::WasmJs => "kotlin-stdlib-wasm-js",
        CompilationTarget::WasmWasi => "kotlin-stdlib-wasm-wasi",
        CompilationTarget::Native => {
            return kotlin_native_stdlib_klib(&version, use_environment).ok_or_else(|| {
                format!("the Kotlin/Native {release} distribution is not provisioned")
            });
        }
    };
    if use_environment && target != CompilationTarget::WasmWasi {
        return dist_jar(&format!("{artifact}.klib"))
            .ok_or_else(|| format!("the kotlinc {release} distribution is not provisioned"));
    }
    fetch_repository_artifact(
        &maven_central(),
        "org.jetbrains.kotlin",
        artifact,
        &version,
        "klib",
    )
}

/// The Kotlin/Native distribution whose common stdlib KLIB serves a host. JetBrains ships no
/// distribution for linux-riscv64, but the common stdlib KLIB is host independent, so that host
/// reads it from the linux-x86_64 archive.
fn kotlin_native_distribution_host(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("linux", "x86_64" | "riscv64") => Some("linux-x86_64"),
        ("linux", "aarch64") => Some("linux-aarch64"),
        ("macos", "x86_64") => Some("macos-x86_64"),
        ("macos", "aarch64") => Some("macos-aarch64"),
        _ => None,
    }
}

/// The common stdlib KLIB of the reference Kotlin/Native distribution. `KRUSTY_KOTLIN_NATIVE`
/// names a distribution root; otherwise `just kotlin-native` provisions this host's distribution
/// under `target/cache/kotlin-native/<version>/`.
fn kotlin_native_stdlib_klib(version: &str, use_environment: bool) -> Option<PathBuf> {
    let root = kotlin_native_root(version, use_environment)?;
    let stdlib = root.join("klib/common/stdlib");
    stdlib.join("default/manifest").is_file().then_some(stdlib)
}

/// The root of the Kotlin/Native distribution of one release: `KRUSTY_KOTLIN_NATIVE` for the
/// environment release, else the one `just kotlin-native` provisions for this host.
fn kotlin_native_root(version: &str, use_environment: bool) -> Option<PathBuf> {
    let host = kotlin_native_distribution_host(std::env::consts::OS, std::env::consts::ARCH)?;
    let suffix = format!("kotlin-native-prebuilt-{host}-{version}");
    let configured = use_environment
        .then(|| nonempty_path(std::env::var_os("KRUSTY_KOTLIN_NATIVE")))
        .flatten();
    configured.or_else(|| {
        Some(provisioned_path(
            &workspace_root()?,
            "kotlin-native",
            version,
            &suffix,
        ))
    })
}

/// The Kotlin/Native distribution of the environment's release, when there is one: the lookup the
/// compiler makes, for tests that run kotlinc-native or read its stdlib. A test must not read
/// `KRUSTY_KOTLIN_NATIVE` itself, which misses a distribution `just kotlin-native` provisioned.
pub fn environment_kotlin_native_distribution() -> Option<PathBuf> {
    kotlin_native_distribution_for_release(crate::kotlin_version::environment_release()).ok()
}

/// Where `just platform-libraries` makes krusty's platform libraries in a checkout:
/// `target/cache/platform-libraries`, laid out as `<release>/<target>/<module>.klib`.
pub fn provisioned_platform_libraries() -> Option<PathBuf> {
    Some(
        workspace_root()?
            .join("target")
            .join("cache")
            .join("platform-libraries"),
    )
}

/// The Kotlin/Native distribution of `release`, whose `konan/konan.properties` names that
/// release's target toolchains. It is the one whose stdlib KLIB serves the release.
pub fn kotlin_native_distribution_for_release(
    release: crate::kotlin_version::KotlinVersion,
) -> Result<PathBuf, String> {
    let use_environment = release == crate::kotlin_version::environment_release();
    kotlin_native_root(&release.to_string(), use_environment)
        .filter(|root| root.join("konan/konan.properties").is_file())
        .ok_or_else(|| format!("the Kotlin/Native {release} distribution is not provisioned"))
}

/// The `lib/` dir of the reference kotlinc dist we differential-test against — its jars are the
/// exact ones the reference compiler ships. `KRUSTY_KOTLINC` overrides the provisioned dist.
pub fn kotlinc_lib_dir() -> Option<PathBuf> {
    let kc = kotlinc_path()?;
    let lib = kc.parent()?.parent()?.join("lib");
    lib.is_dir().then_some(lib)
}

/// A jar from the kotlinc dist `lib/` by exact (unversioned) file name, e.g. `kotlin-test.jar`. This
/// exact-name lookup is what makes the dist's UNVERSIONED core jars (`kotlin-stdlib.jar`,
/// `kotlin-test.jar`, `kotlin-reflect.jar`) reachable — a versioned-prefix walk would miss them.
pub fn dist_jar(name: &str) -> Option<PathBuf> {
    let p = kotlinc_lib_dir()?.join(name);
    p.is_file().then_some(p)
}

/// The script template's runtime jar for the compilation's selected release.
pub fn scripting_common_jar(release: crate::kotlin_version::KotlinVersion) -> Option<PathBuf> {
    let version = release.to_string();
    let artifact = "kotlin-scripting-common";
    let installed = kotlinc_lib_dir().and_then(|lib| {
        let build = std::fs::read_to_string(lib.parent()?.join("build.txt")).ok()?;
        (maven_version_from_build_number(&build)? == version).then_some(lib)
    });
    installed
        .and_then(|lib| {
            let jar = lib.join("kotlin-scripting-common.jar");
            jar.is_file().then_some(jar)
        })
        .or_else(|| {
            let jar = provisioned_path(
                &workspace_root()?,
                "kotlinc",
                &version,
                "kotlinc/lib/kotlin-scripting-common.jar",
            );
            jar.is_file().then_some(jar)
        })
        .or_else(|| find_exact_dependency_jar(artifact, &version))
        .or_else(|| ensure_maven("org.jetbrains.kotlin", artifact, &version))
}

/// Translate a distribution build identifier into its Maven artifact version. JetBrains appends
/// `-release-N` to the artifact version in `build.txt`; remove only that structured build marker.
/// Pre-release identity before it (`-RC`, `-Beta`, `-dev`, or `-SNAPSHOT`) is part of the artifact
/// version and must remain exact.
fn maven_version_from_build_number(build: &str) -> Option<&str> {
    let build = build.trim();
    if build.is_empty() {
        return None;
    }
    let Some((version, sequence)) = build.rsplit_once("-release-") else {
        return Some(build);
    };
    if !version.is_empty()
        && !sequence.is_empty()
        && sequence.bytes().all(|byte| byte.is_ascii_digit())
    {
        Some(version)
    } else {
        Some(build)
    }
}

/// The Kotlin version to pin Maven fallbacks to — from the dist `build.txt` (e.g.
/// `1.9.24-release-822` → `1.9.24`, but `2.4.20-RC2-release-17` → `2.4.20-RC2`) or a located
/// versioned stdlib jar, defaulting to the environment-selected reference release. Dependency provisioning
/// must not alias one configured compiler release to another.
pub fn kotlin_version() -> String {
    if let Some(lib) = kotlinc_lib_dir() {
        if let Ok(s) = std::fs::read_to_string(lib.parent().unwrap().join("build.txt")) {
            if let Some(version) = maven_version_from_build_number(&s) {
                return version.to_string();
            }
        }
    }
    stdlib_jar()
        .and_then(|p| p.file_name().and_then(|n| n.to_str()).map(String::from))
        .and_then(|n| {
            n.strip_prefix("kotlin-stdlib-")
                .and_then(|s| s.strip_suffix(".jar"))
                .map(String::from)
        })
        .unwrap_or_else(reference_version)
}

/// The provisioned Kotlin codegen/box corpus root. `KRUSTY_KOTLIN_BOX_DIR` overrides the
/// version-selected cache path.
pub fn box_corpus_dir() -> Option<PathBuf> {
    let p = toolchain_path(
        std::env::var_os("KRUSTY_KOTLIN_BOX_DIR"),
        "box-corpus",
        "compiler/testData/codegen/box",
    )?;
    p.is_dir().then_some(p)
}

/// The mock JDK `rt.jar` that JetBrains' codegen box tests compile against
/// (`KtTestUtil.findMockJdkRtJar`), taken from the same JetBrains checkout as the corpus at
/// `box_dir`. `just box-corpus` provisions both at the corpus tag. JetBrains moved the jar from
/// `compiler/testData/mockJDK` to `third-party/mockJDKs/mockJDK` (2.4.20); a checkout at one tag
/// holds exactly one of them. A missing or ambiguous jar is an error, never a reason to compile
/// against another JDK: the JDK surface changes member resolution.
pub fn box_mock_jdk_rt_jar(box_dir: &Path) -> Result<PathBuf, String> {
    const LAYOUTS: [&str; 2] = [
        "third-party/mockJDKs/mockJDK/jre/lib/rt.jar",
        "compiler/testData/mockJDK/jre/lib/rt.jar",
    ];
    let checkout = box_dir
        .ancestors()
        .nth(4)
        .filter(|_| box_dir.ends_with("compiler/testData/codegen/box"))
        .ok_or_else(|| {
            format!(
                "box corpus {} is not a JetBrains checkout's compiler/testData/codegen/box",
                box_dir.display()
            )
        })?;
    let present: Vec<PathBuf> = LAYOUTS
        .iter()
        .map(|layout| checkout.join(layout))
        .filter(|jar| jar.is_file())
        .collect();
    match present.as_slice() {
        [jar] => Ok(jar.clone()),
        [] => Err(format!(
            "mock JDK missing from the box corpus checkout {} (provision it with `just box-corpus \
             <version>`)",
            checkout.display()
        )),
        _ => Err(format!(
            "box corpus checkout {} holds more than one mock JDK layout",
            checkout.display()
        )),
    }
}

/// Locate a dependency jar, downloading it from **Maven Central** into a local cache if not already
/// present (so `// WITH_STDLIB` assertions etc. actually have their jars). Returns `None` only if the
/// download fails (offline) or the process's download budget is spent (see `maven_download`). Cached
/// under `~/.cache/krusty-deps` (overridable via `KRUSTY_DEPS_CACHE`).
pub fn ensure_maven(group: &str, artifact: &str, version: &str) -> Option<PathBuf> {
    ensure_maven_artifact(group, artifact, version, "jar")
}

/// A Maven Central artifact with an explicit extension, cached and atomically published like
/// [`ensure_maven`]. This is used for Kotlin/Native `.klib` dependencies as well as JVM jars.
pub fn ensure_maven_artifact(
    group: &str,
    artifact: &str,
    version: &str,
    extension: &str,
) -> Option<PathBuf> {
    ensure_repository_artifact(&maven_central(), group, artifact, version, extension)
}

/// The common (`commonMain` metadata) stdlib KLIB of the reference release, the library kotlinc's
/// own tests name `kotlin.common.stdlib.path`. Kotlin publishes it inside the exact-version
/// `kotlin-stdlib-<version>-all.jar`, the metadata variant of `kotlin-stdlib`, as the `commonMain/`
/// directory of an unpacked KLIB. That directory is repacked once, with the `commonMain/` prefix
/// dropped, as `kotlin-stdlib-<version>-common.klib` beside the downloaded jar, and published with
/// one rename so a concurrent reader never sees a partial library.
pub fn kotlin_stdlib_common_klib() -> Result<PathBuf, String> {
    let version = reference_version();
    let metadata = fetch_repository_file(
        &maven_central(),
        "org.jetbrains.kotlin",
        &MavenFile {
            artifact: "kotlin-stdlib",
            version: &version,
            classifier: Some("all"),
            extension: "jar",
        },
    )?;
    let klib = metadata.with_file_name(format!("kotlin-stdlib-{version}-common.klib"));
    if klib.is_file() {
        return Ok(klib);
    }
    let staging = maven_download_path(&klib);
    let repacked = repack_metadata_source_set(&metadata, "commonMain/", &staging);
    if let Err(error) = repacked {
        let _ = std::fs::remove_file(&staging);
        return Err(format!(
            "repack the commonMain KLIB of {}: {error}",
            metadata.display()
        ));
    }
    publish_maven_download(&staging, &klib).ok_or_else(|| format!("publish {}", klib.display()))
}

/// Copy the entries of one source set's directory in a Kotlin metadata jar into a packed KLIB at
/// `out`, without recompressing them.
fn repack_metadata_source_set(
    metadata: &Path,
    source_set: &str,
    out: &Path,
) -> zip::result::ZipResult<()> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(metadata)?)?;
    let mut writer = zip::ZipWriter::new(std::fs::File::create(out)?);
    let mut copied = 0usize;
    for index in 0..archive.len() {
        let entry = archive.by_index_raw(index)?;
        let Some(name) = entry
            .name()?
            .strip_prefix(source_set)
            .filter(|name| !name.is_empty())
            .map(str::to_string)
        else {
            continue;
        };
        writer.raw_copy_file_rename(entry, name)?;
        copied += 1;
    }
    if copied == 0 {
        return Err(zip::result::ZipError::FileNotFound);
    }
    writer.finish()?;
    Ok(())
}

const MAVEN_CENTRAL: &str = "https://repo1.maven.org/maven2";

/// Where Maven Central artifacts come from: `KRUSTY_MAVEN_REPOSITORY` when set, the mirror CI
/// sends them through (the plugin host reads the same variable), else Maven Central itself.
fn maven_central() -> String {
    repository_from(std::env::var("KRUSTY_MAVEN_REPOSITORY").ok().as_deref())
}

fn repository_from(setting: Option<&str>) -> String {
    setting
        .filter(|value| !value.is_empty())
        .map_or(MAVEN_CENTRAL, |value| value.trim_end_matches('/'))
        .to_string()
}

/// Google's Maven repository, the only one that publishes the AndroidX artifacts (the Compose
/// runtime among them).
const GOOGLE_MAVEN: &str = "https://dl.google.com/android/maven2";

/// A jar from Google's Maven repository, cached like [`ensure_maven`].
pub fn ensure_google_maven(group: &str, artifact: &str, version: &str) -> Option<PathBuf> {
    ensure_repository_artifact(GOOGLE_MAVEN, group, artifact, version, "jar")
}

/// [`ensure_maven`] that says why the jar is unavailable.
pub fn fetch_maven_or_reason(
    group: &str,
    artifact: &str,
    version: &str,
) -> Result<PathBuf, String> {
    fetch_repository_artifact(&maven_central(), group, artifact, version, "jar")
}

/// A file of any extension from Maven Central, as [`fetch_maven_or_reason`] fetches a jar.
pub fn fetch_maven_artifact_or_reason(
    group: &str,
    artifact: &str,
    version: &str,
    extension: &str,
) -> Result<PathBuf, String> {
    fetch_repository_artifact(&maven_central(), group, artifact, version, extension)
}

/// A file of any extension from Google's Maven repository, as [`fetch_maven_artifact_or_reason`]
/// fetches one from Maven Central: the Compose runtime publishes its Native and Wasm KLIBs there.
pub fn fetch_google_maven_artifact_or_reason(
    group: &str,
    artifact: &str,
    version: &str,
    extension: &str,
) -> Result<PathBuf, String> {
    fetch_repository_artifact(GOOGLE_MAVEN, group, artifact, version, extension)
}

/// [`ensure_google_maven`] that says why the jar is unavailable.
pub fn fetch_google_maven_or_reason(
    group: &str,
    artifact: &str,
    version: &str,
) -> Result<PathBuf, String> {
    fetch_repository_artifact(GOOGLE_MAVEN, group, artifact, version, "jar")
}

fn ensure_repository_artifact(
    repository: &str,
    group: &str,
    artifact: &str,
    version: &str,
    extension: &str,
) -> Option<PathBuf> {
    fetch_repository_artifact(repository, group, artifact, version, extension).ok()
}

/// [`ensure_repository_artifact`] that says why an artifact is unavailable: the URL and the status
/// or deadline that stopped the download, so a failed provisioning explains itself.
fn fetch_repository_artifact(
    repository: &str,
    group: &str,
    artifact: &str,
    version: &str,
    extension: &str,
) -> Result<PathBuf, String> {
    fetch_repository_file(
        repository,
        group,
        &MavenFile {
            artifact,
            version,
            classifier: None,
            extension,
        },
    )
}

/// One file of a Maven publication: `<artifact>-<version>[-<classifier>].<extension>`.
struct MavenFile<'a> {
    artifact: &'a str,
    version: &'a str,
    classifier: Option<&'a str>,
    extension: &'a str,
}

impl MavenFile<'_> {
    fn file_name(&self) -> String {
        let MavenFile {
            artifact,
            version,
            classifier,
            extension,
        } = self;
        match classifier {
            Some(classifier) => format!("{artifact}-{version}-{classifier}.{extension}"),
            None => format!("{artifact}-{version}.{extension}"),
        }
    }
}

/// krusty's dependency cache: `KRUSTY_DEPS_CACHE`, else `~/.cache/krusty-deps`.
fn deps_cache() -> Result<PathBuf, String> {
    std::env::var("KRUSTY_DEPS_CACHE")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var("HOME")
                .ok()
                .map(|h| PathBuf::from(h).join(".cache/krusty-deps"))
        })
        .ok_or_else(|| "neither KRUSTY_DEPS_CACHE nor HOME is set".to_string())
}

fn fetch_repository_file(
    repository: &str,
    group: &str,
    maven_file: &MavenFile<'_>,
) -> Result<PathBuf, String> {
    let MavenFile {
        artifact,
        version,
        classifier,
        extension,
    } = *maven_file;
    let file_part_is_valid = |part: &str| {
        part.bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    };
    if classifier.is_some_and(|classifier| classifier.is_empty() || !file_part_is_valid(classifier))
    {
        return Err(format!("{classifier:?} is not a Maven classifier"));
    }
    if extension.is_empty() || !file_part_is_valid(extension) {
        return Err(format!("{extension:?} is not a file extension"));
    }
    let cache = deps_cache()?;
    let _ = std::fs::create_dir_all(&cache);
    let file_name = maven_file.file_name();
    let file = cache.join(&file_name);
    if file.is_file() {
        return Ok(file);
    }
    let url = format!(
        "{repository}/{}/{artifact}/{version}/{file_name}",
        group.replace('.', "/"),
    );
    let download = maven_download_path(&file);
    let downloaded = maven_download::process_budget().spend(|deadline| {
        maven_download::download(
            &url,
            &download,
            maven_download::MAVEN_CENTRAL_RETRIES,
            deadline,
        )
    });
    match downloaded {
        Some((outcome, _)) if outcome.completed => publish_maven_download(&download, &file)
            .ok_or_else(|| {
                format!(
                    "{url} downloaded but could not be published to {}",
                    file.display()
                )
            }),
        Some((outcome, failure)) => {
            let _ = std::fs::remove_file(&download);
            Err(format!(
                "{url} was not downloaded after {} attempt(s): {}",
                outcome.attempts,
                failure.unwrap_or_else(|| "no failure was recorded".to_string())
            ))
        }
        None => Err(format!(
            "{url} was not downloaded: the process's download budget \
             (KRUSTY_DEPS_DEADLINE_SECONDS) was already spent by earlier downloads"
        )),
    }
}

/// A download is private to one caller until it is complete. The test suite has several independent
/// consumers of the same Maven artifact; writing the final path directly lets one consumer open a
/// partially downloaded JAR while another is still filling it.
fn maven_download_path(file: &Path) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_DOWNLOAD: AtomicU64 = AtomicU64::new(0);
    let sequence = NEXT_DOWNLOAD.fetch_add(1, Ordering::Relaxed);
    file.with_extension(format!("jar.download-{}-{sequence}", std::process::id()))
}

/// Publish a completed download with one rename, so the shared final path is never partially
/// visible. Another process may win the same download race; on platforms that refuse to replace an
/// existing file, its already-published result is equally usable.
fn publish_maven_download(download: &Path, file: &Path) -> Option<PathBuf> {
    match std::fs::rename(download, file) {
        Ok(()) => Some(file.to_path_buf()),
        Err(_) if file.is_file() => {
            let _ = std::fs::remove_file(download);
            Some(file.to_path_buf())
        }
        Err(_) => {
            let _ = std::fs::remove_file(download);
            None
        }
    }
}

/// The classpath kotlinc compiles a box test's source against: its [`classpath_jars_for`] jars and
/// the JDK, which kotlinc adds unless `-no-jdk` is given. Without the JDK, `java.io.Serializable`
/// and every other JDK supertype is a missing dependency.
pub fn jvm_classpath_jars_for(src: &str) -> Vec<PathBuf> {
    let mut jars = classpath_jars_for(src);
    jars.extend(jdk_modules());
    jars
}

fn plugin_runtime_jars() -> &'static std::sync::Mutex<std::collections::BTreeSet<PathBuf>> {
    static JARS: std::sync::OnceLock<std::sync::Mutex<std::collections::BTreeSet<PathBuf>>> =
        std::sync::OnceLock::new();
    JARS.get_or_init(Default::default)
}

fn note_plugin_runtime_jar(jar: &Path) {
    plugin_runtime_jars()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(jar.to_path_buf());
}

/// Whether `jar` is a plugin corpus's runtime jar that [`classpath_jars_for`] handed out. Such a
/// jar links against the corpus's own stubs, so a runner must load both through one loader.
pub fn is_plugin_runtime_jar(jar: &Path) -> bool {
    plugin_runtime_jars()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains(jar)
}

/// The set of `-classpath` jars a box test needs, formed from its directives — mirroring kotlinc's
/// `JvmEnvironmentConfigurator`: stdlib + kotlin-test + annotations are always present (kotlinc only
/// drops stdlib under `-no-stdlib`); `WITH_REFLECT` adds kotlin-reflect; `STDLIB_JDK8` adds
/// kotlin-stdlib-jdk8; `WITH_COROUTINES` adds kotlinx-coroutines-core; a plugin corpus's directive (`WITH_COMPOSE`, ...) adds that
/// plugin's runtime. Missing jars are fetched from Maven Central (Google's Maven repository for Compose).
/// Memoized per directive-signature — locating jars walks the (huge) gradle/m2 caches,
/// so this collapses thousands of filesystem walks into at most a handful.
pub fn classpath_jars_for(src: &str) -> Vec<PathBuf> {
    let sig: u8 = (directive(src, "WITH_STDLIB") as u8)
        | (directive(src, "WITH_RUNTIME") as u8) << 1
        | (directive(src, "WITH_REFLECT") as u8) << 2
        | (directive(src, "STDLIB_JDK8") as u8) << 3
        | (directive(src, "WITH_COROUTINES") as u8) << 4;
    // Each plugin corpus whose directive `src` carries contributes its runtime jars.
    let plugins: Vec<&'static str> = crate::conformance::plugin_corpus::enabled_by(src)
        .map(|corpus| corpus.plugin.as_str())
        .collect();
    let sig = (sig, plugins);
    /// Jars by directive signature and the plugin corpora the case enables.
    type JarsBySignature = crate::fx_hash::HashMap<(u8, Vec<&'static str>), Vec<PathBuf>>;
    static CACHE: std::sync::OnceLock<std::sync::Mutex<JarsBySignature>> =
        std::sync::OnceLock::new();
    let cache = CACHE.get_or_init(|| std::sync::Mutex::new(crate::fx_hash::HashMap::default()));
    if let Some(v) = cache.lock().unwrap().get(&sig) {
        return v.clone();
    }
    let jars = classpath_jars_uncached(src);
    cache.lock().unwrap().insert(sig, jars.clone());
    jars
}

fn classpath_jars_uncached(src: &str) -> Vec<PathBuf> {
    let mut jars = Vec::new();
    let v = kotlin_version();
    // `kotlinc` always puts kotlin-stdlib on the compile classpath (only `-no-stdlib` removes it), so a
    // faithful drop-in must too — supply it unconditionally. The explicit directives still select the
    // *extra* jars (reflect, jdk8, coroutines) below.
    if let Some(j) = stdlib_jar() {
        jars.push(j);
    }
    if let Some(j) = kotlin_test_jar() {
        jars.push(j);
    }
    if let Some(j) = dist_jar("annotations-13.0.jar")
        .or_else(|| ensure_maven("org.jetbrains", "annotations", "23.0.0"))
    {
        jars.push(j);
    }
    // EXTRA libraries beyond stdlib — selected per directive from the shared `conformance` decision.
    let extra = crate::conformance::extra_libs(src);
    if extra.reflect {
        if let Some(j) = dist_jar("kotlin-reflect.jar")
            .or_else(|| ensure_maven("org.jetbrains.kotlin", "kotlin-reflect", &v))
        {
            jars.push(j);
        }
    }
    if extra.stdlib_jdk8 {
        if let Some(j) = dist_jar("kotlin-stdlib-jdk8.jar")
            .or_else(|| ensure_maven("org.jetbrains.kotlin", "kotlin-stdlib-jdk8", &v))
        {
            jars.push(j);
        }
    }
    for corpus in crate::conformance::plugin_corpus::enabled_by(src) {
        let runtime = corpus.runtime_jars().into_iter().flatten();
        for jar in runtime {
            note_plugin_runtime_jar(&jar);
            jars.push(jar);
        }
    }
    if extra.coroutines {
        // Coroutines aren't in the dist; fetch the runtime jar from Maven.
        if let Ok(j) = coroutines_maven_jar_or_reason() {
            jars.push(j);
        }
    }
    jars
}

/// The classpath of an upstream plugin corpus case: [`classpath_jars_for`], with the corpus's
/// runtime replaced by the one upstream runs this Kotlin release's cases on, where its descriptor
/// names one.
pub fn upstream_case_classpath(
    corpus: &crate::conformance::plugin_corpus::PluginCorpus,
    src: &str,
) -> Vec<PathBuf> {
    let mut jars = classpath_jars_for(src);
    let release = crate::kotlin_version::environment_release();
    if let Some(upstream) = corpus.upstream_runtime_jars(release) {
        let own = corpus.runtime_jars().unwrap_or_default();
        jars.retain(|jar| !own.contains(jar));
        for jar in upstream.into_iter().flatten() {
            note_plugin_runtime_jar(&jar);
            jars.push(jar);
        }
    }
    jars
}

/// Locate a `kotlin-test` jar (`// WITH_STDLIB` adds it so `kotlin.test.*` resolves), from the dist,
/// local caches, or Maven Central.
pub fn kotlin_test_jar() -> Option<PathBuf> {
    dist_jar("kotlin-test.jar").or_else(|| {
        let version = reference_version();
        find_exact_dependency_jar("kotlin-test", &version)
            .or_else(|| ensure_maven("org.jetbrains.kotlin", "kotlin-test", &version))
    })
}

/// The kotlinx.serialization runtime version, for callers that name it as a constant. The
/// serialization corpus descriptor is the producer; `plugin_runtime_version_constants_match_descriptors`
/// pins this to it.
pub const SERIALIZATION_VERSION: &str = "1.9.0";

/// `kotlinx-serialization-core-jvm`, the runtime the serialization plugin emits calls against, at
/// the version its corpus descriptor pins.
///
/// Searching the local Gradle/Maven caches for "the newest jar whose name starts with …" cannot be
/// used here: it sorts names lexicographically (so `1.9` beats `1.10`) and can pair a core jar with a
/// mismatched json jar. A pinned pair is reproducible and version-consistent.
pub fn serialization_core_jar() -> Option<PathBuf> {
    crate::conformance::plugin_corpus::named("serialization").runtime[0].resolve()
}

/// `kotlinx-serialization-json-jvm`, pinned alongside the core jar by the same descriptor.
pub fn serialization_json_jar() -> Option<PathBuf> {
    crate::conformance::plugin_corpus::named("serialization").runtime[1].resolve()
}

/// The Compose runtime version, for callers that name it as a constant (the Gradle handoff
/// fixtures). The compose corpus descriptor is the producer;
/// `plugin_runtime_version_constants_match_descriptors` pins this to it.
pub const COMPOSE_RUNTIME_VERSION: &str = "1.12.1";

/// The Compose runtime jars, the runtime's own dependencies included: what a JVM (desktop)
/// project that applies the Compose compiler plugin compiles and runs against. The compiler plugin
/// ships with the reference distribution; this runtime declares every API the plugin calls.
pub fn compose_runtime_jars() -> Option<Vec<PathBuf>> {
    crate::conformance::plugin_corpus::named("compose").runtime_jars()
}

/// The atomicfu runtime version, for callers that name it as a constant. The atomicfu corpus
/// descriptor is the producer;
/// `plugin_runtime_version_constants_match_descriptors` pins this to it.
pub const ATOMICFU_RUNTIME_VERSION: &str = "0.32.1";

/// `atomicfu-jvm`, the runtime the atomicfu compiler plugin lowers away.
pub fn atomicfu_runtime_jar() -> Option<PathBuf> {
    crate::conformance::plugin_corpus::named("atomicfu").runtime[0].resolve()
}

/// The atomicfu compiler plugin of the reference distribution's exact Kotlin version. Unlike the
/// Compose and serialization plugins, the distribution does not ship it; Maven Central publishes it
/// with every Kotlin release.
pub fn atomicfu_compiler_plugin_jar() -> Option<PathBuf> {
    crate::conformance::plugin_corpus::named("atomicfu").plugin_jar()
}

/// KLIB libraries a box case's directives add for `target`.
///
/// [`classpath_jars_for`] is that selection for the JVM reference. A Native or Wasm reference
/// compiles the same directives, so it receives the KLIB form of each extra library that has one.
/// The target stdlib stays with the compiler invocation, as `kotlinc` supplies kotlin-stdlib
/// itself. JVM and JS have no KLIB form of these libraries.
pub fn klib_libraries_for(
    src: &str,
    target: crate::compilation_target::CompilationTarget,
) -> Result<Vec<PathBuf>, String> {
    let mut libraries = Vec::new();
    for corpus in crate::conformance::plugin_corpus::enabled_by(src) {
        libraries.extend(
            corpus
                .klib_runtime_libraries(target)
                .map_err(|reason| klib_runtime_unavailable(corpus, target, &reason))?,
        );
    }
    Ok(libraries)
}

/// The refusal for a directive whose plugin runtime KLIB for `target` cannot be provisioned.
fn klib_runtime_unavailable(
    corpus: &crate::conformance::plugin_corpus::PluginCorpus,
    target: crate::compilation_target::CompilationTarget,
    reason: &str,
) -> String {
    format!(
        "box directive `// {}` needs the {} runtime KLIB for {target:?}: {reason}",
        corpus.directive.as_deref().unwrap_or(&corpus.plugin),
        corpus.plugin
    )
}

/// The prebuilt static caches a Kotlin/Native distribution rooted at `native_root` ships for debug
/// binaries of this host (`klib/cache/linux_x64-gSTATIC-system`), the caches Gradle's debug
/// binaries and Kotlin's own Native box tests link against. `None` on a host Kotlin/Native does
/// not target.
pub fn kotlin_native_debug_static_caches(native_root: &Path) -> Option<PathBuf> {
    let konan = crate::native_target::NativeTarget::host()?.konan_name()?;
    Some(native_root.join(format!("klib/cache/{konan}-gSTATIC-system")))
}

/// The atomicfu runtime KLIB for `target`, pinned to the version of the atomicfu corpus's runtime; `Ok(None)` for
/// the targets without a KLIB form (the JVM lane uses [`atomicfu_runtime_jar`] and the compiler
/// plugin instead). An `Err` says why the KLIB is unavailable: the URL and the status or deadline
/// that stopped the download.
pub fn atomicfu_klib(
    target: crate::compilation_target::CompilationTarget,
) -> Result<Option<PathBuf>, String> {
    Ok(crate::conformance::plugin_corpus::named("atomicfu")
        .klib_runtime_libraries(target)?
        .into_iter()
        .next())
}

/// Locate the coroutines runtime jar used by classpath suspend tests.
pub fn coroutines_jar() -> Option<PathBuf> {
    dist_jar("kotlinx-coroutines-core-jvm.jar").or_else(|| coroutines_maven_jar_or_reason().ok())
}

/// The coroutines runtime jar from Maven Central, whatever the distribution ships: the one a
/// `WITH_COROUTINES` classpath names. The `Err` is the URL and status or deadline of the failed
/// download.
pub fn coroutines_maven_jar_or_reason() -> Result<PathBuf, String> {
    fetch_maven_artifact_or_reason(
        "org.jetbrains.kotlinx",
        "kotlinx-coroutines-core-jvm",
        "1.9.0",
        "jar",
    )
}

/// The JDK `lib/modules` jimage (the bootclasspath the front-end resolves `java.*` against). Explicit
/// `KRUSTY_SURVEY_JDK_MODULES` override, else derived from `JAVA_HOME`/`KRUSTY_REF_JAVA_HOME`.
pub fn jdk_modules() -> Option<PathBuf> {
    if let Some(p) = nonempty_path(std::env::var_os("KRUSTY_SURVEY_JDK_MODULES")) {
        return p.is_file().then_some(p);
    }
    let home = jdk_home_from(
        std::env::var_os("JAVA_HOME"),
        std::env::var_os("KRUSTY_REF_JAVA_HOME"),
    )?;
    let p = home.join("lib").join("modules");
    p.is_file().then_some(p)
}

/// The selected JDK's versioned public-API symbol archive used for a `--release`-style classpath
/// view. An explicit survey bootclasspath remains authoritative; otherwise this returns `ct.sym`
/// from the same JDK home as [`jdk_modules`]. The caller supplies the release separately.
pub fn jdk_symbols() -> Option<PathBuf> {
    if nonempty_path(std::env::var_os("KRUSTY_SURVEY_JDK_MODULES")).is_some() {
        return jdk_modules();
    }
    let home = jdk_home_from(
        std::env::var_os("JAVA_HOME"),
        std::env::var_os("KRUSTY_REF_JAVA_HOME"),
    )?;
    let symbols = home.join("lib").join("ct.sym");
    symbols.is_file().then_some(symbols)
}

fn find_exact_dependency_jar(artifact: &str, version: &str) -> Option<PathBuf> {
    let expected = format!("{artifact}-{version}.jar");
    let home = std::env::var("HOME").ok()?;
    let maven = PathBuf::from(&home)
        .join(".m2/repository/org/jetbrains/kotlin")
        .join(artifact)
        .join(version)
        .join(&expected);
    if maven.is_file() {
        return Some(maven);
    }
    let gradle = PathBuf::from(&home)
        .join(".gradle/caches/modules-2/files-2.1/org.jetbrains.kotlin")
        .join(artifact)
        .join(version);
    find_exact_jar(&gradle, &expected, 0)
}

fn find_exact_jar(dir: &std::path::Path, expected: &str, depth: usize) -> Option<PathBuf> {
    // A Gradle module version contains hash directories one level below this root. Keep the search
    // bounded to that artifact/version instead of walking the user's entire dependency cache.
    if depth > 2 {
        return None;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return None;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if let Some(found) = find_exact_jar(&p, expected, depth + 1) {
                return Some(found);
            }
        } else if p.file_name().and_then(|name| name.to_str()) == Some(expected) {
            return Some(p);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    /// The downloads the lib tests read without provisioning them themselves, resolved by the code
    /// they call, so `scripts/smoke-provision.sh` primes exactly what they need. It is ignored in
    /// an ordinary run and silent when every artifact is cached; each failure is one
    /// `environment: could not download <artifact> (<reason>)` line of the panic message.
    #[test]
    #[ignore = "downloads the artifacts the lib tests need; run by scripts/smoke-provision.sh"]
    fn provision_lib_test_downloads() {
        use crate::compilation_target::CompilationTarget;

        let mut failures = Vec::new();
        if let Err(reason) = coroutines_maven_jar_or_reason() {
            failures.push(("kotlinx-coroutines-core-jvm".to_string(), reason));
        }
        for target in [
            CompilationTarget::Js,
            CompilationTarget::WasmJs,
            CompilationTarget::WasmWasi,
            CompilationTarget::Native,
        ] {
            if let Err(reason) = kotlin_stdlib_klib_or_reason(target) {
                failures.push((format!("the {target:?} stdlib KLIB"), reason));
            }
        }
        let report: Vec<String> = failures
            .iter()
            .map(|(artifact, reason)| {
                format!("environment: could not download {artifact} ({reason})")
            })
            .collect();
        assert!(report.is_empty(), "\n{}", report.join("\n"));
    }

    #[test]
    fn the_jvm_has_no_stdlib_klib_and_says_so() {
        use crate::compilation_target::CompilationTarget;
        assert_eq!(
            kotlin_stdlib_klib_or_reason(CompilationTarget::Jvm),
            Err("the JVM stdlib is a jar, not a KLIB".to_string())
        );
        assert_eq!(kotlin_stdlib_klib(CompilationTarget::Jvm), None);
    }

    use super::*;

    #[test]
    fn maven_artifacts_come_from_the_configured_repository_else_maven_central() {
        assert_eq!(repository_from(None), "https://repo1.maven.org/maven2");
        assert_eq!(repository_from(Some("")), "https://repo1.maven.org/maven2");
        assert_eq!(
            repository_from(Some("https://cache.example/maven/")),
            "https://cache.example/maven"
        );
    }

    fn distribution_with(files: &[&str]) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "krusty-kotlinc-payload-{}-{}",
            std::process::id(),
            files.len()
        ));
        let _ = std::fs::remove_dir_all(&root);
        for file in files {
            let path = root.join(file);
            std::fs::create_dir_all(path.parent().expect("a payload file has a directory"))
                .expect("create the directory");
            std::fs::write(path, "").expect("write the file");
        }
        root
    }

    // The provisioned current release is read through the same readiness rule as any other: a
    // launcher and compiler jar without the standard library are a half-written distribution.
    #[test]
    fn a_distribution_without_its_whole_payload_is_incomplete() {
        let partial = distribution_with(&["bin/kotlinc", "lib/kotlin-compiler.jar"]);
        assert!(!kotlinc_distribution_complete(&partial));
        let whole = distribution_with(&[
            "bin/kotlinc",
            "lib/kotlin-compiler.jar",
            "lib/kotlin-stdlib.jar",
            "build.txt",
        ]);
        assert!(kotlinc_distribution_complete(&whole));
        let _ = std::fs::remove_dir_all(partial);
        let _ = std::fs::remove_dir_all(whole);
    }

    #[test]
    fn debug_static_caches_are_the_host_targets_gstatic_system_directory() {
        let konan = crate::native_target::NativeTarget::host().and_then(|host| host.konan_name());
        assert_eq!(
            kotlin_native_debug_static_caches(Path::new("/dist")),
            konan.map(|konan| PathBuf::from(format!("/dist/klib/cache/{konan}-gSTATIC-system")))
        );
        if std::env::consts::OS == "linux" && std::env::consts::ARCH == "x86_64" {
            assert_eq!(
                kotlin_native_debug_static_caches(Path::new("/dist")),
                Some(PathBuf::from("/dist/klib/cache/linux_x64-gSTATIC-system"))
            );
        }
    }

    #[test]
    fn plugin_runtime_version_constants_match_descriptors() {
        use crate::conformance::plugin_corpus::named;
        assert_eq!(
            named("compose").runtime_version("runtime-desktop"),
            Some(COMPOSE_RUNTIME_VERSION)
        );
        assert_eq!(
            named("atomicfu").runtime_version("atomicfu-jvm"),
            Some(ATOMICFU_RUNTIME_VERSION)
        );
        for artifact in [
            "kotlinx-serialization-core-jvm",
            "kotlinx-serialization-json-jvm",
        ] {
            assert_eq!(
                named("serialization").runtime_version(artifact),
                Some(SERIALIZATION_VERSION),
                "{artifact}"
            );
        }
    }

    #[test]
    fn distribution_build_number_preserves_the_exact_prerelease_version() {
        assert_eq!(
            maven_version_from_build_number("1.9.24-release-822\n"),
            Some("1.9.24")
        );
        assert_eq!(
            maven_version_from_build_number("2.4.20-RC2-release-17"),
            Some("2.4.20-RC2")
        );
        assert_eq!(
            maven_version_from_build_number("2.4.20-Beta1"),
            Some("2.4.20-Beta1")
        );
        assert_eq!(
            maven_version_from_build_number("2.4.20-dev-7885"),
            Some("2.4.20-dev-7885")
        );
        assert_eq!(
            maven_version_from_build_number("2.4.20-SNAPSHOT"),
            Some("2.4.20-SNAPSHOT")
        );
        assert_eq!(
            maven_version_from_build_number("2.4.20-RC2-release-local"),
            Some("2.4.20-RC2-release-local")
        );
        assert_eq!(maven_version_from_build_number("  \n"), None);
    }

    #[test]
    fn exact_dependency_lookup_does_not_substitute_an_installed_version() {
        let root = std::env::temp_dir().join(format!(
            "krusty-toolchain-version-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let old = root.join("old");
        let selected = root.join("selected");
        std::fs::create_dir_all(&old).expect("old dependency directory");
        std::fs::create_dir_all(&selected).expect("selected dependency directory");
        std::fs::write(old.join("kotlin-stdlib-2.1.0.jar"), []).expect("old dependency");
        let expected = selected.join("kotlin-stdlib-2.4.20.jar");
        std::fs::write(&expected, []).expect("selected dependency");

        assert_eq!(
            find_exact_jar(&root, "kotlin-stdlib-2.4.20.jar", 0),
            Some(expected)
        );

        std::fs::remove_dir_all(root).expect("remove toolchain lookup fixture");
    }

    #[test]
    fn provisioned_paths_share_versioned_cache_layout() {
        let a = provisioned_path(
            Path::new("/m"),
            "box-corpus",
            "1.9.24",
            "compiler/testData/codegen/box",
        );
        let b = provisioned_path(Path::new("/m"), "kotlinc", "1.9.24", "kotlinc/bin/kotlinc");
        assert_eq!(
            a,
            Path::new("/m/target/cache/box-corpus/1.9.24/compiler/testData/codegen/box")
        );
        assert_eq!(
            b,
            Path::new("/m/target/cache/kotlinc/1.9.24/kotlinc/bin/kotlinc")
        );
    }

    #[test]
    fn box_mock_jdk_comes_from_the_corpus_checkout() {
        let root = std::env::temp_dir().join(format!("krusty_mock_jdk_{}", std::process::id()));
        let box_dir = root.join("compiler/testData/codegen/box");
        std::fs::create_dir_all(&box_dir).expect("box dir fixture");
        assert_eq!(
            box_mock_jdk_rt_jar(&box_dir),
            Err(format!(
                "mock JDK missing from the box corpus checkout {} (provision it with `just \
                 box-corpus <version>`)",
                root.display()
            ))
        );
        let write_jar = |layout: &str| {
            let jar = root.join(layout);
            std::fs::create_dir_all(jar.parent().expect("jar dir")).expect("mock JDK dir");
            std::fs::write(&jar, b"jar").expect("mock JDK fixture");
            jar
        };
        let legacy = write_jar("compiler/testData/mockJDK/jre/lib/rt.jar");
        assert_eq!(box_mock_jdk_rt_jar(&box_dir), Ok(legacy));
        write_jar("third-party/mockJDKs/mockJDK/jre/lib/rt.jar");
        assert_eq!(
            box_mock_jdk_rt_jar(&box_dir),
            Err(format!(
                "box corpus checkout {} holds more than one mock JDK layout",
                root.display()
            ))
        );
        std::fs::remove_dir_all(root.join("compiler/testData/mockJDK")).expect("drop legacy");
        assert_eq!(
            box_mock_jdk_rt_jar(&box_dir),
            Ok(root.join("third-party/mockJDKs/mockJDK/jre/lib/rt.jar"))
        );
        assert_eq!(
            box_mock_jdk_rt_jar(&root.join("box")),
            Err(format!(
                "box corpus {} is not a JetBrains checkout's compiler/testData/codegen/box",
                root.join("box").display()
            ))
        );
        std::fs::remove_dir_all(root).expect("remove mock JDK fixture");
    }

    #[test]
    fn ancestor_is_discovered_from_a_nested_path() {
        let nested = Path::new("/workspace/target/gate/deps");
        assert_eq!(
            find_ancestor(nested, |path| path.ends_with("workspace")),
            Some(PathBuf::from("/workspace"))
        );
    }

    #[test]
    fn path_override_is_os_native_and_empty_is_unset() {
        assert_eq!(
            nonempty_path(Some(OsString::from("/toolchain"))),
            Some(PathBuf::from("/toolchain"))
        );
        assert_eq!(nonempty_path(Some(OsString::new())), None);
        assert_eq!(nonempty_path(None), None);
    }

    #[test]
    fn empty_java_home_falls_back_to_reference_jdk() {
        assert_eq!(
            jdk_home_from(
                Some(OsString::new()),
                Some(OsString::from("/reference-jdk"))
            ),
            Some(PathBuf::from("/reference-jdk"))
        );
        assert_eq!(
            jdk_home_from(
                Some(OsString::from("/primary-jdk")),
                Some(OsString::from("/reference-jdk"))
            ),
            Some(PathBuf::from("/primary-jdk"))
        );
    }

    #[test]
    fn maven_download_is_hidden_until_atomic_publication() {
        let directory = std::env::temp_dir().join(format!(
            "krusty-maven-publication-{}-{}",
            std::process::id(),
            maven_download_path(Path::new("sequence.jar"))
                .extension()
                .expect("download suffix")
                .to_string_lossy()
        ));
        std::fs::create_dir(&directory).expect("create isolated Maven cache");
        let file = directory.join("dependency-1.0.jar");
        let download = maven_download_path(&file);
        let concurrent_download = maven_download_path(&file);
        assert_ne!(
            download, concurrent_download,
            "concurrent callers need private paths"
        );
        std::fs::write(&download, b"complete jar").expect("write private download");

        assert!(
            !file.exists(),
            "the final cache path must not expose a partial download"
        );
        assert_eq!(publish_maven_download(&download, &file), Some(file.clone()));
        assert_eq!(std::fs::read(&file).unwrap(), b"complete jar");
        assert!(
            !download.exists(),
            "the private path was renamed, not copied"
        );

        std::fs::remove_dir_all(directory).expect("remove isolated Maven cache");
    }

    #[test]
    fn a_missing_plugin_runtime_klib_names_the_directive_target_and_the_download_failure() {
        use crate::compilation_target::CompilationTarget;
        let reason = "https://repo1.maven.org/maven2/org/jetbrains/kotlinx/atomicfu-linuxx64/0.32.1/atomicfu-linuxx64-0.32.1.klib was not downloaded after 5 attempt(s): curl: (22) The requested URL returned error: 429";
        assert_eq!(
            klib_runtime_unavailable(
                crate::conformance::plugin_corpus::named("atomicfu"),
                CompilationTarget::Native,
                reason,
            ),
            format!("box directive `// WITH_ATOMICFU` needs the atomicfu runtime KLIB for Native: {reason}")
        );
        assert_eq!(
            klib_runtime_unavailable(
                crate::conformance::plugin_corpus::named("serialization"),
                CompilationTarget::WasmJs,
                "no network",
            ),
            "box directive `// WITH_SERIALIZATION` needs the serialization runtime KLIB for WasmJs: no network"
        );
    }

    #[test]
    fn jvm_and_js_have_no_atomicfu_klib_to_fetch() {
        use crate::compilation_target::CompilationTarget;
        assert_eq!(atomicfu_klib(CompilationTarget::Jvm), Ok(None));
        assert_eq!(atomicfu_klib(CompilationTarget::Js), Ok(None));
    }

    #[test]
    fn a_classified_maven_file_names_its_classifier() {
        let file = |classifier| MavenFile {
            artifact: "kotlin-stdlib",
            version: "2.5.0-RC",
            classifier,
            extension: "jar",
        };
        assert_eq!(file(None).file_name(), "kotlin-stdlib-2.5.0-RC.jar");
        assert_eq!(
            file(Some("all")).file_name(),
            "kotlin-stdlib-2.5.0-RC-all.jar"
        );
    }

    #[test]
    fn a_metadata_source_set_repacks_as_a_klib_rooted_at_its_component() {
        use std::io::{Read, Write};
        let directory =
            std::env::temp_dir().join(format!("krusty-metadata-repack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir(&directory).expect("create scratch directory");
        let metadata = directory.join("lib-all.jar");
        let mut writer = zip::ZipWriter::new(std::fs::File::create(&metadata).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        for (name, contents) in [
            ("META-INF/kotlin-project-structure-metadata.json", "{}"),
            ("commonMain/default/manifest", "unique_name=lib"),
            ("commonMain/default/linkdata/module", "module"),
            ("jvmAndNativeMain/default/manifest", "unique_name=other"),
        ] {
            writer.start_file(name, options).unwrap();
            writer.write_all(contents.as_bytes()).unwrap();
        }
        writer.finish().unwrap();

        let klib = directory.join("lib-common.klib");
        repack_metadata_source_set(&metadata, "commonMain/", &klib).expect("repack commonMain");
        let mut archive = zip::ZipArchive::new(std::fs::File::open(&klib).unwrap()).unwrap();
        let mut entries = Vec::new();
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index).unwrap();
            let mut contents = String::new();
            entry.read_to_string(&mut contents).unwrap();
            entries.push((entry.name().unwrap().to_string(), contents));
        }
        assert_eq!(
            entries,
            [
                (
                    "default/manifest".to_string(),
                    "unique_name=lib".to_string()
                ),
                ("default/linkdata/module".to_string(), "module".to_string()),
            ]
        );
        assert!(
            repack_metadata_source_set(&metadata, "absentMain/", &directory.join("absent.klib"))
                .is_err(),
            "a source set the jar lacks is not an empty library"
        );
        std::fs::remove_dir_all(directory).expect("remove scratch directory");
    }

    #[test]
    fn riscv64_reads_the_host_independent_stdlib_of_the_x86_64_distribution() {
        assert_eq!(
            kotlin_native_distribution_host("linux", "riscv64"),
            Some("linux-x86_64")
        );
        assert_eq!(
            kotlin_native_distribution_host("linux", "x86_64"),
            Some("linux-x86_64")
        );
        assert_eq!(
            kotlin_native_distribution_host("macos", "aarch64"),
            Some("macos-aarch64")
        );
        assert_eq!(kotlin_native_distribution_host("windows", "x86_64"), None);
    }
}
