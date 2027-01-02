//! JUnit reports of the corpus lanes: one test case per corpus case.
//!
//! A lane is a single libtest test over the whole corpus, so libtest's own report could only say that
//! the lane failed. With `KRUSTY_TEST_REPORTS=<directory>` a lane also writes `box-<lane>.xml` there,
//! next to the reports `scripts/quiet-test-binary.sh` makes of ordinary test binaries. The other
//! corpus lanes write `corpus-<lane>.xml` ([`report_rows`]), which has only the cases that failed.
//!
//! A case whose outcome differs from the committed inventories has failed. Its message says what was
//! expected and what happened and, for a stale row, which list to remove the case from. The merge
//! queue's autoheal recipes read that message. A known failure and a case outside the lane's
//! applicability are skipped, with the reason.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use quick_junit::{NonSuccessKind, Report, TestCase, TestCaseStatus, TestSuite};

use super::box_byte_ratchet::Drift;
use super::box_ratchet::{Baseline, Mismatches, Outcome};

/// What a run knows about its cases, by corpus key.
pub struct Run<'a> {
    pub outcomes: &'a BTreeMap<String, Outcome>,
    pub expected: &'a Baseline,
    pub mismatches: &'a Mismatches,
    /// Why a case did not pass.
    pub reasons: &'a BTreeMap<String, String>,
    pub times: &'a BTreeMap<String, Duration>,
    pub failure_list: PathBuf,
    pub not_applicable_list: PathBuf,
}

