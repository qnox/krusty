//! What krusty does with each kotlinc argument. Every argument of every supported release has
//! exactly one disposition (`every_kotlinc_argument_has_one_disposition`), so a new release's
//! arguments cannot reach users unclassified, and [`UNSUPPORTED`] is the complete list of kotlinc
//! arguments krusty does not implement yet.

/// krusty's handling of one kotlinc argument.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Disposition {
    /// `cli` reads the value and acts on it.
    Applied,
    /// Accepted with no action because krusty already behaves as the argument requests. Each entry
    /// has a test comparing krusty's output with kotlinc's under the argument
    /// (`tests/inert_kotlinc_arguments_e2e.rs`).
    Inert,
    /// Refused: the compilation stops before emitting anything. Each entry is a conformance gap
    /// that moves to `Applied` or `Inert` once krusty models it, with a test comparing kotlinc.
    Unsupported,
}

/// The arguments `cli` applies, by canonical name.
pub const APPLIED: &[&str] = &[
    "-P",
    "-Werror",
    "-X",
    "-XXLanguage",
    "-XXexplicit-return-types",
    "-Xallow-no-source-files",
    "-Xcompiler-plugin",
    "-Xcompiler-plugin-order",
    "-Xconsistent-data-class-copy-visibility",
    "-Xassertions",
    "-Xcontext-parameters",
    "-Xexplicit-api",
    "-Xexplicit-backing-fields",
    "-Xfragment-dependency",
    "-Xfragment-friend-dependency",
    "-Xfragment-refines",
    "-Xfragment-sources",
    "-Xfragments",
    "-Xfriend-paths",
    "-Xfull-value-classes",
    "-Xjdk-release",
    "-Xjvm-default",
    "-Xjvm-enable-preview",
    "-Xlambdas",
    "-Xmetadata-version",
    "-Xmulti-platform",
    "-Xmulti-dollar-interpolation",
    "-Xname-based-destructuring",
    "-Xnested-type-aliases",
    "-Xno-call-assertions",
    "-Xno-param-assertions",
    "-Xno-receiver-assertions",
    "-Xplugin",
    "-Xrender-internal-diagnostic-names",
    "-Xreport-all-warnings",
    "-Xreturn-value-checker",
    "-Xsam-conversions",
    "-Xseparate-kmp-compilation",
    "-Xstring-concat",
    "-Xsuppress-version-warnings",
    "-Xuse-inline-scopes-numbers",
    "-Xwarning-level",
    "-Xwhen-expressions",
    "-api-version",
    "-classpath",
    "-d",
    "-help",
    "-java-parameters",
    "-jdk-home",
    "-jvm-default",
    "-jvm-target",
    "-language-version",
    "-module-name",
    "-no-jdk",
    "-no-reflect",
    "-no-stdlib",
    "-nowarn",
    "-opt-in",
    "-progressive",
    "-version",
];

/// The arguments krusty accepts without acting on them, by canonical name.
pub const INERT: &[&str] = &[
    // This flag only lifts kotlinc's check that the JVM it runs on is at least 17. krusty does not
    // run that check, so it already compiles as kotlinc does under the flag.
    "-Xallow-pre-17-runtime-jdk",
    // krusty does not reserve the `kotlin` package, so it already compiles declarations there as
    // kotlinc does once this argument lifts the reservation.
    "-Xallow-kotlin-package",
    // krusty reads class files without checking whether an unstable compiler (`-Xabi-stability`)
    // wrote them, so it already compiles as kotlinc does once this argument lifts that check.
    "-Xallow-unstable-dependencies",
    // krusty does not warn that expect/actual classes are Beta, so it already reports what kotlinc
    // reports once this argument silences that warning.
    "-Xexpect-actual-classes",
    // krusty does not warn about a `@Suppress` naming an error diagnostic, so it already reports
    // what kotlinc reports once this argument silences that warning.
    "-Xdont-warn-on-error-suppression",
    // krusty reads class files without checking their metadata version or pre-release flag, so it
    // already compiles as kotlinc does once these checks are off.
    "-Xskip-metadata-version-check",
    "-Xskip-prerelease-check",
];

