//! A receiver whose type is a type parameter with a nullable upper bound can be null, so a member
//! reached through it needs a safe call exactly as on `String?` (kotlinc's UNSAFE_CALL). The
//! explicit `this`, the implicit `this` and an ordinary value receiver all reject the dot access.
//! A non-null bound, a further non-null bound, `T & Any`, `!!` (on `T` and on `T?`), a null check
//! and a safe call make the receiver non-null, and an extension or member extension declared on a
//! receiver that admits null still applies; a member extension on `Any` does not.

use super::common;
use super::diagnostics_parity_support::{complete_errors, ObservedError};

const REJECTED: &str = "\
fun <T : String?> T.explicitThis() { this.length }
fun <T : String?> T.implicitThis() { length }
fun <T : String?> value(t: T) { t.length }
fun <T : String?> memberCall(t: T) { t.get(0) }
fun <T : String?> nonNullExtension(t: T) { t.trim() }
fun <T, U : T> chainedBound(u: U) where T : CharSequence? { u.length }
class NonNullMemberExtension { val Any.q: Int get() = 2; fun <T : String?> read(t: T) { t.q } }
class Mutable(var n: Int)
fun <T : Mutable?> write(t: T) { t.n = 1 }
fun <T : Mutable?> spacedWrite(t: T) { t.  n = 1 }
";

const ACCEPTED: &str = "\
fun <T : String> nonNullBound(t: T) { t.length }
fun <T : String?> definitelyNonNull(t: T & Any) { t.length }
fun <T : String?> asserted(t: T) { t!!.length }
fun <T : String?> nullChecked(t: T) { if (t != null) t.length }
fun <T : String?> T.nullCheckedThis() { if (this != null) length }
fun <T : String?> safeCall(t: T) { t?.length }
fun <T> nonNullLaterBound(t: T) where T : CharSequence?, T : Comparable<T> { t.length }
fun <T> callWithNonNullLaterBound(t: T) where T : CharSequence?, T : Comparable<T> { t.get(0) }
fun <T : String?> nullableExtension(t: T) { t.hashCode() }
fun <T : CharSequence?> nullableAsserted(x: T?) { x!!.length }
class NullableMemberExtension { val <S> S.self: S get() = this; fun <T : String?> read(t: T): T = t.self }
class Mutable(var n: Int)
fun <T : Mutable?> safeWrite(t: T) { t?.n = 1 }
fun <T : Mutable?> definitelyNonNullWrite(t: T & Any) { t.n = 1 }
";

#[test]
fn member_on_nullable_bounded_type_parameter_receiver_is_unsafe_call() {
    let stdlib = common::stdlib_jar();
    let result = common::compiler_diagnostics(
        &[("nullableBoundReceiver.kt", REJECTED)],
        std::slice::from_ref(&stdlib),
    );
    assert_ne!(
        result.reference_code, 0,
        "kotlinc accepted the unsafe receivers"
    );
    assert_ne!(
        result.krusty_code, 0,
        "krusty accepted the unsafe receivers"
    );
    let mut observed = complete_errors(&result.krusty_stderr, true);
    observed.extend(complete_errors(&result.krusty_stdout, false));
    let expected = complete_errors(&result.reference_stderr, true);
    let unsafe_call = |line: usize, column: usize, receiver: &str| {
        ObservedError {
        file: "nullableBoundReceiver.kt".to_string(),
        line,
        column,
        message: format!(
            "only safe (?.) or non-null asserted (!!.) calls are allowed on a nullable receiver of type '{receiver}'."
        ),
    }
    };
    let pinned = [
        unsafe_call(1, 42, "T (of fun <T : String?> T.explicitThis)"),
        unsafe_call(2, 38, "T (of fun <T : String?> T.implicitThis)"),
        unsafe_call(3, 34, "T (of fun <T : String?> value)"),
        unsafe_call(4, 39, "T (of fun <T : String?> memberCall)"),
        unsafe_call(5, 45, "T (of fun <T : String?> nonNullExtension)"),
        unsafe_call(6, 62, "U (of fun <T : CharSequence?, U : T> chainedBound)"),
        unsafe_call(7, 90, "T (of fun <T : String?> read)"),
        unsafe_call(9, 35, "T (of fun <T : Mutable?> write)"),
        unsafe_call(10, 41, "T (of fun <T : Mutable?> spacedWrite)"),
    ];
    assert_eq!(
        expected, pinned,
        "kotlinc's diagnostics for the unsafe receivers"
    );
    assert_eq!(
        observed, expected,
        "krusty's diagnostics for the unsafe receivers"
    );
}

#[test]
fn non_null_views_of_a_nullable_bounded_receiver_compile() {
    let stdlib = common::stdlib_jar();
    let result = common::compiler_diagnostics(
        &[("nonNullBoundReceiver.kt", ACCEPTED)],
        std::slice::from_ref(&stdlib),
    );
    let mut observed = complete_errors(&result.krusty_stderr, true);
    observed.extend(complete_errors(&result.krusty_stdout, false));
    let expected = complete_errors(&result.reference_stderr, true);
    assert_eq!(expected, [], "kotlinc rejected a non-null receiver view");
    assert_eq!(
        result.reference_code, 0,
        "kotlinc rejected a non-null receiver view"
    );
    assert_eq!(observed, [], "krusty rejected a non-null receiver view");
    assert_eq!(
        result.krusty_code, 0,
        "krusty rejected a non-null receiver view"
    );
}
