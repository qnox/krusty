//! One box inventory: upstream cases and repository-owned portable regressions.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use krusty::conformance::TestTarget;
use krusty::kotlin_version::KotlinVersion;

fn regressions() -> PathBuf {
    Path::new(krusty::toolchain::checkout_root()).join("tests/box_regressions")
}

pub fn owned(file: &Path) -> bool {
    file.starts_with(regressions())
}

/// Whether the tested file matches the release tag that the corpus provisioner checks out.
pub fn matches_release_source(version: KotlinVersion, corpus: &Path, file: &Path) -> bool {
    if !KotlinVersion::modeled().contains(&version) {
        return false;
    }
    let Ok(root) = checkout(corpus) else {
        return false;
    };
    let Some(relative) = file.strip_prefix(root).ok().and_then(Path::to_str) else {
        return false;
    };
    if owned(file) {
        return false;
    }
    let expected = Command::new("git")
        .arg("-C")
        .arg(root)
        .args([
            "cat-file",
            "blob",
            &format!("refs/tags/v{version}:{relative}"),
        ])
        .output();
    expected.is_ok_and(|expected| {
        expected.status.success()
            && std::fs::read(file).is_ok_and(|actual| actual == expected.stdout)
    })
}

/// Locate the pinned Kotlin repository containing the canonical codegen/box directory.
pub(super) fn checkout(corpus: &Path) -> Result<&Path, String> {
    if !corpus.ends_with("compiler/testData/codegen/box") {
        return Err(format!(
            "not an upstream codegen/box checkout: {}",
            corpus.display()
        ));
    }
    corpus
        .ancestors()
        .nth(4)
        .ok_or_else(|| "missing Kotlin checkout root".into())
}

