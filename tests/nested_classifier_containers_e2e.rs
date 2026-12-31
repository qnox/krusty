//! A classifier that is not `inner`, nested in a declaration that only an inner class can be nested
//! in, is rejected as kotlinc rejects it.

use super::common;

#[test]
fn nested_classifiers_are_rejected_like_kotlinc() {
    common::assert_errors_match_kotlinc(
        &[(
            "NestedClassifierContainers.kt",
            r#"class X {
    fun foo() {
        class U {
            inner class K {
                class InInnerOfLocal
                object ObjInInner
                interface IfInInner
                companion object
            }
            class Nested
            data class Data(val a: Int)
            object Obj
            interface Iface
            enum class E { A }
            companion object Comp
            fun interface Fi { fun f() }
        }
        val o = object {
            class InAnon
            object ObjInAnon
            interface IfaceInAnon
            inner class Fine
        }
    }
}

class Top {
    inner class I {
        class NestedInInner
        object ObjInInner
        interface IfaceInInner
        enum class E2 { A }
        annotation class Ann2
        companion object
        data class D2(val a: Int)
    }
}

enum class En {
    A {
        class InEntry
        object ObjInEntry
        inner class Fine
    };
}
fun g() {
    class L {
        inner class I {
            enum class E { A }
        }
        class N {
            class M
            object O
        }
        inner class J {
            inner class K {
                class Deep
            }
        }
        interface F {
            class InIface
        }
    }
}

class Deeper {
    inner class I {
        class N {
            class M
        }
        fun interface Fi { fun g() }
        sealed class S
        sealed interface Si
    }
}

enum class Entries {
    A {
        interface InEntry
        enum class E2 { B }
    };
}
annotation class Mark
class Modified {
    inner class I {
        private interface P
        @Mark interface A
        @Mark
        public interface B
        private class C
        @Mark class D
        private object O
        public enum class E { X }
        internal fun interface F { fun g() }
        sealed internal interface G
    }
}
"#,
        )],
        &[],
    );
}