/// The kotlinc arguments krusty refuses, by canonical name.
pub const UNSUPPORTED: &[&str] = &[
    "-Wextra",
    "-XXdebug-level-compiler-checks",
    "-XXdump-model",
    "-XXlenient-mode",
    "-Xabi-stability",
    "-Xadd-modules",
    "-Xallow-any-scripts-in-source-roots",
    "-Xallow-condition-implies-returns-contracts",
    "-Xallow-contracts-on-more-functions",
    "-Xallow-holdsin-contract",
    // This flag only lifts kotlinc's check that its own JVM is at least 17. krusty does not
    // run that check, so the flag is inert. It stays refused: the inert-argument harness needs
    // kotlinc to reject a compilation that omits the flag, and a JDK that is already 17 or newer
    // does not.
    "-Xallow-pre-17-runtime-jdk",
    "-Xallow-reified-type-in-catch",
    "-Xallow-returns-result-of",
    "-Xannotation-default-target",
    "-Xannotation-target-all",
    "-Xannotations-in-metadata",
    "-Xbackend-threads",
    "-Xbuild-file",
    "-Xcallable-references-to-contextual",
    "-Xcheck-phase-conditions",
    "-Xcollection-literals",
    "-Xcommon-fragments-metadata-destination",
    "-Xcommon-sources",
    "-Xcompanion-blocks",
    "-Xcompanion-blocks-and-extensions",
    "-Xcontext-receivers",
    "-Xcontext-sensitive-resolution",
    "-Xdata-flow-based-exhaustiveness",
    "-Xdebug",
    "-Xdefault-script-extension",
    "-Xdetailed-perf",
    "-Xdirect-java-actualization",
    "-Xdisable-default-scripting-plugin",
    "-Xdisable-ir-checkers",
    "-Xdisable-phases",
    "-Xdisable-standard-script",
    "-Xdo-not-normalize-nan-values-in-const-context",
    "-Xdont-sort-source-files",
    "-Xdump-directory",
    "-Xdump-fqname",
    "-Xdump-perf",
    "-Xeager-lambda-analysis",
    "-Xemit-jvm-type-annotations",
    "-Xenable-additional-ir-checkers",
    "-Xenable-incremental-compilation",
    "-Xenhance-type-parameter-types-to-def-not-null",
    "-Xenhanced-coroutines-debugging",
    "-Xescaping-functions",
    "-Xexplicit-context-arguments",
    "-Xfir-aggressive-pruning",
    "-Xfragment-incremental-classpath",
    "-Xgenerate-strict-metadata-version",
    "-Xheader-mode",
    "-Xheader-mode-type",
    "-Xignore-const-optimization-errors",
    "-Xignored-annotations-for-bridges",
    "-Xindy-allow-annotated-lambdas",
    "-Xinline-classes",
    "-Xintellij-plugin-root",
    "-Xintrinsic-const-evaluation",
    "-Xir-do-not-clear-binding-context",
    "-Xjava-direct",
    "-Xjava-package-prefix",
    "-Xjava-source-roots",
    "-Xjspecify-annotations",
    "-Xjsr305",
    "-Xjvm-expose-boxed",
    "-Xklib",
    "-Xlink-via-signatures",
    "-Xlist-phases",
    "-Xlocal-type-aliases",
    "-Xmetadata-klib",
    "-Xmodule-path",
    "-Xmultifile-parts-inherit",
    "-Xnew-inference",
    "-Xno-check-actual",
    "-Xno-inline",
    "-Xno-new-java-annotation-targets",
    "-Xno-optimize",
    "-Xno-reset-jar-timestamps",
    "-Xno-source-debug-extension",
    "-Xno-unified-null-checks",
    "-Xnon-local-break-continue",
    "-Xnullability-annotations",
    "-Xoutput-builtins-metadata",
    "-Xphases-to-dump",
    "-Xphases-to-dump-after",
    "-Xphases-to-dump-before",
    "-Xphases-to-validate",
    "-Xphases-to-validate-after",
    "-Xphases-to-validate-before",
    "-Xprint-configuration",
    "-Xprofile",
    "-Xprofile-phases",
    "-Xrepl",
    "-Xreport-output-files",
    "-Xreport-perf",
    "-Xsanitize-parentheses",
    "-Xscript-resolver-environment",
    "-Xstdlib-compilation",
    "-Xstrict-equality-for-structural-classes",
    "-Xsupport-compatqual-checker-framework-annotations",
    "-Xsuppress-api-version-greater-than-language-version-error",
    "-Xsuppress-deprecated-jvm-target-warning",
    "-Xsuppress-missing-builtins-error",
    "-Xsuppress-warning",
    "-Xtype-enhancement-improvements-strict-mode",
    "-Xunrestricted-builder-inference",
    "-Xuse-14-inline-classes-mangling-scheme",
    "-Xuse-fast-jar-file-system",
    "-Xuse-fir-experimental-checkers",
    "-Xuse-fir-ic",
    "-Xuse-fir-lt",
    "-Xuse-metadata-on-incremental-classpath",
    "-Xuse-old-class-files-reading",
    "-Xuse-type-table",
    "-Xvalidate-bytecode",
    "-Xvalhalla-value-classes",
    "-Xverbose-phases",
    "-Xverify-ir",
    "-Xwhen-guards",
    "-expression",
    "-include-runtime",
    "-kotlin-home",
    "-script",
    "-script-templates",
    "-verbose",
];

/// The disposition of a current kotlinc argument. A removed one has none: kotlinc itself only warns
/// that it has no effect.
pub fn of(name: &str) -> Option<Disposition> {
    if APPLIED.contains(&name) {
        Some(Disposition::Applied)
    } else if INERT.contains(&name) {
        Some(Disposition::Inert)
    } else if UNSUPPORTED.contains(&name) {
        Some(Disposition::Unsupported)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kotlinc_arguments::catalog::{Catalog, Origin};
    use krusty::kotlin_version::KotlinVersion;

    #[test]
    fn every_kotlinc_argument_has_one_disposition() {
        let mut known = std::collections::BTreeSet::new();
        for version in KotlinVersion::modeled() {
            let catalog = Catalog::for_version(version).unwrap();
            for argument in catalog.arguments() {
                if argument.origin == Origin::Removed {
                    continue;
                }
                known.insert(argument.name.as_str());
                assert!(
                    of(&argument.name).is_some(),
                    "kotlinc {version} argument {} has no krusty disposition",
                    argument.name
                );
            }
        }
        for name in APPLIED.iter().chain(INERT).chain(UNSUPPORTED) {
            assert!(known.contains(name), "{name} is not a kotlinc argument");
            let lists = [APPLIED, INERT, UNSUPPORTED]
                .iter()
                .filter(|list| list.contains(name))
                .count();
            assert_eq!(lists, 1, "{name} has {lists} dispositions");
        }
    }
}
