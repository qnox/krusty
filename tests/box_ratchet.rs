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
    let git = || {
        let mut git = Command::new("git");
        git.arg("-C")
            .arg(checkout)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE");
        git
    };
    let tag = format!("refs/tags/v{version}^{{commit}}");
    let Ok(pins) = git().args(["rev-parse", "HEAD", &tag]).output() else {
        return;
    };
    let ids = String::from_utf8_lossy(&pins.stdout);
    let mut ids = ids.lines();
    let (Some(head), Some(tagged)) = (ids.next(), ids.next()) else {
        return;
    };
    if !pins.status.success() || head != tagged {
        return;
    }
    let Ok(tree) = git()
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

    fn set(paths: &[&str]) -> BTreeSet<String> {
        paths.iter().map(|path| path.to_string()).collect()
    }

    #[test]
    fn platform_and_version_are_both_part_of_the_paths() {
        let version = KotlinVersion::newest();
        assert!(failure_path(Platform::Jvm, version)
            .ends_with(format!("tests/box_expected_failures/jvm/{version}.txt")));
        assert!(
            not_applicable_path(Platform::Native, version).ends_with(format!(
                "tests/box_expected_not_applicable/native-klib/{version}.txt"
            ))
        );
        assert!(failure_path(Platform::WasmJs, version).ends_with(format!(
            "tests/box_expected_failures/wasm-js-klib/{version}.txt"
        )));
        assert!(
            not_applicable_path(Platform::WasmWasi, version).ends_with(format!(
                "tests/box_expected_not_applicable/wasm-wasi-klib/{version}.txt"
            ))
        );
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
