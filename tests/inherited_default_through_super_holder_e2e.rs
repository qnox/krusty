//! A compatibility forwarder for a dependency default inherited through another interface calls
//! that interface's own `$DefaultImpls` static. `CoroutineContext.Element` republishes
//! `CoroutineContext.plus` there although its class lists no such method, so `Tagged` forwards to
//! `CoroutineContext$Element$DefaultImpls.plus(Element, CoroutineContext)`.
//!
//! PLATFORM-SPECIFIC: the holder a forwarder names is a JVM class-file shape, so the program is
//! compared on the JVM only; the shared inherited-default regression covers the other targets.

use super::common;

const SOURCE: &str = "import kotlin.coroutines.CoroutineContext

interface Marker {
    fun mark(): String
}

object Tag : CoroutineContext.Key<Tagged>

abstract class Tagged : CoroutineContext.Element {
    override val key: CoroutineContext.Key<*> get() = Tag
}

abstract class Scheduled : Tagged(), Marker

class Leaf : Scheduled() {
    override fun mark(): String = \"leaf\"
}

fun box(): String {
    val element: CoroutineContext.Element = Leaf()
    if (element.get(Tag) !== element) return \"fail get\"
    if (element.minusKey(Tag) !== kotlin.coroutines.EmptyCoroutineContext) return \"fail minusKey\"
    if ((element as Marker).mark() != \"leaf\") return \"fail mark\"
    if (element.fold(\"\") { acc, e -> acc + (e is Leaf) } != \"true\") return \"fail fold\"
    return \"OK\"
}
";

#[test]
fn a_default_inherited_through_a_superinterface_forwards_to_its_holder() {
    for class in ["Tagged", "Scheduled", "Leaf"] {
        common::assert_class_matches_kotlinc("InheritedDefaultThroughHolder", SOURCE, class);
    }
}
