//! A bare class literal of a generic classifier denotes the classifier star-projected over its
//! declared type parameters: `H::class` is `KClass<H<*>>` and `H::class.java` is `Class<H<*>>`,
//! never the raw `H`.

use super::common;

/// With no declared type, the property's type comes from signature solving: kotlinc publishes
/// `Class<G<*>>` and `KClass<G<*>>` in the getters' generic signatures.
#[test]
fn an_inferred_bare_generic_class_literal_is_star_projected() {
    common::assert_class_matches_kotlinc(
        "InferredGenericClassLiteral",
        "\
class G<T>

val java = G::class.java
val kotlin = G::class
",
        "InferredGenericClassLiteralKt",
    );
}
