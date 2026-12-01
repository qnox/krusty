//! `@SinceKotlin` on an extension property is the same API gate as on a function.
//!
//! kotlin-stdlib 2.5 publishes two `java` properties on `KClass`: `KClass<T & Any>.java`,
//! admitted from API 2.5, and `KClass<T>.java`, which stays available below that level.
//! kotlinc 2.4.21's default API is 2.4, so a call selects the property that level still
//! exposes (`markerPlain` here) and does not report an overload ambiguity.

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
    let classes = common::classes_against_kotlinc_lib("Use", &[("Lib.kt", LIBRARY)], CALL)
        .expect("reference kotlinc is provisioned");
    let (reference, krusty) =
        classes.method_listing("UseKt", "public static final java.lang.String box();");
    assert!(
        reference.contains("markerPlain"),
        "kotlinc 2.4 selects the extension property its API still exposes:\n{reference}"
    );
    assert_eq!(krusty, reference);
}
