//! Companion object `$delegate` backing fields preserve their generic `Signature`.
//!
//! `kotlinc` keeps the generic `Signature` attribute on both hoisted class-companion delegate
//! fields and interface/annotation companion delegate fields (`Iface$Companion`, `Ann$Companion`),
//! while ordinary named objects and nested objects continue omitting `Signature` on `$delegate`
//! fields.

use super::common;

const SOURCE: &str = r#"import kotlin.reflect.KProperty

class Del<T>(var value: T) {
    operator fun getValue(thisRef: Any?, property: KProperty<*>): T = value
}

interface Iface {
    companion object {
        val a: String by Del("a")
        val lazyVal: String by lazy { "l" }
    }
}

annotation class Ann {
    companion object {
        val a: String by Del("b")
    }
}

class Host {
    companion object {
        val a: String by Del("c")
    }
}

object Plain {
    val a: String by Del("d")
}

class Outer {
    object Nested {
        val a: String by Del("e")
    }
}

fun box(): String {
    if (Iface.a != "a" || Iface.lazyVal != "l") return "fail iface"
    if (Ann.a != "b") return "fail ann"
    if (Host.a != "c") return "fail host"
    if (Plain.a != "d" || Outer.Nested.a != "e") return "fail obj"
    return "OK"
}
"#;

#[test]
fn companion_delegate_fields_match_kotlinc_signatures() {
    for class in [
        "Iface$Companion",
        "Ann$Companion",
        "Host",
        "Plain",
        "Outer$Nested",
    ] {
        common::assert_class_matches_kotlinc("CompanionDelegateSignature", SOURCE, class);
    }
    common::expect_box_same_as_kotlinc(SOURCE, "CompanionDelegateSignatureRun");
}
