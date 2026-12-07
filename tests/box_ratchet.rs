//! Generic per-platform, exact-version box-conformance ratchet.
//!
//! A corpus path has one of three outcomes: pass (implicit), fail, or not applicable. Expected
//! failures and applicability exclusions are committed as deterministic text, so a local run and
//! CI enforce the same baseline. The platform is part of the path; one backend can neither hide nor
//! inherit another backend's backlog. A release records its inventory only where it differs from
//! the previous release's ([`krusty::kotlin_version::recorded_file`]); a release with no file of its
//! own reads its predecessor's.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use krusty::kotlin_version::KotlinVersion;

static TEMP_FILE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Jvm,
    /// Native analyzed against the Kotlin/Native stdlib KLIB; its inventories are keyed
    /// `native-klib`.
    Native,
    /// Wasm targets analyzed against their exact platform stdlib KLIBs.
    WasmJs,
    WasmWasi,
}

impl Platform {
    pub fn name(self) -> &'static str {
        match self {
            Self::Jvm => "jvm",
            Self::Native => "native-klib",
            Self::WasmJs => "wasm-js-klib",
            Self::WasmWasi => "wasm-wasi-klib",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Pass,
    Fail,
    NotApplicable,
}

impl Outcome {
    fn label(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::Fail => "fail",
            Self::NotApplicable => "not-applicable",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Baseline {
    pub failures: BTreeSet<String>,
    pub not_applicable: BTreeSet<String>,
}

const FAILURES: &str = "box_expected_failures";
const NOT_APPLICABLE: &str = "box_expected_not_applicable";

/// The expected-failure inventory `version` reads on `platform`.
pub fn failure_path(platform: Platform, version: KotlinVersion) -> PathBuf {
    read_path(FAILURES, platform.name(), version)
}

/// The not-applicable inventory `version` reads on `platform`.
pub fn not_applicable_path(platform: Platform, version: KotlinVersion) -> PathBuf {
    read_path(NOT_APPLICABLE, platform.name(), version)
}

/// The directory the repository-wide inventories live under.
fn tests_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests")
}

/// The file `version` reads under `tests/<directory>/<lane>/`: its own, or its predecessor's. A
/// release no file covers reads its own path, which does not exist.
pub fn read_path(directory: &str, lane: &str, version: KotlinVersion) -> PathBuf {
    read_path_in(&tests_root(), directory, lane, version)
}

/// [`read_path`] under `root` instead of `tests/`: a compiler plugin keeps its own inventories
/// beside its box corpus descriptor.
pub fn read_path_in(root: &Path, directory: &str, lane: &str, version: KotlinVersion) -> PathBuf {
    krusty::kotlin_version::recorded_file(version, |release| {
        own_path(root, directory, lane, release)
    })
    .unwrap_or_else(|| own_path(root, directory, lane, version))
}

fn own_path(root: &Path, directory: &str, lane: &str, version: KotlinVersion) -> PathBuf {
    root.join(directory)
        .join(lane)
        .join(format!("{version}.txt"))
}

/// Record `paths` as the inventory of `version`: in its own file, unless they are exactly what it
/// would inherit, in which case it keeps no file of its own.
pub fn record(
    directory: &str,
    lane: &str,
    version: KotlinVersion,
    paths: &BTreeSet<String>,
    rendered: &str,
) -> std::io::Result<()> {
    record_in(&tests_root(), directory, lane, version, paths, rendered)
}

/// [`record`] under `root` instead of `tests/`.
pub fn record_in(
    root: &Path,
    directory: &str,
    lane: &str,
    version: KotlinVersion,
    paths: &BTreeSet<String>,
    rendered: &str,
) -> std::io::Result<()> {
    let own = own_path(root, directory, lane, version);
    let inherited = krusty::kotlin_version::inherited_file(version, |release| {
        own_path(root, directory, lane, release)
    });
    if let Some(inherited) = inherited {
        let text = std::fs::read_to_string(&inherited)?;
        if parse(&text).as_ref() == Ok(paths) {
            return match std::fs::remove_file(&own) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                result => result,
            };
        }
    }
    write_atomic(&own, rendered)
}

pub fn load(platform: Platform, version: KotlinVersion, corpus: &Path) -> Baseline {
    let failure_list = failure_path(platform, version);
    let applicability_list = not_applicable_path(platform, version);
    let mut baseline = Baseline {
        // JVM has no failure ratchet: absence means exactly the required empty set. Every other
        // lane's failure inventory is part of its committed baseline and may never disappear
        // silently.
        failures: load_path(&failure_list, platform != Platform::Jvm),
        not_applicable: load_path(&applicability_list, true),
    };
    if platform != Platform::Jvm {
        restrict_inherited_box_paths(&mut baseline.failures, &failure_list, version, corpus);
    }
    restrict_inherited_box_paths(
        &mut baseline.not_applicable,
        &applicability_list,
        version,
        corpus,
    );
    baseline
}

/// Restrict a predecessor's box inventory to upstream sources present at `version`. Repository
/// regressions always retain their rows, including when a regression is missing from discovery.
pub fn restrict_inherited_box_paths(
    keys: &mut BTreeSet<String>,
    list: &Path,
    version: KotlinVersion,
    corpus: &Path,
) {
    let Ok(checkout) = super::box_inventory::checkout(corpus) else {
        return;
    };
    let relative_box = corpus
        .strip_prefix(checkout)
        .expect("box lies under checkout");
    let codegen = relative_box.parent().expect("box has a codegen parent");
    restrict_inherited_paths(keys, list, version, checkout, &[codegen], |key| {
        if key.starts_with("regressions/") {
            Vec::new()
        } else if krusty::conformance::is_modern_jdk_case(Path::new(key)) {
            vec![codegen.join(key)]
        } else {
            vec![relative_box.join(key)]
        }
    });
}

fn corpus_git(checkout: &Path) -> Command {
    let mut git = Command::new("git");
    git.arg("-C")
        .arg(checkout)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE");
    git
}

fn pinned_checkout(checkout: &Path, release: &str) -> bool {
    if !checkout.join(".git").exists() {
        return false;
    }
    let tag = format!("refs/tags/v{release}^{{commit}}");
    let Ok(result) = corpus_git(checkout)
        .args(["rev-parse", "HEAD", &tag])
        .output()
    else {
        return false;
    };
    let ids = String::from_utf8_lossy(&result.stdout);
    let mut ids = ids.lines();
    result.status.success()
        && ids
            .next()
            .zip(ids.next())
            .is_some_and(|(head, tagged)| head == tagged)
}

/// The source checkout that recorded an inherited inventory, when both inputs are pinned.
pub(super) fn pinned_inventory_predecessor(
    checkout: &Path,
    inventory: &Path,
    version: KotlinVersion,
) -> Option<PathBuf> {
    let release = version.to_string();
    let previous_release = inventory.file_stem()?.to_str()?;
    if previous_release == release {
        return None;
    }
    let previous = checkout.parent()?.join(previous_release);
    (pinned_checkout(checkout, &release) && pinned_checkout(&previous, previous_release))
        .then_some(previous)
}

/// The exact upstream file changed and the runner read the bytes of the current pin.
pub(super) fn pinned_input_change(
    previous: &Path,
    current: &Path,
    relative: &Path,
) -> Option<bool> {
    if !relative
        .components()
        .all(|part| matches!(part, Component::Normal(_)))
    {
        return None;
    }
    let before = pinned_source(previous, relative)?;
    let after = pinned_source(current, relative)?;
    (std::fs::read_to_string(current.join(relative)).ok()? == after).then_some(before != after)
}

/// An inherited applicability expectation describes the input in the release that recorded it.
/// Project it only where the pinned upstream input changes its own lane requirements, or where
/// the newer release adds an upstream case that its source explicitly excludes from the lane.
pub fn compare_box_sources(
    expected: &Baseline,
    outcomes: &BTreeMap<String, Outcome>,
    corpus_cases: &BTreeSet<String>,
    corpus: &Path,
    platform: Platform,
    version: KotlinVersion,
    source_outside_lane: impl Fn(&str) -> bool,
) -> Mismatches {
    let release = version.to_string();
    let Ok(checkout) = super::box_inventory::checkout(corpus) else {
        return compare(expected, outcomes, corpus_cases);
    };
    let Some(previous) =
        pinned_inventory_predecessor(checkout, &not_applicable_path(platform, version), version)
    else {
        return compare(expected, outcomes, corpus_cases);
    };
    let failure_list = failure_path(platform, version);
    let failures_owned_here =
        failure_list.file_stem().and_then(|stem| stem.to_str()) == Some(release.as_str());
    let box_relative = corpus
        .strip_prefix(checkout)
        .expect("box lies under checkout");
    let codegen = box_relative.parent().expect("box has a codegen parent");
    let Ok(tree) = corpus_git(&previous)
        .args(["ls-tree", "-r", "-z", "--name-only", "HEAD", "--"])
        .arg(codegen)
        .output()
    else {
        return compare(expected, outcomes, corpus_cases);
    };
    if !tree.status.success() || tree.stdout.is_empty() {
        return compare(expected, outcomes, corpus_cases);
    }
    let old_paths: BTreeSet<_> = tree.stdout.split(|byte| *byte == 0).collect();
    let mut projected = expected.clone();
    for (key, &outcome) in outcomes {
        let expected_outside = expected.not_applicable.contains(key);
        let expected_failure = expected.failures.contains(key);
        if outcome == Outcome::Fail
            || (outcome == Outcome::NotApplicable) == expected_outside
            || (expected_failure && (expected_outside || failures_owned_here))
            || key.starts_with("regressions/")
            || Path::new(key)
                .components()
                .any(|part| !matches!(part, Component::Normal(_)))
        {
            continue;
        }
        let relative = if krusty::conformance::is_modern_jdk_case(Path::new(key)) {
            codegen.join(key)
        } else {
            box_relative.join(key)
        };
        let Some(current_source) = pinned_source(checkout, &relative) else {
            continue;
        };
        if std::fs::read_to_string(checkout.join(&relative))
            .as_deref()
            .ok()
            != Some(current_source.as_str())
        {
            continue;
        }
        let was_outside = if old_paths.contains(relative.as_os_str().as_encoded_bytes()) {
            let Some(old_source) = pinned_source(&previous, &relative) else {
                continue;
            };
            if old_source == current_source {
                continue;
            }
            Some(source_outside_lane(&old_source))
        } else {
            None
        };
        if !scope_changed(
            expected_outside,
            expected_failure,
            outcome,
            was_outside,
            source_outside_lane(&current_source),
        ) {
            continue;
        }
        if outcome == Outcome::NotApplicable {
            projected.failures.remove(key);
            projected.not_applicable.insert(key.clone());
        } else {
            projected.not_applicable.remove(key);
        }
    }
    compare(&projected, outcomes, corpus_cases)
}

fn pinned_source(checkout: &Path, relative: &Path) -> Option<String> {
    let target = format!("HEAD:{}", relative.to_str()?);
    let output = corpus_git(checkout).args(["show", &target]).output().ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}

fn scope_changed(
    expected_outside: bool,
    expected_failure: bool,
    observed: Outcome,
    old_outside: Option<bool>,
    new_outside: bool,
) -> bool {
    match (observed, old_outside) {
        (Outcome::NotApplicable, Some(false)) => !expected_outside && new_outside,
        (Outcome::NotApplicable, None) => !expected_outside && !expected_failure && new_outside,
        (Outcome::Pass, Some(true)) => expected_outside && !expected_failure && !new_outside,
        _ => false,
    }
}

/// A release without its own inventory inherits the predecessor's outcomes for cases its exact
/// upstream tree still contains. Use the commit tree, so an incomplete sparse checkout or an
/// incomplete lane selection cannot silently drop a tracked case. The owning release still
/// checks all rows, and custom checkouts without a matching release tag keep the strict check.
pub fn restrict_inherited_paths(
    keys: &mut BTreeSet<String>,
    list: &Path,
    version: KotlinVersion,
    checkout: &Path,
    directories: &[&Path],
    upstream_paths: impl Fn(&str) -> Vec<PathBuf>,
) {
    if keys.is_empty()
        || list.file_stem().and_then(|stem| stem.to_str()) == Some(&version.to_string())
    {
        return;
    }
    if !checkout.join(".git").exists() {
        return;
    }
    if !pinned_checkout(checkout, &version.to_string()) {
        return;
    }
    let Ok(tree) = corpus_git(checkout)
        .args(["ls-tree", "-r", "-z", "--name-only", "HEAD", "--"])
        .args(directories)
        .output()
    else {
        return;
    };
    if !tree.status.success() || tree.stdout.is_empty() {
        return;
    }
    let tracked: BTreeSet<_> = tree.stdout.split(|byte| *byte == 0).collect();
    keys.retain(|key| {
        if Path::new(key)
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
        {
            return true;
        }
        let paths = upstream_paths(key);
        paths.is_empty()
            || paths.iter().any(|path| {
                tracked.contains(path.as_os_str().as_encoded_bytes())
                    || !matches!(checkout.join(path).try_exists(), Ok(false))
            })
    });
}

pub fn load_path(path: &Path, required: bool) -> BTreeSet<String> {
    match std::fs::read_to_string(path) {
        Ok(text) => parse(&text)
            .unwrap_or_else(|error| panic!("invalid box expectation {}: {error}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound && !required => BTreeSet::new(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            panic!("required box expectation is missing: {}", path.display())
        }
        Err(error) => panic!("failed to read {}: {error}", path.display()),
    }
}

pub fn parse(text: &str) -> Result<BTreeSet<String>, String> {
    let mut paths = BTreeSet::new();
    for (line_number, line) in text.lines().enumerate() {
        let path = line.trim();
        if path.is_empty() || path.starts_with('#') {
            continue;
        }
        if !paths.insert(path.to_owned()) {
            return Err(format!(
                "duplicate path on line {}: {path}",
                line_number + 1
            ));
        }
    }
    Ok(paths)
}

pub fn render_failures(
    platform: Platform,
    version: KotlinVersion,
    paths: &BTreeSet<String>,
) -> String {
    render(platform, version, "fail", paths)
}

pub fn render_not_applicable(
    platform: Platform,
    version: KotlinVersion,
    paths: &BTreeSet<String>,
) -> String {
    render(platform, version, "be not-applicable", paths)
}

fn render(
    platform: Platform,
    version: KotlinVersion,
    expected: &str,
    paths: &BTreeSet<String>,
) -> String {
    let mut text = format!(
        "# Kotlin {version} codegen/box files expected to {expected} on {}, relative to\n\
         # compiler/testData/codegen/box. Later releases with no file of their own read this one.\n\
         # Owned fixtures use regressions/<path relative to tests/box_regressions>.\n\
         # Regenerate both exact inventories with KRUSTY_BLESS_BOX_EXPECTATIONS=1 on a full local\n\
         # {} run. The lists only shrink.\n",
        platform.name(),
        platform.name(),
    );
    for path in paths {
        text.push_str(path);
        text.push('\n');
    }
    text
}

pub fn bless_requested(value: Option<&str>) -> Result<bool, String> {
    match value {
        None => Ok(false),
        Some("1") => Ok(true),
        Some(value) => Err(format!(
            "KRUSTY_BLESS_BOX_EXPECTATIONS must be exactly 1 when set, got {value:?}"
        )),
    }
}

pub fn write(
    platform: Platform,
    version: KotlinVersion,
    outcomes: &BTreeMap<String, Outcome>,
) -> std::io::Result<()> {
    let failures = outcomes
        .iter()
        .filter(|(_, outcome)| **outcome == Outcome::Fail)
        .map(|(path, _)| path.clone())
        .collect();
    let not_applicable = outcomes
        .iter()
        .filter(|(_, outcome)| **outcome == Outcome::NotApplicable)
        .map(|(path, _)| path.clone())
        .collect();
    record(
        FAILURES,
        platform.name(),
        version,
        &failures,
        &render_failures(platform, version, &failures),
    )?;
    record(
        NOT_APPLICABLE,
        platform.name(),
        version,
        &not_applicable,
        &render_not_applicable(platform, version, &not_applicable),
    )
}

pub fn write_not_applicable(
    platform: Platform,
    version: KotlinVersion,
    paths: &BTreeSet<String>,
) -> std::io::Result<()> {
    record(
        NOT_APPLICABLE,
        platform.name(),
        version,
        paths,
        &render_not_applicable(platform, version, paths),
    )
}

/// Replace one inventory without exposing a truncated or partially written tracked file.
pub fn write_atomic(path: &Path, contents: &str) -> std::io::Result<()> {
    let parent = path.parent().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "manifest has no parent")
    })?;
    std::fs::create_dir_all(parent)?;
    let leaf = path.file_name().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "manifest has no file name",
        )
    })?;
    let mut attempt = 0_u8;
    loop {
        let sequence = TEMP_FILE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let temporary = parent.join(format!(
            ".{}.{}.{}.tmp",
            leaf.to_string_lossy(),
            std::process::id(),
            sequence
        ));
        let opened = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary);
        let mut file = match opened {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists && attempt < 8 => {
                attempt += 1;
                continue;
            }
            Err(error) => return Err(error),
        };
        let result = (|| {
            file.write_all(contents.as_bytes())?;
            file.sync_all()?;
            drop(file);
            std::fs::rename(&temporary, path)
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
        return result;
    }
}

