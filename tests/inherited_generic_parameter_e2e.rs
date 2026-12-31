//! A call to a member a class inherits from an applied generic class, with a value class whose value
//! has the erased parameter's own type: kotlinc passes the bare value
//! (`Quirk::JvmInheritedGenericParameterTakesObjectCarrier`), and krusty writes the same classes.
//! What the fixed calls answer is checked with the quirk's own program in `kotlinc_defects_e2e`.

use super::common;

const DECLARATIONS: &str = r#"
@JvmInline value class Anything(val v: Any)
@JvmInline value class Maybe(val v: Any?)
@JvmInline value class Chars(val c: CharSequence) : CharSequence by c
@JvmInline value class Num(val v: Int)

open class Base<T> {
    var held: T? = null
    fun final(t: T): Any? = t
    open fun open(t: T): Any? = t
    fun nullable(t: T?): Any? = t
    fun <R> own(t: T, r: R): Any? = r
    fun <T> shadowing(t: T): Any? = t
    fun T.extension(): Any? = this
    operator fun plus(t: T): Any? = t
    inline fun inlined(t: T): Any? = t
    var accessor: T? get() = held; inline set(t) { held = t }
    inner class Inner { fun member(t: T): Any? = t }
}
interface Face<T> {
    fun required(t: T): Any?
    fun provided(t: T): Any? = t
}
interface Bare<T> { fun required(t: T): Any? }
open class Bounded<T : CharSequence> { fun member(t: T): Any? = t }
open class Pair2<A, B> { fun member(a: A, b: B): Any? = a }

open class Derived : Base<Anything>() {
    fun own(k: Anything) = final(k)
    fun parent(k: Anything) = super.open(k)
    fun parentWrite(k: Anything) { super.held = k }
}
class Further : Derived()
class Overriding : Base<Anything>() { override fun open(t: Anything): Any? = t }
class OfMaybe : Base<Maybe>()
class OfNum : Base<Num>()
open class Generic<X> : Base<X>()
class Applied : Generic<Anything>()
class OfChars : Bounded<Chars>()
class Mixed : Pair2<Anything, Num>()
object Single : Base<Anything>()
interface Narrow : Bare<Anything>
abstract class Part : Face<Anything>
class Whole : Face<Anything> { override fun required(t: Anything): Any? = t }

class Items : ArrayList<Anything>()
class Keys : HashSet<Anything>()
class Table : HashMap<Anything, Anything>()
class Counts : HashMap<Num, Anything>()
"#;

const USES: &str = r#"
fun direct(m: Derived, k: Anything) = m.final(k)
fun open(m: Derived, k: Anything) = m.open(k)
fun nullable(m: Derived, k: Anything) = m.nullable(k)
fun own(m: Derived, k: Anything) = m.own(k, k)
fun shadowing(m: Derived, k: Anything) = m.shadowing(k)
fun extension(m: Derived, k: Anything) = with(m) { k.extension() }
fun plus(m: Derived, k: Anything) = m + k
fun inlined(m: Derived, k: Anything) = m.inlined(k)
fun accessor(m: Derived, k: Anything) { m.accessor = k }
fun inner(m: Derived, k: Anything) = m.Inner().member(k)
fun write(m: Derived, k: Anything) { m.held = k }
fun writeNullable(m: Derived, k: Anything?) { m.held = k }
fun asserted(m: Derived, k: Anything?) = m.final(k!!)
fun cast(m: Derived, k: Any) = m.final(k as Anything)
fun safe(m: Derived?, k: Anything) = m?.final(k)
fun smart(m: Base<Anything>, k: Anything) = if (m is Derived) m.final(k) else null
fun base(m: Base<Anything>, k: Anything) = m.final(k)
fun further(m: Further, k: Anything) = m.final(k)
fun overriding(m: Overriding, k: Anything) = m.open(k)
fun maybe(m: OfMaybe, k: Maybe) = m.final(k)
fun maybeNullable(m: OfMaybe, k: Maybe?) = m.nullable(k)
fun num(m: OfNum, k: Num) = m.final(k)
fun generic(m: Generic<Anything>, k: Anything) = m.final(k)
fun applied(m: Applied, k: Anything) = m.final(k)
fun chars(m: OfChars, k: Chars) = m.member(k)
fun mixed(m: Mixed, a: Anything, b: Num) = m.member(a, b)
fun single(k: Anything) = Single.final(k)
fun anonymous(k: Anything) = object : Base<Anything>() {}.final(k)
fun narrow(m: Narrow, k: Anything) = m.required(k)
fun part(m: Part, k: Anything) = m.required(k)
fun whole(m: Whole, k: Anything) = m.provided(k)
fun lambda(m: Derived, k: Anything) = { m.final(k) }

fun items(m: Items, k: Anything) {
    m.add(k)
    m.contains(k)
    m.indexOf(k)
    m[0] = k
    m.remove(k)
}
fun keys(m: Keys, k: Anything) = m.contains(k) || m.remove(k)
fun table(m: Table, k: Anything) {
    m[k] = k
    m.containsKey(k)
    m.containsValue(k)
    m.remove(k)
}
fun counts(m: Counts, k: Num, v: Anything) {
    m[k] = v
    m.containsValue(v)
}
"#;

fn assert_kotlincs_classes(files: &[(&str, &str)]) {
    let classes = common::classes_against_kotlinc_module(files);
    assert_eq!(
        classes.reference.keys().collect::<Vec<_>>(),
        classes.krusty.keys().collect::<Vec<_>>()
    );
    for (class, reference) in &classes.reference {
        let ours = &classes.krusty[class];
        assert!(
            reference == ours,
            "{}",
            common::exact_class_difference(class, reference, ours)
        );
    }
}

#[test]
fn calls_through_a_class_of_another_file_are_kotlincs() {
    assert_kotlincs_classes(&[("Declarations.kt", DECLARATIONS), ("Main.kt", USES)]);
}

#[test]
fn calls_through_a_class_of_the_same_file_are_kotlincs() {
    let source = format!("{DECLARATIONS}{USES}");
    assert_kotlincs_classes(&[("Main.kt", &source)]);
}
