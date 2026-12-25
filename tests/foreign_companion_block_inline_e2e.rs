use super::common;

#[test]
fn cross_file_interface_companion_block_internal_inline_matches_kotlinc() {
    use krusty::kotlin_version::{Quirk, ReferenceProfile};
    let quirks = ReferenceProfile::of_release(krusty::kotlin_version::environment_release());
    if quirks.has(Quirk::InternalInterfaceCompanionBlockMemberIsRejected) {
        return;
    }

    let i_src = r#"package p

interface I {
    companion {
        private var s = "fail"
        internal inline fun read(): String = s
        internal inline fun withLam(f: () -> String): String = f()
        internal inline fun write(v: String) {
            s = v
        }
    }
}
"#;
    let main_src = r#"import p.I

fun box(): String {
    I.write("OK")
    return I.withLam { I.read() }
}
"#;
    let mut settings = krusty::language_settings::LanguageSettings::from_environment();
    settings.features.apply_directive("+CompanionBlocks");
    let classes = common::classes_against_kotlinc_module_with_settings(
        &[("I.kt", i_src), ("Main.kt", main_src)],
        &settings,
    );
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn cross_file_class_internal_inline_property_accessors_match_kotlinc() {
    let lib_src = r#"package p

class C {
    @PublishedApi
    internal var secret = "fail"

    internal inline val prop: String
        get() = secret

    @PublishedApi
    internal inline val published: String
        get() = secret

    internal inline fun setSecret(v: String) {
        secret = v
    }
}
"#;
    let main_src = r#"import p.C

fun box(): String {
    val c = C()
    c.setSecret("OK")
    return if (c.prop == "OK") c.published else "fail"
}
"#;
    let classes =
        common::classes_against_kotlinc_module(&[("C.kt", lib_src), ("Main.kt", main_src)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