/// The subject a lane's expectation mismatches are reported under, in place of a corpus file.
pub fn expectations_subject(platform: Platform) -> PathBuf {
    PathBuf::from(format!("<{} box expectations>", platform.name()))
}

/// One failed subject as every box lane prints it. The merge queue's autoheal recipes read these
/// lines, so each lane reports through this one format.
pub fn failed_line(subject: &Path, reason: &str) -> String {
    format!("FAILED {}: {reason}", subject.display())
}

pub fn corpus_key(box_dir: &Path, file: &Path) -> String {
    super::box_inventory::key(box_dir, file)
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Mismatches {
    pub outcome_changes: Vec<String>,
    /// Exact scheduled keys whose actual failure differs from the committed outcome.
    pub unexpected_failures: BTreeSet<String>,
    pub overlapping: Vec<String>,
    pub unknown: Vec<String>,
}

impl Mismatches {
    pub fn is_empty(&self) -> bool {
        self.outcome_changes.is_empty() && self.overlapping.is_empty() && self.unknown.is_empty()
    }

    pub fn report(&self, platform: Platform, version: KotlinVersion) -> String {
        let mut text = String::new();
        for (title, entries) in [
            ("outcome changed", &self.outcome_changes),
            (
                "is listed as both failure and not-applicable",
                &self.overlapping,
            ),
            ("is listed but absent from the corpus", &self.unknown),
        ] {
            if entries.is_empty() {
                continue;
            }
            let _ = writeln!(text, "{} file(s) {title}:", entries.len());
            for entry in entries {
                let _ = writeln!(text, "  {entry}");
            }
        }
        let _ = write!(
            text,
            "{} box conformance disagrees with {} and {}; update them from one full local run with \
             KRUSTY_BLESS_BOX_EXPECTATIONS=1",
            platform.name(),
            failure_path(platform, version).display(),
            not_applicable_path(platform, version).display(),
        );
        text
    }
}

/// Compare scheduled paths only, while validating committed entries against the complete corpus.
pub fn compare(
    expected: &Baseline,
    outcomes: &BTreeMap<String, Outcome>,
    corpus: &BTreeSet<String>,
) -> Mismatches {
    let mut mismatches = Mismatches::default();
    for (path, actual) in outcomes {
        let expected_outcome = if expected.failures.contains(path) {
            Outcome::Fail
        } else if expected.not_applicable.contains(path) {
            Outcome::NotApplicable
        } else {
            Outcome::Pass
        };
        if *actual != expected_outcome {
            if *actual == Outcome::Fail {
                mismatches.unexpected_failures.insert(path.clone());
            }
            mismatches.outcome_changes.push(format!(
                "{path}: expected {}, got {}",
                expected_outcome.label(),
                actual.label()
            ));
        }
    }
    mismatches.overlapping = expected
        .failures
        .intersection(&expected.not_applicable)
        .cloned()
        .collect();
    mismatches.unknown = expected
        .failures
        .union(&expected.not_applicable)
        .filter(|path| !corpus.contains(*path))
        .cloned()
        .collect();
    mismatches
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inherited_scope_changes_preserve_compiler_failures_and_exact_case_requirements() {
        assert!(scope_changed(
            false,
            false,
            Outcome::NotApplicable,
            None,
            true
        ));
        assert!(scope_changed(
            false,
            true,
            Outcome::NotApplicable,
            Some(false),
            true
        ));
        assert!(scope_changed(true, false, Outcome::Pass, Some(true), false));
        assert!(!scope_changed(
            false,
            true,
            Outcome::NotApplicable,
            None,
            true
        ));
        assert!(!scope_changed(
            false,
            false,
            Outcome::NotApplicable,
            Some(false),
            false
        ));
        assert!(!scope_changed(
            true,
            false,
            Outcome::Pass,
            Some(false),
            false
        ));
        assert!(!scope_changed(
            true,
            false,
            Outcome::Fail,
            Some(true),
            false
        ));
    }

    #[test]
    fn only_a_pinned_upstream_removal_can_disappear_from_an_inherited_inventory() {
        let version = KotlinVersion::newest();
        let checkout = std::env::temp_dir().join(format!(
            "krusty-inherited-corpus-{}-{}",
            std::process::id(),
            TEMP_FILE_SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        let directory = Path::new("cases");
        std::fs::create_dir_all(checkout.join(directory)).unwrap();
        std::fs::write(checkout.join("cases/retained.kt"), "").unwrap();
        let git = |args: &[&str]| {
            let result = Command::new("git")
                .arg("-C")
                .arg(&checkout)
                .env_remove("GIT_DIR")
                .env_remove("GIT_WORK_TREE")
                .args(args)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
        };
        git(&["init"]);
        git(&["add", "cases"]);
        git(&[
            "-c",
            "user.name=Tests",
            "-c",
            "user.email=tests@example.test",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "Pinned corpus",
        ]);
        git(&["tag", &format!("v{version}")]);
        // A missing working-tree file is still in the pin and must reach the ordinary checks.
        std::fs::remove_file(checkout.join("cases/retained.kt")).unwrap();
        let expected = set(&["retained.kt", "removed.kt", "regressions/missing.kt"]);
        let restrict = |keys: &mut BTreeSet<String>, list: &Path| {
            restrict_inherited_paths(keys, list, version, &checkout, &[directory], |key| {
                if key.starts_with("regressions/") {
                    Vec::new()
                } else {
                    vec![directory.join(key)]
                }
            });
        };
        let mut own = expected.clone();
        restrict(&mut own, Path::new(&format!("{version}.txt")));
        assert_eq!(own, expected);
        let mut inherited = expected;
        restrict(&mut inherited, Path::new("previous.txt"));
        assert_eq!(inherited, set(&["retained.kt", "regressions/missing.kt"]));
        std::fs::remove_dir_all(checkout).unwrap();
    }

    fn set(paths: &[&str]) -> BTreeSet<String> {
        paths.iter().map(|path| path.to_string()).collect()
    }

    #[test]
    fn each_lane_inherits_only_its_own_recorded_inventory() {
        let version = KotlinVersion::newest();
        let later = KotlinVersion::new(version.major, version.minor, version.patch + 1);
        let root = crate::common::scratch_dir().expect("create an inventory fixture");
        let native = own_path(&root, FAILURES, Platform::Native.name(), version);
        std::fs::create_dir_all(native.parent().unwrap()).unwrap();
        std::fs::write(&native, "casts/knownFailure.kt\n").unwrap();

        assert_eq!(
            read_path_in(&root, FAILURES, Platform::Native.name(), version),
            native
        );
        assert_eq!(
            read_path_in(&root, FAILURES, Platform::Native.name(), later),
            native
        );
        assert_eq!(
            read_path_in(&root, FAILURES, Platform::WasmJs.name(), later),
            own_path(&root, FAILURES, Platform::WasmJs.name(), later)
        );
        assert_eq!(
            read_path_in(&root, NOT_APPLICABLE, Platform::Native.name(), later),
            own_path(&root, NOT_APPLICABLE, Platform::Native.name(), later)
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn every_outcome_transition_is_reported() {
        let expected = Baseline {
            failures: set(&["fail-to-pass.kt", "fail-to-na.kt"]),
            not_applicable: set(&["na-to-pass.kt", "na-to-fail.kt"]),
        };
        let outcomes = BTreeMap::from([
            ("pass-to-fail.kt".into(), Outcome::Fail),
            ("pass-to-na.kt".into(), Outcome::NotApplicable),
            ("fail-to-pass.kt".into(), Outcome::Pass),
            ("fail-to-na.kt".into(), Outcome::NotApplicable),
            ("na-to-pass.kt".into(), Outcome::Pass),
            ("na-to-fail.kt".into(), Outcome::Fail),
        ]);
        let corpus = outcomes.keys().cloned().collect();
        assert_eq!(
            compare(&expected, &outcomes, &corpus).outcome_changes,
            [
                "fail-to-na.kt: expected fail, got not-applicable",
                "fail-to-pass.kt: expected fail, got pass",
                "na-to-fail.kt: expected not-applicable, got fail",
                "na-to-pass.kt: expected not-applicable, got pass",
                "pass-to-fail.kt: expected pass, got fail",
                "pass-to-na.kt: expected pass, got not-applicable",
            ]
        );
    }

    #[test]
    fn a_matching_focused_selection_does_not_judge_unselected_cases() {
        let expected = Baseline {
            failures: set(&["other-failure.kt"]),
            not_applicable: set(&["other-na.kt"]),
        };
        let outcomes = BTreeMap::from([("mine.kt".into(), Outcome::Pass)]);
        let corpus = set(&["mine.kt", "other-failure.kt", "other-na.kt"]);
        assert_eq!(
            compare(&expected, &outcomes, &corpus),
            Mismatches::default()
        );
    }

    #[test]
    fn rendered_inventory_is_sorted_and_round_trips() {
        let paths = set(&["b/two.kt", "a/one.kt"]);
        let text = render_failures(Platform::Native, KotlinVersion::newest(), &paths);
        assert_eq!(parse(&text), Ok(paths));
        assert!(text.find("a/one.kt").unwrap() < text.find("b/two.kt").unwrap());
    }

    #[test]
    fn malformed_and_stale_baselines_have_an_exact_report() {
        let version = KotlinVersion::newest();
        let expected = Baseline {
            failures: set(&["both.kt", "deleted.kt"]),
            not_applicable: set(&["both.kt"]),
        };
        let mismatches = compare(&expected, &BTreeMap::new(), &set(&["both.kt"]));
        assert_eq!(
            mismatches.report(Platform::Native, version),
            format!(
                "1 file(s) is listed as both failure and not-applicable:\n  both.kt\n\
                 1 file(s) is listed but absent from the corpus:\n  deleted.kt\n\
                 native-klib box conformance disagrees with {} and {}; update them from one full local run with \
                 KRUSTY_BLESS_BOX_EXPECTATIONS=1",
                failure_path(Platform::Native, version).display(),
                not_applicable_path(Platform::Native, version).display(),
            )
        );
    }

    #[test]
    fn an_expectation_mismatch_is_reported_as_a_failed_line_of_its_lane() {
        let version = KotlinVersion::newest();
        let expected = Baseline {
            failures: BTreeSet::new(),
            not_applicable: set(&["na-to-pass.kt"]),
        };
        let outcomes = BTreeMap::from([("na-to-pass.kt".into(), Outcome::Pass)]);
        let corpus = outcomes.keys().cloned().collect();
        let mismatches = compare(&expected, &outcomes, &corpus);
        assert_eq!(
            failed_line(
                &expectations_subject(Platform::Jvm),
                &mismatches.report(Platform::Jvm, version)
            ),
            format!(
                "FAILED <jvm box expectations>: 1 file(s) outcome changed:\n  na-to-pass.kt: expected \
                 not-applicable, got pass\njvm box conformance disagrees with {} and {}; update them \
                 from one full local run with KRUSTY_BLESS_BOX_EXPECTATIONS=1",
                failure_path(Platform::Jvm, version).display(),
                not_applicable_path(Platform::Jvm, version).display(),
            )
        );
    }

    #[test]
    fn duplicate_paths_are_rejected() {
        assert_eq!(
            parse("a/one.kt\na/one.kt\n"),
            Err("duplicate path on line 2: a/one.kt".into())
        );
    }

    #[test]
    fn blessing_requires_the_exact_opt_in_value() {
        assert_eq!(bless_requested(None), Ok(false));
        assert_eq!(bless_requested(Some("1")), Ok(true));
        assert_eq!(
            bless_requested(Some("false")),
            Err("KRUSTY_BLESS_BOX_EXPECTATIONS must be exactly 1 when set, got \"false\"".into())
        );
    }

    #[test]
    fn a_required_inventory_fails_when_missing_but_an_optional_one_is_empty() {
        let missing = std::env::temp_dir().join(format!(
            "krusty-missing-box-ratchet-{}-{}",
            std::process::id(),
            TEMP_FILE_SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        let failure = std::panic::catch_unwind(|| load_path(&missing, true));
        assert!(
            failure.is_err(),
            "an ordinary lane requires its committed inventory"
        );
        assert_eq!(load_path(&missing, false), BTreeSet::new());
    }
}
