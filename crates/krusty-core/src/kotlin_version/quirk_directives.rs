//! The quirks a shared test program needs fixed to give the JVM's answer on every platform.
//!
//! krusty reproduces each platform's kotlinc by default, so a portable program whose JVM answer
//! another platform's kotlinc does not give names the fixes it compiles under:
//! `// JVM_PLATFORM_BEHAVIOR: NameA, NameB` for platform behaviors and
//! `// FIX_KOTLINC_DEFECTS: NameA, NameB` for defects. Every krusty lane applies them, through
//! [`crate::features::LangFeatures::from_source_in_environment`]. The reference kotlinc has no
//! such flags, so they never become kotlinc arguments, and an oracle that runs a platform's kotlinc
//! against the JVM's answer skips a program that fixes a quirk of that platform's kotlinc
//! ([`QuirkFixes::changes_answer_on`]).

use super::{KotlincPlatform, Quirk, QuirkFixes, QuirkKind};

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

/// A file-leading U+FEFF is not part of the first directive line.
fn directive_line(index: usize, line: &str) -> &str {
    if index == 0 {
        line.strip_prefix('\u{feff}').unwrap_or(line)
    } else {
        line
    }
}

/// Whether `line` is one of the quirk directives.
fn is_directive(line: &str) -> bool {
    DIRECTIVES
        .iter()
        .any(|(name, _)| payload(line, name).is_some())
}

impl QuirkFixes {
    /// The quirks a test program's directives fix, or why a directive names no quirk of its kind.
    pub fn from_test_directives(src: &str) -> Result<Self, String> {
        let mut fixes = Self::NONE;
        for (index, line) in src.lines().enumerate() {
            let line = directive_line(index, line);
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

    /// Whether a test program fixes a quirk that `platform`'s kotlinc has: its answer there is
    /// the JVM's, which that kotlinc does not give. A directive that names no quirk of its kind
    /// counts, since the program cannot compile without it.
    pub fn changes_answer_on(src: &str, platform: KotlincPlatform) -> bool {
        Self::from_test_directives(src).map_or(true, |fixes| {
            Quirk::ALL
                .iter()
                .any(|&quirk| fixes.fixes(quirk) && quirk.platforms().contains(&platform))
        })
    }

    /// `src` without its quirk directives, so a compiler reproduces every quirk, as kotlinc does.
    /// Each directive becomes an empty comment, so every other line keeps its number, as the
    /// reference compiler, which reads the directives as comments, numbers them.
    pub fn without_test_directives(src: &str) -> String {
        src.lines()
            .enumerate()
            .map(|(index, line)| {
                if is_directive(directive_line(index, line)) {
                    "//\n".to_owned()
                } else {
                    format!("{line}\n")
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLATFORMS: &[KotlincPlatform] = &[
        KotlincPlatform::Jvm,
        KotlincPlatform::Native,
        KotlincPlatform::WasmJs,
        KotlincPlatform::WasmWasi,
    ];

    #[test]
    fn a_program_without_its_directives_keeps_everything_else() {
        let src = "// JVM_PLATFORM_BEHAVIOR: NativeClassInitializesAlone\n\
                   // LANGUAGE: +CompanionBlocks\n\
                   \x20 // FIX_KOTLINC_DEFECTS: NullFunctionValueConvertsToAdapter\n\
                   fun box() = \"OK\"\n";
        let stripped = QuirkFixes::without_test_directives(src);
        assert_eq!(
            stripped,
            "//\n// LANGUAGE: +CompanionBlocks\n//\nfun box() = \"OK\"\n"
        );
        assert!(!stripped.lines().any(is_directive));
    }

    #[test]
    fn a_program_without_directives_fixes_nothing() {
        let source = "fun box() = \"OK\"\n";
        assert_eq!(
            QuirkFixes::from_test_directives(source),
            Ok(QuirkFixes::NONE)
        );
        for &platform in PLATFORMS {
            assert!(!QuirkFixes::changes_answer_on(source, platform));
        }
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
        let changed = PLATFORMS
            .iter()
            .copied()
            .filter(|&platform| QuirkFixes::changes_answer_on(source, platform))
            .collect::<Vec<_>>();
        assert_eq!(
            changed,
            [
                KotlincPlatform::Jvm,
                KotlincPlatform::Native,
                KotlincPlatform::WasmJs,
                KotlincPlatform::WasmWasi,
            ]
        );
    }

    #[test]
    fn a_program_changes_the_answer_only_where_kotlinc_has_a_quirk_it_fixes() {
        let source = "// JVM_PLATFORM_BEHAVIOR: NullCastToNonNullTypeIsClassCast\n\
                      fun box() = \"OK\"\n";
        let changed = PLATFORMS
            .iter()
            .copied()
            .filter(|&platform| QuirkFixes::changes_answer_on(source, platform))
            .collect::<Vec<_>>();
        assert_eq!(
            changed,
            [KotlincPlatform::WasmJs, KotlincPlatform::WasmWasi]
        );
        assert!(QuirkFixes::changes_answer_on(
            "// JVM_PLATFORM_BEHAVIOR: NoSuchQuirk\n",
            KotlincPlatform::Jvm
        ));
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
