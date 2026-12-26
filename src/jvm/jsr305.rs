//! `-Xjsr305`: how strictly Kotlin reads the JSR-305 type qualifiers a Java library declares
//! through nicknames and defaults (kotlinc's `Jsr305Settings`).
//!
//! The annotations kotlinc reads by identity, such as `@CheckForNull`, do not depend on it. Only
//! `strict` changes a Java type; `warn`, the default, leaves it flexible.

use crate::types::{type_name, TypeName};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReportLevel {
    Ignore,
    Warn,
    Strict,
}

impl ReportLevel {
    fn parse(text: &str) -> Option<Self> {
        match text {
            "ignore" => Some(Self::Ignore),
            "warn" => Some(Self::Warn),
            "strict" => Some(Self::Strict),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Jsr305Settings {
    global: Option<ReportLevel>,
    migration: Option<ReportLevel>,
    annotations: Vec<(TypeName, ReportLevel)>,
}

impl Jsr305Settings {
    /// Read one value of `-Xjsr305`: `ignore|warn|strict`, `under-migration:<level>` or
    /// `@<fully-qualified name>:<level>`. `false` for a value kotlinc does not define.
    pub fn accept(&mut self, value: &str) -> bool {
        // kotlinc's deprecated spelling of `strict`.
        if value == "enable" {
            self.global = Some(ReportLevel::Strict);
        } else if let Some(level) = ReportLevel::parse(value) {
            self.global = Some(level);
        } else if let Some(level) = value
            .strip_prefix("under-migration:")
            .and_then(ReportLevel::parse)
        {
            self.migration = Some(level);
        } else if let Some((name, level)) = value
            .strip_prefix('@')
            .and_then(|rule| rule.rsplit_once(':'))
            .and_then(|(name, level)| Some((name, ReportLevel::parse(level)?)))
        {
            let annotation = type_name(&name.replace('.', "/"));
            self.annotations.retain(|(other, _)| *other != annotation);
            self.annotations.push((annotation, level));
        } else {
            return false;
        }
        true
    }

    pub(crate) fn global(&self) -> ReportLevel {
        self.global.unwrap_or(ReportLevel::Warn)
    }

    /// The level `-Xjsr305=@<annotation>:<level>` states for `annotation`.
    pub(crate) fn stated(&self, annotation: TypeName) -> Option<ReportLevel> {
        self.annotations
            .iter()
            .find(|(name, _)| *name == annotation)
            .map(|&(_, level)| level)
    }

    /// The level `under-migration` states for annotations marked `@UnderMigration`.
    pub(crate) fn migration(&self) -> Option<ReportLevel> {
        self.migration.or_else(|| match self.global() {
            ReportLevel::Warn => None,
            level => Some(level),
        })
    }
}
