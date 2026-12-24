//! A Kotlin object's `@JvmField` property is a member of the object, so a call on it resolves in a
//! function whose result type is inferred.
//!
//! `kotlin.text.Charsets.UTF_8` is stored in a static field and has no accessor, so the library
//! provider publishes it as the classifier's associated property instead of a member. Reading it as
//! the receiver of a call (`Charsets.UTF_8.name()`) while an inferred signature is being solved
//! reported `UTF_8` as an unresolved reference on `Charsets`. `Charsets` exists on the JVM only, so
//! the check lives here rather than in the portable box regressions.
use super::common;

const SRC: &str = "fun utf8Name() = Charsets.UTF_8.name()\n\
                   val utf8Length = Charsets.UTF_8.name().length\n\
                   fun decoderCharset() = Charsets.UTF_8.newDecoder().charset().name()\n\
                   fun box(): String {\n\
                   \x20   if (utf8Name() != \"UTF-8\") return \"fail name: ${utf8Name()}\"\n\
                   \x20   if (utf8Length != 5) return \"fail length: $utf8Length\"\n\
                   \x20   if (decoderCharset() != \"UTF-8\") return \"fail decoder: ${decoderCharset()}\"\n\
                   \x20   return \"OK\"\n\
                   }\n";

#[test]
fn a_call_on_an_object_field_property_resolves_in_an_inferred_signature() {
    let classpath = vec![common::stdlib_jar()];
    let jdk = common::jdk_modules();
    let result = common::compile_and_run_box(
        SRC,
        "ObjectFieldPropertyMember",
        &classpath,
        Some(jdk.as_path()),
    );
    assert_eq!(result, Some("OK".to_string()), "krusty's box() result");
}
