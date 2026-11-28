//! The quirks a shared test program needs fixed to give the JVM's answer on every platform.
//!
//! krusty reproduces each platform's kotlinc by default, so a portable program whose JVM answer
//! another platform's kotlinc does not give names the fixes it compiles under:
//! `// JVM_PLATFORM_BEHAVIOR: NameA, NameB` for platform behaviors and
//! `// FIX_KOTLINC_DEFECTS: NameA, NameB` for defects. Every krusty lane applies them, through
//! [`crate::features::LangFeatures::from_source_in_environment`]. The reference kotlinc has no
//! such flags, so they never become kotlinc arguments, and an oracle that runs a platform's kotlinc
//! against the JVM's answer skips a program that names any ([`QuirkFixes::named_by_test`]).

use super::{QuirkFixes, QuirkKind};

/// Each directive and the kind of quirk it fixes.
const DIRECTIVES: [(&str, QuirkKind); 2] = [
    ("JVM_PLATFORM_BEHAVIOR", QuirkKind::PlatformBehavior),
    ("FIX_KOTLINC_DEFECTS", QuirkKind::Defect),
];

/// The payload of `line` when it is the directive `// <name>:`.
fn payload<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    line.trim_start()
        .strip_prefix("//")?
        .trim_start()
        .strip_prefix(name)?
        .strip_prefix(':')
}

impl QuirkFixes {
    /// The quirks a test program's directives fix, or why a directive names no quirk of its kind.
    pub fn from_test_directives(src: &str) -> Result<Self, String> {
        let mut fixes = Self::NONE;
        for line in src.lines() {
            for (name, kind) in DIRECTIVES {
                let Some(payload) = payload(line, name) else {
                    continue;
                };
                let names = payload
                    .split([',', ' ', '\t'])
                    .filter(|name| !name.is_empty())
                    .collect::<Vec<_>>();
                if names.is_empty() {
                    return Err(format!("`// {name}:` names no quirk"));
                }
                let flag = kind.fix_argument().expect("a fixable kind has a flag");
                let named = Self::from_argument(&format!("{flag}={}", names.join(",")))
                    .expect("the kind's own flag is a fix argument")
                    .map_err(|error| format!("`// {name}:` {error}"))?;
                fixes = fixes.union(named);
            }
        }
        Ok(fixes)
    }

    /// Whether a test program names any quirk fix: its answer is the JVM's, which a platform's
    /// kotlinc does not give.
    pub fn named_by_test(src: &str) -> bool {
        src.lines().any(|line| {
            DIRECTIVES
                .iter()
                .any(|(name, _)| payload(line, name).is_some())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kotlin_version::Quirk;

    #[test]
    fn a_program_without_directives_fixes_nothing() {
        let source = "fun box() = \"OK\"\n";
        assert_eq!(
            QuirkFixes::from_test_directives(source),
            Ok(QuirkFixes::NONE)
        );
        assert!(!QuirkFixes::named_by_test(source));
    }

    #[test]
    fn each_directive_fixes_the_quirks_it_names() {
        let source = "// JVM_PLATFORM_BEHAVIOR: NullReceiverIsNotChecked, \
                      ArrayListAddAllGrowsBeforeReadingItsArgument\n\
                      // FIX_KOTLINC_DEFECTS: JavaRenamedBuiltinEntryOverridesJavaMember\n\
                      fun box() = \"OK\"\n";
        let fixes = QuirkFixes::from_test_directives(source).expect("each name is of its kind");
        let fixed = Quirk::ALL
            .iter()
            .copied()
            .filter(|&quirk| fixes.fixes(quirk))
            .collect::<Vec<_>>();
        assert_eq!(
            fixed,
            [
                Quirk::ArrayListAddAllGrowsBeforeReadingItsArgument,
                Quirk::NullReceiverIsNotChecked,
                Quirk::JavaRenamedBuiltinEntryOverridesJavaMember,
            ]
        );
        assert!(QuirkFixes::named_by_test(source));
    }

    #[test]
    fn a_quirk_of_the_other_kind_or_no_quirk_is_an_error() {
        let refusal = QuirkFixes::from_argument("-Xfix-kotlinc-defects=NullReceiverIsNotChecked")
            .expect("a fix argument")
            .expect_err("a platform behavior is not a defect");
        assert_eq!(
            QuirkFixes::from_test_directives("// FIX_KOTLINC_DEFECTS: NullReceiverIsNotChecked\n"),
            Err(format!("`// FIX_KOTLINC_DEFECTS:` {refusal}"))
        );
        assert_eq!(
            QuirkFixes::from_test_directives("// JVM_PLATFORM_BEHAVIOR:\n"),
            Err("`// JVM_PLATFORM_BEHAVIOR:` names no quirk".to_string())
        );
    }
}
