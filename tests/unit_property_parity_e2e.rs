//! Bytecode parity against kotlinc for properties typed `Unit`, whose accessors return the singleton.
//!
//! PLATFORM-SPECIFIC: the members' JVM signatures are what is compared. The program itself is the
//! shared one, which runs on every target.

use super::common;

const SOURCE: &str = include_str!("box_regressions/aUnitPropertyAnswersThroughItsBridge.kt");
const ACROSS_FILES: &str =
    include_str!("box_regressions/aDelegatedUnitPropertyIsReadFromAnotherFile.kt");

#[test]
fn unit_properties_match_kotlinc_bytes() {
    let differences =
        common::classes_against_kotlinc_module(&[("Channel.kt", SOURCE)]).differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn delegated_unit_properties_read_from_another_file_match_kotlinc_bytes() {
    let (files, java) =
        krusty::conformance::split_files(ACROSS_FILES).expect("the program has // FILE: blocks");
    assert!(java.is_empty());
    let files: Vec<_> = files
        .iter()
        .map(|(stem, text)| (format!("{stem}.kt"), text.as_str()))
        .collect();
    let sources: Vec<_> = files
        .iter()
        .map(|(name, text)| (name.as_str(), *text))
        .collect();
    let differences = common::classes_against_kotlinc_module(&sources).differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
