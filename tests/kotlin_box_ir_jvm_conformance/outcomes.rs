//! What a run of the JVM box lane found, by corpus key, and its JUnit report.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use super::super::box_ratchet::{self, Outcome, Platform};
use super::super::{box_byte_score, box_junit};
use super::TestResult;

/// Every case's outcome, by corpus key.
pub(super) fn by_key(
    box_dir: &Path,
    results: &[(PathBuf, TestResult, box_byte_score::CaseScore)],
) -> BTreeMap<String, Outcome> {
    let version = krusty::kotlin_version::environment_release();
    results
        .iter()
        .map(|(file, result, _)| {
            let outcome = match result {
                TestResult::Pass => Outcome::Pass,
                TestResult::Fail(_) => Outcome::Fail,
                TestResult::NotApplicable {
                    excluded_by_target: true,
                } => box_ratchet::source_exclusion(version, box_dir, file),
                TestResult::NotApplicable {
                    excluded_by_target: false,
                } => Outcome::NotApplicable,
            };
            (box_ratchet::corpus_key(box_dir, file), outcome)
        })
        .collect()
}

/// Write the lane's JUnit report, before any check of the results ends the test.
pub(super) fn report(
    box_dir: &Path,
    results: &[(PathBuf, TestResult, box_byte_score::CaseScore)],
    corpus: &BTreeSet<String>,
) {
    let version = krusty::kotlin_version::environment_release();
    let outcomes = by_key(box_dir, results);
    let expected = box_ratchet::load(Platform::Jvm, version);
    let reasons = results
        .iter()
        .filter_map(|(file, result, _)| match result {
            TestResult::Fail(reason) => {
                Some((box_ratchet::corpus_key(box_dir, file), reason.clone()))
            }
            TestResult::Pass | TestResult::NotApplicable { .. } => None,
        })
        .collect();
    box_junit::report(
        Platform::Jvm.name(),
        &box_junit::Run {
            outcomes: &outcomes,
            expected: &expected,
            mismatches: &box_ratchet::compare(&expected, &outcomes, corpus),
            reasons: &reasons,
            times: &BTreeMap::new(),
            failure_list: box_ratchet::failure_path(Platform::Jvm, version),
            not_applicable_list: box_ratchet::not_applicable_path(Platform::Jvm, version),
        },
    );
}
