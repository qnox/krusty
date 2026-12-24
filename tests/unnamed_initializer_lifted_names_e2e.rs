use super::common;

#[test]
fn unnamed_initializers_drop_init_prefix_only_for_nested_lifted_callables() {
    let source = r#"
fun call(f: () -> Unit) {
    f()
}

inline fun inl(f: () -> Unit) {
    f()
}

class InitCases() {
    var trace = ""

    val prop = { call { trace += "prop;" } }

    init {
        fun a() {
            fun b() {
                fun c() {
                    call { trace += "abc;" }
                }
                c()
            }
            b()
        }
        a()
        inl {
            fun insideInl() {
                call { trace += "inl;" }
            }
            insideInl()
        }
        call {
            call { trace += "lam;" }
        }
    }
}

class SecondaryCtorCases() {
    var trace = ""

    constructor(flag: Boolean) : this() {
        fun sec() {
            fun secInner() {
                if (flag) trace += "sec;"
            }
            secInner()
        }
        sec()
        call {
            call { trace += "ctor;" }
        }
    }
}

class PrimaryDefault(val f: () -> Unit = { call { } })

open class BaseCarrier(val f: () -> Unit)

class SuperArgCarrier : BaseCarrier({ call { } })

enum class EnumCases(val action: () -> Unit) {
    NO_BODY({
        var inner = "Fail"
        call { inner = "noBody" }
        logEnum(inner)
    }),
    WITH_BODY({
        var inner = "Fail"
        call { inner = "withBodyArg" }
        logEnum(inner)
    }) {
        init {
            fun ea() {
                fun eb() {
                    logEnum("eaEb")
                }
                eb()
            }
            ea()
            call {
                call { logEnum("enumInit") }
            }
        }

        override fun marker(): String = "M"
    };

    open fun marker(): String = ""
}

private var enumTrace = ""

fun logEnum(part: String) {
    enumTrace += "$part;"
}

fun box(): String {
    enumTrace = ""
    val cases = InitCases()
    val secCases = SecondaryCtorCases(true)
    cases.prop()
    PrimaryDefault().f()
    SuperArgCarrier().f()
    EnumCases.NO_BODY.action()
    EnumCases.WITH_BODY.action()
    val actual = "${cases.trace}${secCases.trace}|$enumTrace|${EnumCases.WITH_BODY.marker()}"
    return if (actual == "abc;inl;lam;prop;sec;ctor;|eaEb;enumInit;noBody;withBodyArg;|M") {
        "OK"
    } else {
        actual
    }
}
"#;
    let classes =
        common::classes_against_kotlinc_module(&[("UnnamedInitializerLiftedNames.kt", source)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
    common::expect_box_ok_with_stdlib(source, "UnnamedInitializerLiftedNames");
}