/// The upstream cases the pinned Kotlin test generators select for `target`: kotlinc's own
/// definition of which box cases a backend runs, read from the generator sources of the same
/// checkout (`scripts/box_selection.py`).
pub(super) fn model_files(corpus: &Path, target: TestTarget) -> Result<BTreeSet<PathBuf>, String> {
    let target = match target {
        TestTarget::Jvm => "jvm",
        TestTarget::Native => "native",
        TestTarget::WasmJs => "wasm-js",
        TestTarget::WasmWasi => "wasm-wasi",
    };
    let checkout = checkout(corpus)?;
    let script = Path::new(krusty::toolchain::checkout_root()).join("scripts/box_selection.py");
    let output = Command::new("python3")
        .arg(script)
        .arg("--checkout")
        .arg(checkout)
        .args(["--target", target])
        .output()
        .map_err(|error| format!("run upstream box selector: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "upstream box selection failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let text = String::from_utf8(output.stdout).map_err(|error| error.to_string())?;
    text.lines()
        .map(|line| {
            let relative = decode_path(line)?;
            if relative.is_absolute()
                || relative
                    .components()
                    .any(|part| !matches!(part, std::path::Component::Normal(_)))
            {
                return Err(format!("invalid upstream selection path: {relative:?}"));
            }
            let path = checkout.join(relative);
            if !path.is_file() {
                return Err(format!(
                    "selected upstream case is missing: {}",
                    path.display()
                ));
            }
            Ok(path)
        })
        .collect()
}

fn decode_path(encoded: &str) -> Result<PathBuf, String> {
    if encoded.is_empty() || !encoded.is_ascii() || !encoded.len().is_multiple_of(2) {
        return Err("invalid encoded upstream selection path".into());
    }
    let bytes = (0..encoded.len())
        .step_by(2)
        .map(|index| {
            u8::from_str_radix(&encoded[index..index + 2], 16).map_err(|error| error.to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(PathBuf::from(
        String::from_utf8(bytes).map_err(|error| error.to_string())?,
    ))
}

pub fn key(corpus: &Path, file: &Path) -> String {
    let regressions = regressions();
    let relative = file
        .strip_prefix(&regressions)
        .map(|path| Path::new("regressions").join(path))
        .unwrap_or_else(|_| {
            // A `boxModernJdk` case keys under its directory, which is not below `codegen/box`.
            codegen_relative(corpus, file)
                .filter(|relative| krusty::conformance::is_modern_jdk_case(relative))
                .unwrap_or_else(|| file.strip_prefix(corpus).unwrap_or(file).to_path_buf())
        });
    relative
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

fn join(
    corpus: &Path,
    upstream: Vec<PathBuf>,
    owned: Vec<PathBuf>,
) -> Result<Vec<PathBuf>, String> {
    let mut keys = BTreeSet::new();
    for file in &upstream {
        let key = key(corpus, file);
        if key.starts_with("regressions/multimodule/") {
            return Err(format!(
                "upstream box key uses reserved regressions namespace: {key}"
            ));
        }
    }
    let mut files = upstream;
    files.extend(owned);
    files.sort_by_key(|file| key(corpus, file));
    for file in &files {
        let key = key(corpus, file);
        if !keys.insert(key.clone()) {
            return Err(format!("duplicate box key {key}"));
        }
    }
    Ok(files)
}

/// Whether the `codegen/boxModernJdk` cases join the JVM lane. They need JDK 11, 17 and 21
/// installed (`KRUSTY_JDK_<N>_HOME`) and still include cases krusty does not pass, so the lane
/// stays opt-in (`KRUSTY_BOX_MODERN_JDK=1`) until it is green and its JDKs are provisioned.
fn modern_jdk_lane_enabled() -> bool {
    std::env::var_os("KRUSTY_BOX_MODERN_JDK").is_some_and(|value| !value.is_empty())
}

/// The `codegen/boxModernJdk` cases that name a JDK to run on (`krusty::conformance::modern_jdk`).
/// `testsWithValhalla` names none: it needs a Valhalla JDK that has no release, which JetBrains'
/// own configuration skips, so it is outside the lane.
fn modern_jdk_files(corpus: &Path) -> Vec<PathBuf> {
    let Some(codegen) = corpus.parent() else {
        return Vec::new();
    };
    krusty::conformance::kotlin_files(&codegen.join(krusty::conformance::MODERN_JDK_DIRECTORY))
        .into_iter()
        .filter(|file| {
            file.strip_prefix(codegen)
                .is_ok_and(|relative| krusty::conformance::modern_jdk(relative).is_some())
        })
        .collect()
}

/// The path of `file` below `compiler/testData/codegen`, for the cases that live beside
/// `codegen/box` rather than in it.
pub fn codegen_relative(corpus: &Path, file: &Path) -> Option<PathBuf> {
    let codegen = corpus.parent()?;
    file.strip_prefix(codegen).ok().map(Path::to_path_buf)
}

/// The cases a `target` lane runs: the codegen/box cases that target's pinned generators select,
/// and every owned regression (whose own directives decide its applicability). An owned regression
/// whose `// KOTLINC_VERSION:` range excludes the reference release is outside every lane, as an
/// upstream case its generators do not select is: that kotlinc cannot be its oracle.
pub fn discover(corpus: &Path, target: TestTarget) -> Result<Vec<PathBuf>, String> {
    if !corpus.is_dir() {
        return Err(format!("box corpus is unavailable: {}", corpus.display()));
    }
    let regressions = regressions();
    if !regressions.is_dir() {
        return Err(format!(
            "owned box regressions are unavailable: {}",
            regressions.display()
        ));
    }
    let selected = model_files(corpus, target)?;
    let mut candidates = krusty::conformance::kotlin_files(corpus);
    if target == TestTarget::Jvm && modern_jdk_lane_enabled() {
        candidates.extend(modern_jdk_files(corpus));
    }
    let upstream: Vec<PathBuf> = candidates
        .into_iter()
        .filter(|file| selected.contains(file))
        .collect();
    let owned = within_kotlinc_releases(krusty::conformance::kotlin_files(&regressions))?;
    if upstream.is_empty() || owned.is_empty() {
        return Err("box inventory requires both upstream sources and owned regressions".into());
    }
    join(corpus, upstream, owned)
}

/// The JetBrains checkout the box corpus was provisioned from, which `just box-corpus` also fills
/// with the command-line and diagnostics corpora; `required` is the corpus directory the caller
/// reads, relative to the checkout.
pub fn kotlin_checkout(required: &str) -> PathBuf {
    let box_dir = krusty::toolchain::box_corpus_dir()
        .expect("the Kotlin box corpus is provisioned (`just box-corpus <version>`)");
    let root = box_dir
        .ancestors()
        .nth(4)
        .filter(|_| box_dir.ends_with("compiler/testData/codegen/box"))
        .unwrap_or_else(|| panic!("{} is not a JetBrains checkout", box_dir.display()))
        .to_path_buf();
    assert!(
        root.join(required).is_dir(),
        "{} has no {required}; re-provision it with `just box-corpus <version>`",
        root.display()
    );
    root
}

/// The owned regressions whose kotlinc release range admits the reference release.
fn within_kotlinc_releases(owned: Vec<PathBuf>) -> Result<Vec<PathBuf>, String> {
    let release = krusty::kotlin_version::environment_release();
    let mut within = Vec::with_capacity(owned.len());
    for file in owned {
        let source = std::fs::read_to_string(&file)
            .map_err(|error| format!("reading {}: {error}", file.display()))?;
        if krusty::conformance::kotlinc_release_applicable(&source, release)
            .map_err(|error| format!("{}: {error}", file.display()))?
        {
            within.push(file);
        }
    }
    Ok(within)
}

pub fn require_setup(unavailable: Option<&str>, provisioned: bool) -> Result<(), String> {
    if let Some(reason) = unavailable {
        return Err(format!("box lane is unavailable: {reason}"));
    }
    if !provisioned {
        return Err("box sweep requires the provisioned upstream corpus".into());
    }
    Ok(())
}

#[test]
fn upstream_and_owned_cases_share_stable_unique_keys() {
    let corpus = Path::new("/corpus");
    let upstream = corpus.join("inline/a.kt");
    let first = regressions().join("multimodule/a.kt");
    let later = regressions().join("multimodule/later.kt");
    let files = join(
        corpus,
        vec![upstream.clone()],
        vec![later.clone(), first.clone()],
    )
    .unwrap();
    assert_eq!(
        files
            .iter()
            .map(|file| key(corpus, file))
            .collect::<Vec<_>>(),
        vec![
            "inline/a.kt",
            "regressions/multimodule/a.kt",
            "regressions/multimodule/later.kt"
        ]
    );
    assert!(!owned(&upstream));
    assert!(owned(&first));
}

#[test]
fn duplicate_keys_and_reserved_upstream_namespace_are_rejected() {
    let corpus = Path::new("/corpus");
    let file = corpus.join("a.kt");
    assert_eq!(
        join(corpus, vec![file.clone(), file], vec![]),
        Err("duplicate box key a.kt".into())
    );
    let reserved = corpus.join("regressions/multimodule/a.kt");
    assert_eq!(
        join(corpus, vec![reserved], vec![]),
        Err(
            "upstream box key uses reserved regressions namespace: regressions/multimodule/a.kt"
                .into()
        )
    );
}

#[test]
fn a_sweep_cannot_succeed_without_its_configured_lane_or_upstream_corpus() {
    assert_eq!(
        require_setup(Some("missing compiler"), true),
        Err("box lane is unavailable: missing compiler".into())
    );
    assert_eq!(
        require_setup(None, false),
        Err("box sweep requires the provisioned upstream corpus".into())
    );
    assert_eq!(require_setup(None, true), Ok(()));
}

#[test]
fn missing_corpus_is_not_replaced_by_owned_cases() {
    let missing = Path::new(krusty::toolchain::checkout_root()).join("tests/no-such-box-corpus");
    assert_eq!(
        discover(&missing, TestTarget::Jvm),
        Err(format!("box corpus is unavailable: {}", missing.display()))
    );
}

/// kotlinc's Wasm generators exclude the JVM-only `compileKotlinAgainstKotlin` directory, which the
/// JVM generator selects; an owned regression runs on every lane.
#[test]
fn each_lane_runs_the_cases_its_pinned_generators_select() {
    let corpus = krusty::toolchain::box_corpus_dir().expect("provisioned Kotlin corpus");
    let jvm = discover(&corpus, TestTarget::Jvm).unwrap();
    let wasm = discover(&corpus, TestTarget::WasmJs).unwrap();
    let separate = |files: &[PathBuf]| {
        files
            .iter()
            .any(|file| key(&corpus, file).starts_with("compileKotlinAgainstKotlin/"))
    };
    assert!(separate(&jvm));
    assert!(!separate(&wasm));
    let owned_cases = |files: &[PathBuf]| files.iter().filter(|file| owned(file)).count();
    assert_eq!(owned_cases(&jvm), owned_cases(&wasm));
    assert!(owned_cases(&jvm) > 0);
}

#[test]
fn upstream_generator_parser_regressions() {
    let root = Path::new(krusty::toolchain::checkout_root());
    let result = Command::new("python3")
        .args([
            "-m",
            "unittest",
            "discover",
            "-s",
            "scripts",
            "-p",
            "test_box_selection.py",
        ])
        .current_dir(root)
        .output()
        .expect("run generator parser regressions");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn owned_regressions_outside_their_kotlinc_releases_leave_the_inventory() {
    let dir = std::env::temp_dir().join(format!("krusty_kotlinc_releases_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("scratch directory");
    // Bounds name `major.minor.patch`, whatever pre-release the reference release carries.
    let target = krusty::kotlin_version::environment_release();
    let release = format!("{}.{}.{}", target.major, target.minor, target.patch);
    let next = format!("{}.{}.0", target.major, target.minor + 1);
    let write = |name: &str, header: String| {
        let file = dir.join(name);
        std::fs::write(&file, format!("{header}fun box() = \"OK\"\n")).expect("fixture");
        file
    };
    let ungated = write("ungated.kt", String::new());
    let current = write("current.kt", format!("// KOTLINC_VERSION: [{release},)\n"));
    let later = write("later.kt", format!("// KOTLINC_VERSION: {next}\n"));
    let earlier = write("earlier.kt", format!("// KOTLINC_VERSION: (,{release})\n"));
    let within = within_kotlinc_releases(vec![ungated.clone(), current.clone(), later, earlier]);
    let malformed = within_kotlinc_releases(vec![write(
        "malformed.kt",
        "// KOTLINC_VERSION: [2.5\n".to_string(),
    )]);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(within, Ok(vec![ungated, current]));
    assert!(malformed.is_err());
}
