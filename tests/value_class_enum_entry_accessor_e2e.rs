//! Enum constructors with value-class parameters or bodied-entry subclasses emit
//! `DefaultConstructorMarker` accessors only when a bodied entry calls that constructor; an enum's
//! own `this(...)` delegations and `$default` stubs call the private constructor directly.

use super::common;

const SRC: &str = r#"
@JvmInline
value class V(val i: Int)

enum class C(val v: V) {
    X(V(1)),
    Y("abc") {
        override fun n() = "c:${v.i}"
    };

    constructor(s: String) : this(V(s.length))

    open fun n() = "C:${v.i}"
}

enum class D(val v: V) {
    X(V(1)),
    Y(V(2), 3) {
        override fun n() = "d:${v.i}"
    };

    constructor(v: V, extra: Int) : this(V(v.i + extra))

    open fun n() = "D:${v.i}"
}

enum class E(val v: V) {
    X(V(1), 2);

    constructor(v: V, extra: Int) : this(V(v.i + extra))

    fun n() = "E:${v.i}"
}

enum class F(val v: V) {
    X("ab"),
    Y("cd", 5) {
        override fun n() = "f:${v.i}"
    };

    constructor(s: String, extra: Int = 10) : this(V(s.length + extra))

    open fun n() = "F:${v.i}"
}

enum class G(val v: V) {
    X(V(1)),
    Y("efgh") {
        override fun n() = "g:${v.i}"
    };

    constructor(v: V, extra: Int) : this(V(v.i + extra))
    constructor(s: String) : this(V(s.length), 1)

    open fun n() = "G:${v.i}"
}

fun box(): String {
    val got = listOf(
        C.X.n(), C.Y.n(),
        D.X.n(), D.Y.n(),
        E.X.n(),
        F.X.n(), F.Y.n(),
        G.X.n(), G.Y.n(),
    ).joinToString(",")
    return if (got == "C:1,c:3,D:1,d:5,E:3,F:12,f:7,G:1,g:5") "OK" else got
}
"#;

#[test]
fn enum_value_class_entry_accessors_match_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "ValueClassEnumEntryAccessors",
        SRC,
        &["C", "C$Y", "D", "D$Y", "E", "F", "F$Y", "G", "G$Y"],
    );
}

#[test]
fn enum_value_class_entry_accessors_run_ok() {
    common::expect_box_ok_with_stdlib(SRC, "value_class_enum_entry_accessor_runs");
}
