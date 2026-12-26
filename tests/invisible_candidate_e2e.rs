//! An invisible candidate is reported when no later scope-tower level resolves the use.
//!
//! A constructor or member property the use site cannot see yields to a later visible candidate
//! (the box regressions `invisibleConstructorYieldsToCompanionInvoke.kt`,
//! `invisibleMemberPropertyYieldsToExtension.kt` and `invisibleJavaFieldYieldsToExtensionProperty.kt`
//! pin that). When nothing later resolves it, kotlinc reports the invisible candidate's access.
//! These pins keep that report exact once the candidate no longer ends the tower.

use super::common;

#[test]
fn an_invisible_candidate_with_no_later_level_is_reported_like_kotlinc() {
    const MAIN: &str = "class Plain private constructor()\n\
class Valued private constructor() { companion object }\n\
fun rejected() {\n\
    Plain()\n\
    Valued()\n\
    java.nio.ByteBuffer.allocate(1).hb\n\
}\n";
    let result = common::compiler_diagnostics(&[("Main.kt", MAIN)], &[common::stdlib_jar()]);
    common::expect_identical_rejection(&result, "invisible candidates without a later level");
}

/// Kotlin ranks a constructor the site cannot see under every applicable visible one, however much
/// more specific it is: okio's `DeflaterSink(Buffer, Deflater)` takes the public `Sink` overload.
#[test]
fn a_dependency_constructor_the_site_cannot_see_yields_to_a_visible_one() {
    let dependency = common::compile_lib(
        "invisible_constructor_overload",
        "package dependency\n\
         open class Wide\n\
         class Narrow : Wide()\n\
         class Chosen(val which: String) {\n\
             constructor(w: Wide) : this(\"public\")\n\
             internal constructor(n: Narrow) : this(\"internal\")\n\
         }\n",
    )
    .expect("compile constructor dependency");
    let stdlib = common::stdlib_jar();
    let jdk = common::jdk_modules();
    // The imported, fully qualified and generic-context spellings each reach selection.
    let consumer = "import dependency.*\n\
        fun box(): String {\n\
        \x20   val imported = Chosen(Narrow()).which\n\
        \x20   val qualified = dependency.Chosen(Narrow()).which\n\
        \x20   val scoped = Narrow().let { Chosen(it) }.which\n\
        \x20   return if (imported + qualified + scoped == \"publicpublicpublic\") \"OK\" else imported + qualified + scoped\n\
        }\n";
    assert_eq!(
        common::compile_and_run_box(consumer, "Main", &[dependency, stdlib], Some(jdk.as_path()))
            .as_deref(),
        Some("OK")
    );
}
