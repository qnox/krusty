//! `@SinceKotlin` on an extension property is the same API gate as on a function.
//!
//! kotlin-stdlib 2.5 publishes two `java` properties on `KClass`: `KClass<T & Any>.java`,
//! admitted from API 2.5, and `KClass<T>.java`, which stays available below that level.
//! With API 2.4 selected on either compiler release, the call resolves to the property that API
//! level exposes (`markerPlain` here).

use super::common;

const LIBRARY: &str = r#"
package probe

class Box<T>

@SinceKotlin("2.5")
val <T> Box<T & Any>.marker: String
    @JvmName("markerDnn")
    get() = "dnn"

val <T> Box<T>.marker: String
    @JvmName("markerPlain")
    get() = "plain"
"#;

const CALL: &str = r#"
import probe.Box
import probe.marker

fun box(): String = Box<String>().marker
"#;

#[test]
fn an_older_api_selects_the_extension_property_since_kotlin_still_exposes() {
    use krusty::kotlin_version::environment_release;
    use krusty::language_settings::LanguageSettings;
    use krusty::language_version::LanguageVersion;

    let release = environment_release();
    let settings = LanguageSettings::for_release(
        release,
        LanguageVersion::default_for(release),
        Some(LanguageVersion::V2_4),
        &[],
    )
    .expect("both reference releases accept API 2.4");
    let classes = common::classes_against_kotlinc_lib_language_settings(
        "Use",
        &[("Lib.kt", LIBRARY)],
        CALL,
        &settings,
    )
    .expect("reference kotlinc is provisioned");
    let (reference, krusty) =
        classes.method_listing("UseKt", "public static final java.lang.String box();");
    assert!(
        reference.contains("markerPlain"),
        "the selected compiler uses the extension property API 2.4 exposes:\n{reference}"
    );
    assert_eq!(krusty, reference);
}
