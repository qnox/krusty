//! A Java value as the receiver of an extension whose receiver is a type parameter.
//!
//! kotlinc infers the parameter from the receiver's flexible type, so the receiver argument is
//! never asserted, whatever the parameter's bound; a value argument of the same parameter is.

use super::common;

#[test]
fn a_type_parameter_receiver_is_not_asserted_like_kotlinc() {
    let source = r#"
import java.math.BigDecimal
fun <T : Any> T.anyBound(): Int = 1
fun <T : Comparable<T>> T.selfBound(): Int = 1
fun <T : Comparable<T>> T.selfBoundWith(other: T): Int = 1
fun anyBound() = BigDecimal.ONE.anyBound()
fun selfBound() = BigDecimal.ONE.selfBound()
fun selfBoundWith() = BigDecimal.ONE.selfBoundWith(BigDecimal.TEN)
fun selfBoundWithKotlin(value: BigDecimal) = BigDecimal.ONE.selfBoundWith(value)
fun range() = BigDecimal.ONE..BigDecimal.TEN
fun calledRange() = BigDecimal.ONE.rangeTo(BigDecimal.TEN)
fun box(): String =
    if (anyBound() + selfBound() + selfBoundWith() == 3 && BigDecimal("5") in range()) "OK" else "FAIL"
"#;
    common::assert_class_code_matches_kotlinc_jdk(
        "TypeParameterReceiverAssertion",
        source,
        "TypeParameterReceiverAssertionKt",
    );
}
