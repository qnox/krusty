//! Value-class `constructor-impl` flattens `init` blocks directly into its body scope and keeps
//! captured temporary-receiver names unprefixed for local and anonymous functions while `$`-prefixing
//! lambda-literal and member-parameter captures.

use super::common;

const SOURCE: &str = r#"
var out: String = ""

@JvmInline
value class Value(val s: String) {
    init {
        val a = s
        if (a.isNotEmpty()) {
            val inner = a
            out = inner
        }
        val lambda = { out = s }
        val funLiteral = fun() { out = s }
        fun local() {
            val nestedAnon = fun() { out = s }
            nestedAnon()
            out = s
        }
        val obj = object {
            fun run() {
                out = s
            }
        }
        class Local {
            fun run() {
                val innerLambda = { out = s }
                val innerAnon = fun() { out = s }
                fun inClass() {
                    out = s
                }
                innerLambda()
                innerAnon()
                inClass()
            }
        }
        val outerLambda = {
            fun inLambda() {
                out = s
            }
            inLambda()
        }
        lambda()
        funLiteral()
        local()
        obj.run()
        Local().run()
        outerLambda()
    }

    init {
        val b = s
        out = b
    }
}

@JvmInline
value class MemberValue(val s: String) {
    fun member() {
        val lambda = { out = s }
        val funLiteral = fun() { out = s }
        fun local() {
            out = s
        }
        lambda()
        funLiteral()
        local()
    }
}

@JvmInline
value class SecondaryValue(val s: String) {
    constructor(x: Int) : this(x.toString()) {
        val c = s
        val lambda = { out = s }
        val funLiteral = fun() { out = s }
        fun local() {
            out = s
        }
        lambda()
        funLiteral()
        local()
        out = c
    }

    fun member() {
        val lambda = { out = s }
        val funLiteral = fun() { out = s }
        fun local() {
            out = s
        }
        lambda()
        funLiteral()
        local()
    }
}

@JvmInline
value class GenericValue<T>(val value: T) {
    init {
        val lambda = { out = value.toString() }
        val funLiteral = fun() { out = value.toString() }
        fun local() {
            out = value.toString()
        }
        lambda()
        funLiteral()
        local()
    }
}

@JvmInline
value class GenericSecondaryValue<T>(val value: T) {
    constructor(prefix: String, tail: T) : this(tail) {
        val lambda = { out = prefix + value.toString() }
        val funLiteral = fun() { out = prefix + value.toString() }
        fun local() {
            out = prefix + value.toString()
        }
        lambda()
        funLiteral()
        local()
    }
}

fun box(): String {
    Value("O")
    val first = out
    MemberValue("O").member()
    val memberOut = out
    val v2 = SecondaryValue(1)
    v2.member()
    val second = out
    GenericValue("K")
    val third = out
    GenericSecondaryValue("O", "K")
    val fourth = out
    if (first != "O" || memberOut != "O" || second != "1" || third != "K" || fourth != "OK") {
        return "FAIL: $first/$memberOut/$second/$third/$fourth"
    }
    return "OK"
}
"#;

#[test]
fn value_class_constructor_init_scopes_and_captures_match_kotlinc_bytecode() {
    for class in [
        "ValueClassConstructorInitScopesKt",
        "Value",
        "Value$obj$1",
        "Value$Local",
        "MemberValue",
        "SecondaryValue",
        "GenericValue",
        "GenericSecondaryValue",
    ] {
        common::byte_diff_against_kotlinc_cp(
            "ValueClassConstructorInitScopes",
            SOURCE,
            class,
            &[common::stdlib_jar()],
        )
        .expect("reference kotlinc is provisioned")
        .unwrap_or_else(|error| panic!("{class}: {error}"));
    }
    common::expect_box_same_as_kotlinc(SOURCE, "ValueClassConstructorInitScopes");
}
