//! The argument-mapping rejections a callable selection met, kept for the failure report.
//!
//! A selection that finds no applicable candidate reports a mapping failure only when every
//! candidate of the family rejects the argument list in the same way. Selection already maps each
//! candidate's arguments, so it records the failure there, with the candidate's index in the family,
//! and the report reads the record instead of mapping the family again.

use super::*;

/// The one argument-mapping failure every member candidate of a rung shares, with a candidate that
/// carries it.
pub(super) struct MemberMappingFailure {
    pub(super) failure: CallArgMappingFailure,
    pub(super) candidate: crate::libraries::FunctionInfo,
}

/// A callable family and the record its selection fills in.
pub(super) struct RecordedFamily<'a> {
    pub(super) overloads: Vec<crate::libraries::FunctionInfo>,
    pub(super) mapping: Option<&'a mut MappingRecord>,
}

impl From<Vec<crate::libraries::FunctionInfo>> for RecordedFamily<'_> {
    fn from(overloads: Vec<crate::libraries::FunctionInfo>) -> Self {
        Self {
            overloads,
            mapping: None,
        }
    }
}

/// What one selection recorded: the family indices of the candidates whose arguments it mapped, and
/// the failure of each that did not map.
#[derive(Default)]
pub(super) struct MappingRecord {
    considered: Vec<usize>,
    failures: Vec<(usize, CallArgMappingFailure, crate::libraries::FunctionInfo)>,
}

impl MappingRecord {
    pub(super) fn consider(&mut self, index: usize) {
        self.considered.push(index);
    }

    pub(super) fn reject(
        &mut self,
        index: usize,
        failure: CallArgMappingFailure,
        candidate: &crate::libraries::FunctionInfo,
    ) {
        self.failures.push((index, failure, candidate.clone()));
    }

    /// The one failure every candidate of `family` rejected the arguments with, when each
    /// considered candidate there failed to map and all of them share a mapping shape. A candidate
    /// that mapped makes the failure one of applicability instead.
    pub(super) fn unanimous_failure(
        &self,
        family: std::ops::Range<usize>,
    ) -> Option<(CallArgMappingFailure, crate::libraries::FunctionInfo)> {
        let considered = self
            .considered
            .iter()
            .filter(|index| family.contains(index))
            .count();
        let mut failures = self
            .failures
            .iter()
            .filter(|(index, ..)| family.contains(index))
            .map(|(_, failure, candidate)| (failure.clone(), candidate.clone()))
            .collect::<Vec<_>>();
        if failures.len() != considered {
            return None;
        }
        let same_mapping_shape = failures.first().is_some_and(|(_, first)| {
            failures
                .iter()
                .skip(1)
                .all(|(_, candidate)| Checker::same_argument_mapping_shape(first, candidate))
        });
        if !same_mapping_shape {
            return None;
        }
        take_unanimous_mapping_error(&mut failures)
    }
}

/// The mapping outcomes of the selection that built an extension rung, with the rung's own span of
/// the family the selection saw.
pub(super) struct RungMapping {
    record: MappingRecord,
    family: std::ops::Range<usize>,
}

impl RungMapping {
    pub(super) fn new(record: MappingRecord, family: std::ops::Range<usize>) -> Self {
        Self { record, family }
    }

    /// The failure every candidate of the rung shares, when none of them mapped the arguments.
    pub(super) fn unanimous_failure(
        &self,
    ) -> Option<(CallArgMappingFailure, crate::libraries::FunctionInfo)> {
        self.record.unanimous_failure(self.family.clone())
    }
}
