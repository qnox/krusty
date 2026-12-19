//! A compatibility forwarder for a dependency default inherited through another interface calls
//! that interface's own `$DefaultImpls` static. `CoroutineContext.Element` republishes
//! `CoroutineContext.plus` there although its class lists no such method, so `Tagged` forwards to
//! `CoroutineContext$Element$DefaultImpls.plus(Element, CoroutineContext)`.
//!
//! PLATFORM-SPECIFIC: the holder a forwarder names is a JVM class-file shape, so the program is
//! compared on the JVM only; #5942 carries the shared program for the other targets.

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

const SOURCE_INTERMEDIATE: &str = "import kotlin.coroutines.CoroutineContext

interface Mid : CoroutineContext.Element

object Tag : CoroutineContext.Key<Tagged>

abstract class Tagged : Mid {
    override val key: CoroutineContext.Key<*> get() = Tag
}
";

#[test]
fn a_default_inherited_through_a_source_interface_is_declined_not_sent_to_another_holder() {
    let stdlib = common::stdlib_jar();
    let jdk = common::jdk_modules();
    assert_eq!(
        common::backend_outcome_in_process(
            SOURCE_INTERMEDIATE,
            "SourceIntermediate",
            &[stdlib],
            Some(jdk.as_path())
        ),
        Some(common::BackendOutcome::Rejected(vec![
            "krusty: JVM emission declined the file: a dependency default inherited through the \
             interface `Mid` of this module is not forwarded through that interface's own \
             `$DefaultImpls`"
                .to_string()
        ])),
        "the complete backend diagnostic set"
    );
}
