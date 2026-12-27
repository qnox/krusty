//! Captured receiver parameters (`$receiver`) keep their unnumbered `LocalVariableTable`
//! spelling in local and anonymous class constructors while still reserving their underlying IR
//! parameter spelling against same-named value captures.

use super::common;

const SOURCE: &str = r#"
interface Holder {
    val result: String
}

class Outer(val prefix: String) {
    fun String.anonymousWithBothReceivers(): Holder = object : Holder {
        override val result: String
            get() = prefix + ":" + this@anonymousWithBothReceivers
    }

    fun String.localClassInExtension(): String {
        class Local {
            fun read(): String = prefix + ":" + this@localClassInExtension
        }
        return Local().read()
    }

    val String.localClassInExtensionProperty: String
        get() {
            class Local {
                fun read(): String = prefix + ":" + this@localClassInExtensionProperty
            }
            return Local().read()
        }

    fun String.localClassWithOwnParameter(extra: String): String {
        class Local(val tag: String) {
            fun read(): String = tag + ":" + prefix + ":" + this@localClassWithOwnParameter
        }
        return Local(extra).read()
    }

    fun String.captureLiteralReceiverValue(receiver: Int): Holder = object : Holder {
        override val result: String
            get() = "$prefix:${this@captureLiteralReceiverValue}:$receiver"
    }

    fun String.colliding(this_colliding: Int): Holder = object : Holder {
        override val result: String = "${this@colliding}:$this_colliding"
    }
}

fun box(): String {
    val o = Outer("O")
    with(o) {
        val a = "A".anonymousWithBothReceivers().result
        val b = "B".localClassInExtension()
        val c = "C".localClassInExtensionProperty
        val d = "D".localClassWithOwnParameter("T")
        val e = "E".captureLiteralReceiverValue(1).result
        val f = "F".colliding(2).result
        if (a != "O:A" || b != "O:B" || c != "O:C" || d != "T:O:D" || e != "O:E:1" || f != "F:2") {
            return "$a|$b|$c|$d|$e|$f"
        }
    }
    return "OK"
}
"#;

#[test]
fn captured_receiver_constructor_lvt_matches_kotlinc() {
    let classes = common::classes_against_kotlinc_module(&[("Main.kt", SOURCE)]);
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "classes differ from kotlinc's:\n\n{}",
        differences.join("\n\n")
    );
}