/// Where reports go, when they are asked for.
fn directory() -> Option<PathBuf> {
    std::env::var_os("KRUSTY_TEST_REPORTS")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

/// Whether this run writes reports.
pub fn requested() -> bool {
    directory().is_some()
}

fn failed(kind: &str, message: String, detail: Option<&String>) -> TestCaseStatus {
    let mut status = TestCaseStatus::non_success(NonSuccessKind::Failure);
    status.set_type(kind).set_message(message);
    if let Some(detail) = detail {
        status.set_description(detail.as_str());
    }
    status
}

/// A list's path as the repository names it.
fn listed(path: &Path) -> String {
    path.strip_prefix(krusty::toolchain::checkout_root())
        .unwrap_or(path)
        .display()
        .to_string()
}

fn suite(lane: &str, run: &Run) -> TestSuite {
    let mut suite = TestSuite::new(format!("{lane} box"));
    let changes: BTreeMap<&str, &str> = run
        .mismatches
        .outcome_changes
        .iter()
        .filter_map(|change| change.rsplit_once(": "))
        .collect();
    let mut add = |key: &str, status: TestCaseStatus| {
        let mut case = TestCase::new(key, status);
        case.set_classname(format!("{lane} box"));
        if let Some(time) = run.times.get(key) {
            case.set_time(*time);
        }
        suite.add_test_case(case);
    };
    for (key, outcome) in run.outcomes {
        let reason = run.reasons.get(key);
        let status = if let Some(change) = changes.get(key.as_str()) {
            let stale = match outcome {
                Outcome::Fail => None,
                _ if run.expected.failures.contains(key) => Some(&run.failure_list),
                _ if run.expected.not_applicable.contains(key) => Some(&run.not_applicable_list),
                _ => None,
            };
            match stale {
                Some(list) => failed(
                    "stale-expectation",
                    format!("{change}; remove it from {}", listed(list)),
                    reason,
                ),
                None => failed("outcome-changed", change.to_string(), reason),
            }
        } else {
            let skipped = |what: &str| {
                let mut status = TestCaseStatus::skipped();
                status.set_message(match reason {
                    Some(reason) => format!("{what}: {reason}"),
                    None => what.to_string(),
                });
                status
            };
            match outcome {
                Outcome::Pass => TestCaseStatus::success(),
                Outcome::Fail => skipped("known failure"),
                Outcome::NotApplicable | Outcome::SourceExcluded { .. } => {
                    skipped("not applicable")
                }
            }
        };
        add(key, status);
    }
    for (keys, message) in [
        (
            &run.mismatches.overlapping,
            "listed as both failure and not-applicable",
        ),
        (&run.mismatches.unknown, "listed but absent from the corpus"),
    ] {
        for key in keys {
            add(
                key,
                failed("invalid-expectation", message.to_string(), None),
            );
        }
    }
    suite
}

/// The byte-identity ratchet's drift: a case per row that changed.
fn byte_suite(lane: &str, drift: &Drift, list: &Path, own: bool) -> TestSuite {
    let mut suite = TestSuite::new(format!("{lane} byte identity"));
    let mut add = |key: &str, status: TestCaseStatus| {
        let mut case = TestCase::new(key, status);
        case.set_classname(format!("{lane} byte identity"));
        suite.add_test_case(case);
    };
    for key in &drift.newly_divergent {
        add(
            key,
            failed(
                "outcome-changed",
                "expected byte-identical, got different bytes".to_string(),
                None,
            ),
        );
    }
    for key in &drift.now_identical {
        let change = "expected different bytes, got byte-identical";
        add(
            key,
            if own {
                failed(
                    "stale-expectation",
                    format!("{change}; remove it from {}", listed(list)),
                    None,
                )
            } else {
                failed(
                    "outcome-changed",
                    format!("{change}; the list is inherited, so remove it by hand"),
                    None,
                )
            },
        );
    }
    suite
}

/// The rows of a lane that names each case it rejects as `<key>: <what is wrong>`: a case per row,
/// whose message is the row's first line without the key and whose text is the lines after it.
fn row_suite(lane: &str, rows: &[impl AsRef<str>]) -> TestSuite {
    let mut suite = TestSuite::new(lane);
    for row in rows {
        let row = row.as_ref();
        let (key, what) = row.split_once(": ").unwrap_or((row, "failed"));
        let (message, detail) = match what.split_once('\n') {
            Some((message, detail)) => (message, Some(detail.to_string())),
            None => (what, None),
        };
        let status = failed("expectation-mismatch", message.to_string(), detail.as_ref());
        let mut case = TestCase::new(key, status);
        case.set_classname(lane);
        suite.add_test_case(case);
    }
    suite
}

fn write(directory: &Path, name: &str, suite: TestSuite) {
    let mut report = Report::new(name);
    report.add_test_suite(suite);
    let path = directory.join(format!("{name}.xml"));
    std::fs::create_dir_all(directory)
        .and_then(|()| {
            let xml = report.to_string().map_err(std::io::Error::other)?;
            std::fs::write(&path, xml)
        })
        .unwrap_or_else(|error| panic!("failed to write {}: {error}", path.display()));
}

/// Write the lane's report when reports are asked for.
pub fn report(lane: &str, run: &Run) {
    if let Some(directory) = directory() {
        write(&directory, &format!("box-{lane}"), suite(lane, run));
    }
}

/// Write the byte-identity report when reports are asked for.
pub fn report_bytes(lane: &str, drift: &Drift, list: &Path, own: bool) {
    if let Some(directory) = directory() {
        write(
            &directory,
            &format!("box-{lane}-bytes"),
            byte_suite(lane, drift, list, own),
        );
    }
}

/// Write the report of a lane whose one test prints a row per rejected case, when reports are asked
/// for. Call it before the assertion that ends the test: libtest's report has all rows in one text,
/// after the lane's totals, where no reader finds the case.
pub fn report_rows(lane: &str, rows: &[impl AsRef<str>]) {
    if let Some(directory) = directory() {
        let name = format!("corpus-{}", lane.replace(' ', "-"));
        write(&directory, &name, row_suite(lane, rows));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::box_ratchet;
    use std::collections::BTreeSet;

    fn set(keys: &[&str]) -> BTreeSet<String> {
        keys.iter().map(|key| key.to_string()).collect()
    }

    fn xml(suite: TestSuite) -> String {
        let mut report = Report::new("r");
        report.add_test_suite(suite);
        report.to_string().expect("a report serializes")
    }

    #[test]
    fn every_case_is_a_test_case_that_says_what_changed() {
        let expected = Baseline {
            failures: set(&["now-passes.kt", "still-fails.kt", "gone.kt"]),
            not_applicable: set(&["now-applies.kt"]),
        };
        let outcomes = BTreeMap::from([
            ("breaks.kt".to_string(), Outcome::Fail),
            ("now-applies.kt".to_string(), Outcome::Pass),
            ("now-passes.kt".to_string(), Outcome::Pass),
            ("passes.kt".to_string(), Outcome::Pass),
            ("still-fails.kt".to_string(), Outcome::Fail),
        ]);
        let corpus = outcomes.keys().cloned().collect();
        let mismatches = box_ratchet::compare(&expected, &outcomes, &corpus);
        let root = Path::new(krusty::toolchain::checkout_root());
        let report = xml(suite(
            "native",
            &Run {
                outcomes: &outcomes,
                expected: &expected,
                mismatches: &mismatches,
                reasons: &BTreeMap::from([
                    (
                        "breaks.kt".to_string(),
                        "expected <OK>\ngot Fail".to_string(),
                    ),
                    ("still-fails.kt".to_string(), "declined".to_string()),
                ]),
                times: &BTreeMap::from([("passes.kt".to_string(), Duration::from_millis(1500))]),
                failure_list: root.join("tests/box_expected_failures/native/2.5.0.txt"),
                not_applicable_list: root
                    .join("tests/box_expected_not_applicable/native/2.5.0.txt"),
            },
        ));
        assert_eq!(
            report,
            r#"<?xml version="1.0" encoding="UTF-8"?>
<testsuites name="r" tests="6" skipped="1" failures="4" errors="0">
    <testsuite name="native box" tests="6" skipped="1" errors="0" failures="4">
        <testcase name="breaks.kt" classname="native box">
            <failure message="expected pass, got fail" type="outcome-changed">expected &lt;OK&gt;
got Fail</failure>
        </testcase>
        <testcase name="now-applies.kt" classname="native box">
            <failure message="expected not-applicable, got pass; remove it from tests/box_expected_not_applicable/native/2.5.0.txt" type="stale-expectation"/>
        </testcase>
        <testcase name="now-passes.kt" classname="native box">
            <failure message="expected fail, got pass; remove it from tests/box_expected_failures/native/2.5.0.txt" type="stale-expectation"/>
        </testcase>
        <testcase name="passes.kt" classname="native box" time="1.500"/>
        <testcase name="still-fails.kt" classname="native box">
            <skipped message="known failure: declined"/>
        </testcase>
        <testcase name="gone.kt" classname="native box">
            <failure message="listed but absent from the corpus" type="invalid-expectation"/>
        </testcase>
    </testsuite>
</testsuites>
"#
        );
    }

    #[test]
    fn a_stale_byte_row_names_its_list_only_when_the_release_owns_it() {
        let drift = Drift {
            newly_divergent: set(&["a.kt"]),
            now_identical: set(&["b.kt"]),
        };
        let list = Path::new(krusty::toolchain::checkout_root())
            .join("tests/box_byte_non_identical/jvm/2.4.21.txt");
        let messages = |own| {
            xml(byte_suite("jvm", &drift, &list, own))
                .lines()
                .filter_map(|line| line.trim().strip_prefix("<failure message=\""))
                .map(|line| line.split('"').next().unwrap_or(line).to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            messages(true),
            [
                "expected byte-identical, got different bytes",
                "expected different bytes, got byte-identical; remove it from \
                 tests/box_byte_non_identical/jvm/2.4.21.txt"
            ]
        );
        assert_eq!(
            messages(false),
            [
                "expected byte-identical, got different bytes",
                "expected different bytes, got byte-identical; the list is inherited, so remove it by hand"
            ]
        );
    }

    #[test]
    fn a_rejected_row_is_a_test_case_named_by_its_corpus_key() {
        let rows = [
            "tests/a.kt: krusty's diagnostics newly differ from kotlinc's: misses A",
            "b.args: newly fails: output differs:\n-one: 1\n+two: 2",
            "no key",
        ];
        assert_eq!(
            xml(row_suite("diagnostics ledger", &rows)),
            r#"<?xml version="1.0" encoding="UTF-8"?>
<testsuites name="r" tests="3" skipped="0" failures="3" errors="0">
    <testsuite name="diagnostics ledger" tests="3" skipped="0" errors="0" failures="3">
        <testcase name="tests/a.kt" classname="diagnostics ledger">
            <failure message="krusty&apos;s diagnostics newly differ from kotlinc&apos;s: misses A" type="expectation-mismatch"/>
        </testcase>
        <testcase name="b.args" classname="diagnostics ledger">
            <failure message="newly fails: output differs:" type="expectation-mismatch">-one: 1
+two: 2</failure>
        </testcase>
        <testcase name="no key" classname="diagnostics ledger">
            <failure message="failed" type="expectation-mismatch"/>
        </testcase>
    </testsuite>
</testsuites>
"#
        );
    }
}
