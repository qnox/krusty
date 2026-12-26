//! Interface delegation `class C(a: I) : I by a` where the delegate `a` is a NON-`val` constructor
//! parameter — kotlinc synthesizes a `private final $$delegate_N` field holding it, stored in the ctor,
//! and forwards each interface method through it. Round-tripped under `-Xverify:all`.

use super::common;

#[test]
fn named_constructor_delegates_precede_properties_and_init_blocks() {
    let source = include_str!("box_regressions/namedInterfaceDelegateOrder.kt");
    common::expect_box_same_as_kotlinc(source, "namedInterfaceDelegateOrder");
    // PLATFORM: compare complete JVM class headers and member ABI after the portable runtime oracle.
    let classes =
        common::classes_against_kotlinc_module(&[("namedInterfaceDelegateOrder.kt", source)]);
    let inventory = |classes: &std::collections::BTreeMap<String, Vec<u8>>| {
        classes
            .iter()
            .map(|(name, bytes)| {
                let class = krusty::jvm::classreader::parse_class(bytes).expect("readable class");
                let header = format!(
                    "{:?}",
                    (
                        class.access,
                        class.this_class,
                        class.super_class,
                        class.interfaces(),
                        class.signature,
                        class.inner_classes
                    )
                );
                (name.clone(), (header, common::member_table(bytes)))
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    assert_eq!(inventory(&classes.krusty), inventory(&classes.reference));
}

fn run(src: &str) -> Option<String> {
    common::compile_and_run_with_stdlib(src, "C")
}

#[test]
fn nonval_param_single_delegation() {
    const SRC: &str = "interface T1 { fun foo(): String }\n\
class Impl : T1 { override fun foo() = \"OK\" }\n\
class C(a: T1) : T1 by a\n\
fun box(): String = C(Impl()).foo()\n";
    assert_eq!(run(SRC).expect("non-val delegation compiles + runs"), "OK");
}

#[test]
fn nonval_param_multiple_delegations() {
    const SRC: &str = "interface A { fun a(): String }\n\
interface B { fun b(): String }\n\
class IA : A { override fun a() = \"a\" }\n\
class IB : B { override fun b() = \"b\" }\n\
class C(x: A, y: B) : A by x, B by y\n\
fun box(): String { val c = C(IA(), IB()); return if (c.a() + c.b() == \"ab\") \"OK\" else \"fail\" }\n";
    assert_eq!(
        run(SRC).expect("multiple non-val delegations compile + run"),
        "OK"
    );
}

#[test]
fn named_class_expression_delegate_is_evaluated_in_its_constructor() {
    const SRC: &str = "interface A { fun value(): String }\n\
class Impl : A { override fun value(): String = \"OK\" }\n\
class C : A by Impl()\n\
fun box(): String = C().value()\n";
    assert_eq!(
        run(SRC).expect("named expression delegation compiles + runs"),
        "OK"
    );
}

#[test]
fn anonymous_object_expression_delegate_is_a_constructor_argument() {
    const SRC: &str = "interface A { fun value(): String }\n\
class Impl : A { override fun value(): String = \"OK\" }\n\
fun box(): String = object : A by Impl() {}.value()\n";
    assert_eq!(
        run(SRC).expect("anonymous expression delegation compiles + runs"),
        "OK"
    );
}

#[test]
fn local_named_class_delegate_uses_its_lexical_value() {
    const SRC: &str = "interface A { fun value(): String }\n\
class Impl : A { override fun value(): String = \"OK\" }\n\
fun box(): String {\n\
    val delegate = Impl()\n\
    class Local : A by delegate\n\
    return Local().value()\n\
}\n";
    assert_eq!(
        run(SRC).expect("local lexical delegation compiles + runs"),
        "OK"
    );
}

#[test]
fn delegation_forwards_same_name_overloads() {
    const SRC: &str = "interface A { fun foo(value: String): String }\n\
interface B { fun foo(value: Any): Any }\n\
class IA : A { override fun foo(value: String) = \"O\" }\n\
class IB : B { override fun foo(value: Any): Any = \"K\" }\n\
class C(val a: A, val b: B) : A by a, B by b\n\
fun box(): String { val c = C(IA(), IB()); return c.foo(\"\") + c.foo(1) }\n";
    assert_eq!(run(SRC).expect("delegated overloads compile + run"), "OK");
}

/// Delegation to an interface that EXTENDS another interface (`Second : First`, `C : Second by s`):
/// the forwarders must cover `First`'s inherited methods too, not just `Second`'s own — otherwise the
/// inherited method stays abstract (an `AbstractMethodError`).
#[test]
fn delegation_forwards_inherited_super_interface_methods() {
    const SRC: &str = "interface First { fun foo(): Int }\n\
interface Second : First { fun bar(): Int }\n\
class Impl : Second { override fun foo() = 1; override fun bar() = 2 }\n\
class Test(s: Second) : Second by s\n\
fun box(): String {\n\
    val t = Test(Impl())\n\
    if (t.foo() != 1) return \"f1\"\n\
    if (t.bar() != 2) return \"f2\"\n\
    if (t !is First) return \"f3\"\n\
    return \"OK\"\n\
}\n";
    assert_eq!(
        run(SRC).expect("delegation to a sub-interface forwards inherited methods"),
        "OK"
    );
}

/// Property accessors live in the semantic property table rather than the ordinary method table.
/// Delegation must therefore synthesize their forwarders explicitly; otherwise the class verifies but
/// throws `AbstractMethodError` when the interface getter is invoked. This is the minimized
/// multiplatform corpus regression: the delegated class is declared against the expect interface and
/// must still implement the actual interface's accessor ABI.
#[test]
fn delegation_forwards_interface_property_accessors() {
    const COMMON: &str = "// LANGUAGE: +MultiPlatformProjects\n\
expect interface Base { val s: String }\n\
class Delegated<T>(val base: Base) : Base by base\n";
    const PLATFORM: &str = "// LANGUAGE: +MultiPlatformProjects\n\
actual interface Base { actual val s: String }\n\
class Impl : Base { override val s: String = \"K\" }\n\
fun box(): String {\n\
    val delegated = Delegated<Int>(Impl())\n\
    return delegated.s\n\
}\n";
    assert_eq!(
        common::compile_and_run_files_with_stdlib(&[("Common", COMMON), ("Platform", PLATFORM),])
            .expect("delegation forwards interface property accessors"),
        "K"
    );
}

/// A delegation forwarder has no source declaration of its own, but it still occupies the class's
/// physical method namespace. Its scalar result is boxed when it implements a type-parameter slot;
/// that boxed descriptor must clash with a member-extension property's nullable-scalar getter just
/// as it does in kotlinc.
#[test]
fn a_boxed_delegation_forwarder_clashes_with_a_member_extension_getter() {
    common::assert_error_blocks_match_kotlinc(
        &[(
            "Main.kt",
            "interface Base<T> { fun getValue(receiver: Int): T }\n\
             interface Boxed : Base<Int> { override fun getValue(receiver: Int): Int }\n\
             class Impl : Boxed { override fun getValue(receiver: Int): Int = receiver }\n\
             class C(impl: Boxed) : Boxed by impl {\n\
             \x20   val Int.value: Int? get() = null\n\
             }\n",
        )],
        &[],
    );
}

/// A stored property's default getter is emitted directly from its property declaration and has no
/// `IrFunction`. It nevertheless shares the class method namespace with generated delegation
/// forwarders, so the collision inventory must compare those two representation paths.
#[test]
fn a_boxed_delegation_forwarder_clashes_with_an_implicit_property_getter() {
    common::assert_error_blocks_match_kotlinc(
        &[(
            "Main.kt",
            "interface Base<T> { fun getValue(): T }\n\
             interface Boxed : Base<Int> { override fun getValue(): Int }\n\
             class Impl : Boxed { override fun getValue(): Int = 1 }\n\
             class C(impl: Boxed) : Boxed by impl {\n\
             \x20   val value: Int? = null\n\
             }\n",
        )],
        &[],
    );
}

/// Emission compares an existing delegation method by its selected physical descriptor, not by
/// the pre-boxing IR return. A primitive property getter therefore remains present beside the
/// boxed implementation method and its erased bridge when all three slots are distinct.
#[test]
fn a_primitive_property_getter_survives_a_boxed_delegation_forwarder() {
    const SRC: &str = "interface Base<T> { fun getValue(): T }\n\
interface Boxed : Base<Int> { override fun getValue(): Int }\n\
class Impl : Boxed { override fun getValue(): Int = 1 }\n\
class C(impl: Boxed) : Boxed by impl { val value: Int = 2 }\n\
fun box(): String {\n\
    val c = C(Impl())\n\
    val base: Base<Int> = c\n\
    if (c.getValue() != 1) return \"direct\"\n\
    if (base.getValue() != 1) return \"base\"\n\
    if (c.value == 0) return \"property-zero\"\n\
    if (c.value == 1) return \"property-one\"\n\
    if (c.value != 2) return \"property-other\"\n\
    return \"OK\"\n\
}\n";
    assert_eq!(
        run(SRC).expect("all distinct physical getters are emitted"),
        "OK"
    );
}

#[test]
fn primitive_property_and_boxed_delegation_getters_match_kotlinc_descriptors() {
    const SRC: &str = "interface Base<T> { fun getValue(): T }\n\
interface Boxed : Base<Int> { override fun getValue(): Int }\n\
class Impl : Boxed { override fun getValue(): Int = 1 }\n\
class C(impl: Boxed) : Boxed by impl { val value: Int = 2 }\n";
    let classes = common::expect_classes_with_stdlib(SRC, "DistinctDelegatedGetters");
    let Some(reference) = common::kotlinc_library(SRC) else {
        return;
    };
    let (_, emitted) = classes
        .iter()
        .find(|(name, _)| name == "C")
        .expect("krusty emits C");
    let reference = std::fs::read(reference.join("C.class")).expect("kotlinc emits C");
    let getters = |bytes: &[u8]| {
        declared_methods(bytes)
            .into_iter()
            .filter(|method| method.starts_with("getValue "))
            .fold(std::collections::BTreeMap::new(), |mut counts, method| {
                *counts.entry(method).or_insert(0usize) += 1;
                counts
            })
    };
    let expected = std::collections::BTreeMap::from([
        ("getValue ()I".to_string(), 1),
        ("getValue ()Ljava/lang/Integer;".to_string(), 1),
        ("getValue ()Ljava/lang/Object;".to_string(), 1),
    ]);
    assert_eq!(getters(emitted), expected);
    assert_eq!(getters(emitted), getters(&reference));
}

/// Generic forwarders retain their declaration type parameters and non-default bounds in the
/// detailed clash diagnostic instead of looking like an unresolved use of the type parameter.
#[test]
fn a_generic_delegation_forwarder_renders_its_type_parameter_bound() {
    common::assert_error_blocks_match_kotlinc(
        &[(
            "Main.kt",
            "interface Base { fun <T : Any> getValue(): T }\n\
             class C(base: Base) : Base by base { val value: Any? = null }\n",
        )],
        &[],
    );
}

/// Kotlin renders a callable type parameter's first bound inline and each additional bound in a
/// trailing `where` clause, including on a generated delegation forwarder.
#[test]
fn a_generic_delegation_forwarder_renders_additional_bounds_in_a_where_clause() {
    common::assert_error_blocks_match_kotlinc(
        &[(
            "Main.kt",
            "interface Base { fun <`class`> getValue(): `class` where `class` : CharSequence, `class` : Comparable<`class`> }\n\
             class C(base: Base) : Base by base { val value: CharSequence? = null }\n",
        )],
        &[],
    );
}

/// An implicit stored-property accessor has no `IrFunction`, so its class-owned type parameter
/// must still use Kotlin identifier escaping when it is listed beside a delegation forwarder.
#[test]
fn an_implicit_property_getter_escapes_its_class_type_parameter() {
    common::assert_error_blocks_match_kotlinc(
        &[(
            "Main.kt",
            "interface Base { fun getValue(): Any? }\n\
             class C<`T value`>(base: Base, x: `T value`) : Base by base {\n\
                 val value: `T value` = x\n\
             }\n",
        )],
        &[],
    );
}

/// Delegated property accessors retain property semantics in clash diagnostics: their callable
/// spelling is `<get-name>`/`<set-name>`, and a setter's final parameter is `<set-?>` rather than an
/// ordinary source value parameter.
#[test]
fn delegated_property_forwarders_render_accessor_clashes() {
    common::assert_error_blocks_match_kotlinc(
        &[(
            "Main.kt",
            "interface Read { val foo: Int }\n\
             class ReadImpl(override val foo: Int) : Read\n\
             class Getter(read: Read) : Read by read { fun getFoo(): Int = 0 }\n\
             interface Mutable { var bar: Int }\n\
             class MutableImpl(override var bar: Int) : Mutable\n\
             class Setter(mutable: Mutable) : Mutable by mutable {\n\
             \x20   fun setBar(value: Int) {}\n\
             }\n",
        )],
        &[],
    );
}

/// Delegation to a generic interface instantiated with a REFERENCE type argument (`A<String> by a`):
/// the interface method `foo(): T` erases to `Object`, so a raw forward through the synthesized field
/// is correct (the unbox/checkcast happens at the call site). The non-`val` param uses a `$$delegate_N`.
#[test]
fn generic_reference_arg_delegation_forwards() {
    const SRC: &str = "interface A<T> { fun foo(): T }\n\
class B : A<String> { override fun foo() = \"OK\" }\n\
class C(a: A<String>) : A<String> by a\n\
fun box(): String {\n\
    val c = C(B())\n\
    val a: A<String> = c\n\
    if (c.foo() != \"OK\") return \"f1 ${c.foo()}\"\n\
    if (a.foo() != \"OK\") return \"f2 ${a.foo()}\"\n\
    return \"OK\"\n\
}\n";
    assert_eq!(
        run(SRC).expect("generic reference-arg delegation compiles + runs"),
        "OK"
    );
}

/// Source for the forwarder-ORDER tests below: a delegated interface with more than one method, so a
/// hash-ordered walk of the interface's member table can observe more than one emission order.
const MULTI_MEMBER_SRC: &str = "interface Base {\n\
    fun foo(): String\n\
    fun bar(): String\n\
}\n\
class Impl : Base {\n\
    override fun foo() = \"O\"\n\
    override fun bar() = \"K\"\n\
}\n\
class DelegatedImpl(val d: Base) : Base by d\n\
fun box(): String {\n\
    val x = DelegatedImpl(Impl())\n\
    return x.foo() + x.bar()\n\
}\n";

/// The names of `DelegatedImpl`'s forwarders, in emission order, from one compile of
/// [`MULTI_MEMBER_SRC`].
fn forwarder_order() -> (Vec<String>, Vec<u8>) {
    let classes = common::expect_classes_with_stdlib(MULTI_MEMBER_SRC, "DelegOrder");
    let (_, bytes) = classes
        .iter()
        .find(|(n, _)| n.ends_with("DelegatedImpl"))
        .expect("DelegatedImpl emitted");
    let info = krusty::jvm::classreader::parse_class(bytes).expect("DelegatedImpl parses");
    let order = info
        .methods
        .iter()
        .filter(|m| m.name == "foo" || m.name == "bar")
        .map(|m| m.name.clone())
        .collect();
    (order, bytes.clone())
}

/// Delegation forwarders are emitted in the delegated interface's DECLARATION order — kotlinc's order,
/// and the only one that is stable across processes. Reading the interface's members out of a hash map
/// made the order (and with it constant-pool intern order and the emitted bytes) depend on the hash
/// seed.
#[test]
fn forwarders_follow_interface_declaration_order() {
    assert_eq!(
        forwarder_order().0,
        vec!["foo".to_string(), "bar".to_string()]
    );
}

/// Repeated compiles of the same source emit byte-identical classes. Each compile builds fresh symbol
/// tables, so a hash-ordered member walk shows up here as differing bytes within a single process.
#[test]
fn forwarder_emission_is_byte_deterministic() {
    let (first_order, first_bytes) = forwarder_order();
    for i in 1..16 {
        let (order, bytes) = forwarder_order();
        assert_eq!(order, first_order, "forwarder order differs on compile {i}");
        // A pure intern-order flip leaves the class the same SIZE, so name the first differing
        // offset — the lengths alone would carry no signal in exactly the case this test catches.
        if bytes != first_bytes {
            let at = bytes
                .iter()
                .zip(&first_bytes)
                .position(|(a, b)| a != b)
                .unwrap_or_else(|| first_bytes.len().min(bytes.len()));
            panic!(
                "DelegatedImpl bytes differ on compile {i}: first difference at offset {at} \
                 ({} vs {} bytes total)",
                bytes.len(),
                first_bytes.len()
            );
        }
    }
}

#[test]
fn forwarders_preserve_function_property_interleaving() {
    const SRC: &str = "interface Base {\n\
    val first: String\n\
    fun middle(): String\n\
    val last: String\n\
}\n\
class Impl : Base {\n\
    override val first = \"O\"\n\
    override fun middle() = \"K\"\n\
    override val last = \"!\"\n\
}\n\
class DelegatedImpl(val d: Base) : Base by d\n\
fun box(): String = DelegatedImpl(Impl()).first + DelegatedImpl(Impl()).middle()\n";
    let classes = common::expect_classes_with_stdlib(SRC, "DelegMixedOrder");
    let (_, bytes) = classes
        .iter()
        .find(|(name, _)| name.ends_with("DelegatedImpl"))
        .expect("DelegatedImpl emitted");
    let info = krusty::jvm::classreader::parse_class(bytes).expect("DelegatedImpl parses");
    let order = info
        .methods
        .iter()
        .filter(|method| matches!(method.name.as_str(), "getFirst" | "middle" | "getLast"))
        .map(|method| method.name.clone())
        .collect::<Vec<_>>();
    assert_eq!(order, ["getFirst", "middle", "getLast"]);
    if let Some(reference) = common::kotlinc_library(SRC) {
        let bytes = std::fs::read(reference.join("DelegatedImpl.class"))
            .expect("read kotlinc DelegatedImpl");
        let info =
            krusty::jvm::classreader::parse_class(&bytes).expect("kotlinc DelegatedImpl parses");
        let reference_order = info
            .methods
            .iter()
            .filter(|method| matches!(method.name.as_str(), "getFirst" | "middle" | "getLast"))
            .map(|method| method.name.clone())
            .collect::<Vec<_>>();
        assert_eq!(
            order, reference_order,
            "forwarder order differs from kotlinc"
        );
    }
}

/// A `val`-param delegate to a PRIMITIVE-instantiated generic interface (`A<Long> by a`) forwards
/// through its own typed field and is handled correctly. (A non-`val`-param primitive instantiation is
/// skipped — the erased forwarder mis-boxes an `int` literal as `Integer` for a `Long` parameter.)
#[test]
fn generic_primitive_valparam_delegation_forwards() {
    const SRC: &str = "interface A<T> { fun foo(t: T): String }\n\
class B : A<Long> { override fun foo(t: Long) = if (t == 42L) \"OK\" else \"fail $t\" }\n\
class C(val a: A<Long>) : A<Long> by a\n\
fun box(): String = C(B()).foo(42L)\n";
    assert_eq!(
        run(SRC).expect("val-param primitive generic delegation compiles + runs"),
        "OK"
    );
}

#[test]
fn classpath_char_sequence_delegation_uses_published_forwarders() {
    const SRC: &str = r#"
        private class Text(private val value: String) : CharSequence by value

        fun box(): String {
            val text: CharSequence = Text("OK")
            return if (text.length == 2 && text[1] == 'K' && text.subSequence(0, 2) == "OK") {
                "OK"
            } else {
                "fail"
            }
        }
    "#;
    assert_eq!(
        run(SRC).expect("classpath CharSequence delegation compiles and runs"),
        "OK"
    );
}

#[test]
fn generic_classpath_comparable_delegation_keeps_applied_parameter_type() {
    const SRC: &str = r#"
        private class BooleanWrap(private val value: Boolean) : Comparable<Boolean> by value

        fun box(): String =
            if (BooleanWrap(false).compareTo(true) < 0) "OK" else "fail"
    "#;
    assert_eq!(
        run(SRC).expect("generic classpath delegation compiles and runs"),
        "OK"
    );
}

#[test]
fn dependency_interface_delegation_uses_opaque_external_targets() {
    const LIB: &str = r#"
        package api

        interface Echo<T> {
            fun echo(value: T): T
        }

        class EchoImpl : Echo<String> {
            override fun echo(value: String): String = value
        }
    "#;
    const MAIN: &str = r#"
        import api.Echo
        import api.EchoImpl

        private class EchoDelegate(delegate: Echo<String>) : Echo<String> by delegate

        fun box(): String = EchoDelegate(EchoImpl()).echo("OK")
    "#;
    let Some(output) = common::expect_box_run_against_kotlinc(LIB, MAIN) else {
        return;
    };
    assert_eq!(output, "OK");
}

#[test]
fn dependency_generic_property_delegation_uses_the_published_declaration() {
    const LIB: &str = r#"
        package api

        interface Shelf<T> {
            var item: T
        }

        class ShelfImpl(override var item: String) : Shelf<String>
    "#;
    const MAIN: &str = r#"
        import api.Shelf
        import api.ShelfImpl

        private class ShelfDelegate(delegate: Shelf<String>) : Shelf<String> by delegate

        fun box(): String {
            val shelf: Shelf<String> = ShelfDelegate(ShelfImpl("fail"))
            shelf.item = "OK"
            return shelf.item
        }
    "#;
    let Some(output) = common::expect_box_run_against_kotlinc(LIB, MAIN) else {
        return;
    };
    assert_eq!(output, "OK");
}

/// A delegated property whose interface declares it through a type parameter keeps kotlinc's shape:
/// open accessors with the applied type plus bridges with the erased one. Without the bridges a
/// read or write through the interface type fails with `AbstractMethodError`.
const GENERIC_PROPERTY_SRC: &str =
    include_str!("box_regressions/delegatedGenericPropertyIsReachableThroughTheInterface.kt");

#[test]
fn delegated_generic_property_accessors_match_kotlinc() {
    let classes = common::expect_classes_with_stdlib(GENERIC_PROPERTY_SRC, "Crate");
    let Some(reference) = common::kotlinc_library(GENERIC_PROPERTY_SRC) else {
        return;
    };
    let accessors = |bytes: &[u8]| {
        krusty::jvm::classreader::parse_class(bytes)
            .expect("class parses")
            .methods
            .into_iter()
            .filter(|method| method.name != "<init>")
            .map(|method| (method.name, method.descriptor, method.access))
            .collect::<Vec<_>>()
    };
    // `Meter` forwards a primitive over a type parameter: kotlinc's forwarder returns the wrapper.
    for class in ["Crate", "Meter"] {
        let (_, emitted) = classes
            .iter()
            .find(|(name, _)| name == class)
            .unwrap_or_else(|| panic!("krusty emits {class}"));
        let expected = std::fs::read(reference.join(format!("{class}.class")))
            .unwrap_or_else(|_| panic!("kotlinc emits {class}"));
        assert_eq!(accessors(emitted), accessors(&expected), "{class}");
    }
}

const PLATFORM_DEFAULT_SRC: &str = "class Table<K, V>(val map: MutableMap<K, V>) : MutableMap<K, V> by map\n\
class Transform(f: java.util.function.Function<String, String>) : java.util.function.Function<String, String> by f\n\
interface Named { fun name(): String = \"default\" }\n\
class Renamed(n: Named) : Named by n\n\
fun box(): String {\n\
    val table = Table(java.util.HashMap<String, String>())\n\
    table.put(\"k\", \"O\")\n\
    val renamed = Renamed(object : Named { override fun name() = \"K\" })\n\
    val transform = Transform(java.util.function.Function { it })\n\
    return table.getOrDefault(\"k\", \"x\") + renamed.name() + transform.apply(\"\")\n\
}\n";

/// The methods a class declares, as `name descriptor`. A set: member ORDER is a separate parity
/// concern, and this test is about which forwarders exist.
fn declared_methods(bytes: &[u8]) -> std::collections::BTreeSet<String> {
    krusty::jvm::classreader::parse_class(bytes)
        .expect("class parses")
        .methods
        .iter()
        .map(|method| format!("{} {}", method.name, method.descriptor))
        .collect()
}

/// kotlinc never forwards an implemented Java method (the JDK defaults `Map.compute`,
/// `Function.andThen`, …) or an implemented builtin mapped to one (`Map.getOrDefault`); forwarding
/// them duplicated `getOrDefault` and failed class loading. An implemented Kotlin interface member
/// is still forwarded.
#[test]
fn delegation_keeps_platform_default_methods_inherited() {
    assert_eq!(
        common::expect_box_run_with_stdlib(PLATFORM_DEFAULT_SRC, "DelegPlatformDefaults"),
        "OK"
    );
    let classes = common::expect_classes_with_stdlib(PLATFORM_DEFAULT_SRC, "DelegPlatformDefaults");
    let reference =
        common::kotlinc_library(PLATFORM_DEFAULT_SRC).expect("kotlinc compiles the reference");
    for class in ["Table", "Transform", "Renamed"] {
        let (_, bytes) = classes
            .iter()
            .find(|(name, _)| name == class)
            .unwrap_or_else(|| panic!("{class} emitted"));
        let expected = std::fs::read(reference.join(format!("{class}.class")))
            .unwrap_or_else(|error| panic!("kotlinc emits {class}: {error}"));
        assert_eq!(
            declared_methods(bytes),
            declared_methods(&expected),
            "{class} declares different methods than kotlinc"
        );
    }
}

const PROPERTY_DELEGATE_SRC: &str = "interface Greeter { fun greet(): String }\n\
open class Impl(private val text: String) : Greeter { override fun greet() = text }\n\
class Shared(val greeter: Greeter) : Greeter by greeter\n\
class Hidden(private val greeter: Greeter) : Greeter by greeter\n\
class Narrow(val impl: Impl) : Greeter by impl\n\
class Mutable(var greeter: Greeter) : Greeter by greeter\n\
class Other(val kept: Greeter, delegate: Greeter) : Greeter by delegate\n\
class Second(val first: Greeter, val second: Greeter) : Greeter by second\n\
fun local(suffix: String): Greeter {\n\
    class Captured(val first: Greeter, val second: Greeter) : Greeter by second {\n\
        fun tail() = suffix\n\
    }\n\
    val captured = Captured(Impl(\"x\"), Impl(\"\"))\n\
    return Impl(captured.greet() + captured.tail())\n\
}\n\
fun box(): String =\n\
    Shared(Impl(\"O\")).greet() + Hidden(Impl(\"K\")).greet() + Narrow(Impl(\"\")).greet() +\n\
        Mutable(Impl(\"\")).greet() + Other(Impl(\"x\"), Impl(\"\")).greet() +\n\
        Second(Impl(\"x\"), Impl(\"\")).greet() + local(\"\").greet()\n";

/// The fields a class declares, in classfile order, as `access name descriptor`.
fn declared_fields(bytes: &[u8]) -> Vec<String> {
    krusty::jvm::classreader::parse_class(bytes)
        .expect("class parses")
        .fields
        .iter()
        .map(|field| format!("{:#06x} {} {}", field.access, field.name, field.descriptor))
        .collect()
}

/// kotlinc delegates through a primary-constructor `val` property's own backing field and
/// synthesizes `$$delegate_N` only for any other delegate (a `var` property, a plain parameter).
#[test]
fn a_constructor_val_property_delegate_reuses_its_field() {
    assert_eq!(
        common::expect_box_run_with_stdlib(PROPERTY_DELEGATE_SRC, "DelegPropertyField"),
        "OK"
    );
    assert_fields_match_kotlinc(
        PROPERTY_DELEGATE_SRC,
        "DelegPropertyField",
        &[
            ("Shared", "Shared"),
            ("Hidden", "Hidden"),
            ("Narrow", "Narrow"),
            ("Mutable", "Mutable"),
            ("Other", "Other"),
            ("Second", "Second"),
            // The local class is named after its file, which each compiler receives under its own stem.
            (
                "DelegPropertyFieldKt$local$Captured",
                "LibKt$local$Captured",
            ),
        ],
    );
}

/// Compares each class's declared fields with kotlinc's, as (krusty class, kotlinc class) pairs.
fn assert_fields_match_kotlinc(src: &str, stem: &str, classes: &[(&str, &str)]) {
    let emitted = common::expect_classes_with_stdlib(src, stem);
    let reference = common::kotlinc_library(src).expect("kotlinc compiles the reference");
    for &(class, reference_class) in classes {
        let (_, bytes) = emitted
            .iter()
            .find(|(name, _)| name == class)
            .unwrap_or_else(|| panic!("{class} emitted"));
        let expected = std::fs::read(reference.join(format!("{reference_class}.class")))
            .unwrap_or_else(|error| panic!("kotlinc emits {reference_class}: {error}"));
        assert_eq!(
            declared_fields(bytes),
            declared_fields(&expected),
            "{class} declares different fields than kotlinc"
        );
    }
}

const PARENTHESIZED_DELEGATE_SRC: &str = "class Mark(val code: Int)\n\
interface Greeter { fun greet(): Mark }\n\
class Impl(private val mark: Mark) : Greeter { override fun greet() = mark }\n\
class Wrapped(val greeter: Greeter) : Greeter by (greeter)\n\
class Nested(val greeter: Greeter) : Greeter by ((greeter)) {\n\
    fun extra() = 1\n\
}\n\
class Parameter(greeter: Greeter) : Greeter by (greeter)\n\
fun box(): String {\n\
    val total = Wrapped(Impl(Mark(1))).greet().code +\n\
        Nested(Impl(Mark(2))).greet().code +\n\
        Parameter(Impl(Mark(4))).greet().code +\n\
        Last(Impl(Mark(8))).greet().code\n\
    return if (total == 15) \"OK\" else \"FAIL\"\n\
}\n\
class Last(val greeter: Greeter) : Greeter by greeter";

/// Parentheses around a delegate name leave it the same delegate: kotlinc still reuses a `val`
/// property's field and still synthesizes `$$delegate_N` for a plain parameter. A bare name that
/// ends the file is the same form as one followed by a newline.
#[test]
fn a_parenthesized_delegate_name_is_the_same_delegate() {
    assert_eq!(
        common::expect_box_run_with_stdlib(PARENTHESIZED_DELEGATE_SRC, "DelegParenthesized"),
        "OK"
    );
    assert_fields_match_kotlinc(
        PARENTHESIZED_DELEGATE_SRC,
        "DelegParenthesized",
        &[
            ("Wrapped", "Wrapped"),
            ("Nested", "Nested"),
            ("Parameter", "Parameter"),
            ("Last", "Last"),
        ],
    );
}

/// A forwarder has no source line of its own, but kotlinc still gives it a local-variable table
/// naming its receiver and each parameter, for a function and for a property accessor alike.
#[test]
fn delegation_forwarders_name_their_receiver_and_parameters() {
    let source = "interface Named {
    fun greet(times: Int, name: String): String
    var title: String
    fun reset()
}

class Forwarding(named: Named) : Named by named
";
    common::assert_class_code_matches_kotlinc("forwarder_locals", source, "Forwarding");
}

const TWO_DELEGATES_SRC: &str = "interface Log { fun log(message: String) }\n\
interface Store<T> { fun save(content: T) }\n\
class Both(log: Log, store: Store<String>) : Log by log, Store<String> by store\n\
fun box(): String = \"OK\"\n";

/// kotlinc stores each delegate in its field in declaration order, first thing in the constructor.
#[test]
fn delegates_are_stored_in_declaration_order() {
    let comparison = common::compare_with_kotlinc_plugin(
        "TwoDelegates",
        TWO_DELEGATES_SRC,
        "Both",
        &[common::stdlib_jar()],
        "17",
        &[],
    )
    .expect("reference kotlinc and javap are provisioned");
    let header = "public Both(Log, Store<java.lang.String>);";
    let constructor = common::method_block(&comparison.reference, header);
    assert!(!constructor.is_empty(), "kotlinc declares {header}");
    assert_eq!(
        common::method_block(&comparison.krusty, header),
        constructor
    );
}

const CONTEXT_MEMBER_SRC: &str = "// LANGUAGE: +ContextParameters\n\
interface Log { fun log(message: String): String }\n\
interface Store<T> {\n\
\x20   context(log: Log)\n\
\x20   fun save(content: T): String\n\
}\n\
context(log: Log, store: Store<String>)\n\
fun operation(): String = store.save(\"K\")\n\
class Both(log: Log, store: Store<String>) : Log by log, Store<String> by store {\n\
\x20   fun run(): String = operation()\n\
}\n\
class Prefix : Log { override fun log(message: String): String = \"O\" + message }\n\
class Saver : Store<String> {\n\
\x20   context(log: Log)\n\
\x20   override fun save(content: String): String = log.log(content)\n\
}\n\
fun box(): String = Both(Prefix(), Saver()).run()\n";

/// A delegated member with a context parameter forwards it as the leading argument, as the context
/// value it is.
#[test]
fn a_context_parameter_member_is_delegated() {
    let comparison = common::compare_with_kotlinc_plugin(
        "ContextDelegation",
        CONTEXT_MEMBER_SRC,
        "Both",
        &[common::stdlib_jar()],
        "17",
        &common::language_directives::kotlinc_args(CONTEXT_MEMBER_SRC),
    )
    .expect("reference kotlinc and javap are provisioned");
    let marker = "save(Log, java.lang.String)";
    // The instructions only: the scan would otherwise run on into the forwarder's debug tables and
    // parameter annotations, whose rows carry no opcode.
    let instructions = |disassembly: &str| {
        common::method_instructions(disassembly, marker)
            .into_iter()
            .take_while(|row| !row.ends_with(": #"))
            .collect::<Vec<_>>()
    };
    let forwarder = instructions(&comparison.reference);
    assert!(!forwarder.is_empty(), "kotlinc declares {marker}");
    assert_eq!(instructions(&comparison.krusty), forwarder);
    common::expect_box_same_as_kotlinc(CONTEXT_MEMBER_SRC, "ContextDelegationRun");
}

const DELEGATION_MEMBERS_SRC: &str = "class Result\n\
class Left\n\
class Right\n\
interface I {\n\
\x20   fun m(): Result\n\
\x20   fun b(x: Left): Result\n\
\x20   fun b()\n\
\x20   fun b(y: Right)\n\
\x20   fun b(result: Result, left: Left)\n\
\x20   val zp: Result\n\
\x20   var ap: Left\n\
}\n\
interface K { fun c() }\n\
class Final(i: I, k: K) : K by k, I by i {\n\
\x20   val own = 1\n\
\x20   fun z() = 2\n\
\x20   fun a() = 3\n\
}\n\
abstract class Open(i: I) : I by i\n";

/// kotlinc stores a delegate in a synthetic field, gives each forwarder its receiver and
/// parameters as locals, and records the forwarders in `@Metadata` as open DELEGATION members after
/// the class's own declarations: functions, then properties, each sorted by name, then return type,
/// then value parameters.
#[test]
fn delegation_members_are_published_like_kotlinc() {
    for class in ["Final", "Open"] {
        common::assert_class_matches_kotlinc("DelegationMembers", DELEGATION_MEMBERS_SRC, class);
    }
}

/// A class of another module implements an interface through its superclass's delegation: the
/// forwarder the dependency's `@Metadata` records is the implementation.
#[test]
fn a_dependency_superclass_delegation_implements_the_interface() {
    const LIB: &str = "object Mark\n\
    interface A {\n\
    \x20   fun foo(): Mark\n\
    }\n\
    abstract class B(a: A) : A by a\n";
    const MAIN: &str = "class AImpl : A {\n\
    \x20   override fun foo(): Mark = Mark\n\
    }\n\
    class C : B(AImpl())\n\
    fun box(): String = if (C().foo() === Mark) \"OK\" else \"fail\"\n";
    common::expect_box_ok_against("dependency_superclass_delegation", LIB, MAIN);
}

/// A class that owns a signature default is re-entered by the Pass-1 SignatureDefaults check,
/// whose primary-constructor header walk evaluates the `super(…)` arguments and each delegation
/// value. Those header expressions must survive retained-syntax compaction; a dropped delegation
/// value crashed the checker on the Kotlin monorepo's `SmartPrinter` shape.
#[test]
fn delegation_with_a_secondary_constructor_default() {
    const SRC: &str = "interface Iface { fun f(): String }\n\
class Impl : Iface { override fun f(): String = \"OK\" }\n\
class Deleg private constructor(private val p: Impl) : Iface by p {\n\
\x20   constructor(tag: String = \"d\") : this(Impl())\n\
}\n\
fun box(): String = Deleg().f()\n";
    common::expect_box_same_as_kotlinc(SRC, "RetainedDefaultClassHeaders");
}

const JAVA_MEMBER_OVERRIDE: &str = "import java.util.function.Consumer

class Recording<T>(private val delegate: Consumer<T>) : Consumer<T> by delegate {
    var seen: T? = null
    override fun accept(t: T) {
        seen = t
        delegate.accept(t)
    }
}

class Reversed(private val order: Comparator<String>) : Comparator<String> by order {
    override fun compare(a: String, b: String): Int = -order.compare(a, b)
}

fun box(): String {
    val recording = Recording<String>(Consumer { })
    recording.accept(\"a\")
    val reversed = Reversed(naturalOrder())
    return if (recording.seen == \"a\" && reversed.compare(\"a\", \"b\") > 0) \"OK\" else \"fail\"
}
";

/// A class's own override of a delegated Java member (`accept(p0: T!)`, `compare(p0: String!, …)`)
/// takes its slot under the shared override rule, which reads `T` and `String` as overriding the
/// flexible Java parameters. Delegation therefore writes no forwarder beside it, as kotlinc does.
#[test]
fn an_explicit_override_of_a_delegated_java_member_replaces_its_forwarder() {
    common::expect_box_same_as_kotlinc(JAVA_MEMBER_OVERRIDE, "JavaMemberDelegationOverride");
    common::assert_classes_identical_to_kotlinc(
        "JavaMemberDelegationOverride",
        JAVA_MEMBER_OVERRIDE,
        &["Recording", "Reversed"],
    );
}

const JAVA_DECLARATION_FIRST: &str = "import java.util.function.Predicate

interface Check {
    fun test(t: String): Boolean
}

interface Both : Predicate<String>, Check

class Short : Both {
    override fun test(t: String): Boolean = t.length < 3
}

class Forwarding(both: Both) : Both by both

fun box(): String {
    val forwarding = Forwarding(Short())
    val check: Check = forwarding
    val predicate: Predicate<String> = forwarding
    return if (check.test(\"a\") && !predicate.test(\"long\")) \"OK\" else \"fail\"
}
";

/// With `Predicate` listed first, the forwarder forwards its `test(p0)`, but `Check` declares the
/// parameter non-null `String` rather than `String!`. kotlinc's forwarder therefore checks it for
/// null, and so does krusty's.
#[test]
fn a_forwarder_checks_a_parameter_its_kotlin_declaration_makes_non_null() {
    common::expect_box_same_as_kotlinc(JAVA_DECLARATION_FIRST, "JavaDeclarationFirstDelegation");
    common::assert_classes_identical_to_kotlinc(
        "JavaDeclarationFirstDelegation",
        JAVA_DECLARATION_FIRST,
        &["Forwarding"],
    );
}

#[test]
fn interface_delegation_skips_private_members_and_matches_kotlinc() {
    let source = include_str!("box_regressions/interfaceDelegationSkipsPrivateMembers.kt");
    let classes = common::classes_against_kotlinc_module(&[(
        "InterfaceDelegationSkipsPrivateMembers.kt",
        source,
    )]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
    common::expect_box_ok_with_stdlib(source, "InterfaceDelegationSkipsPrivateMembers");
}

#[test]
fn interface_delegation_skips_private_members_from_classpath_jar() {
    const LIB: &str = r#"package lib

interface LibApi {
    val tag: String

    fun summary(): String =
        privHelper() + "|" + privProp + "|" + tag.privExt() + "|" + tag.privExtProp

    private fun privHelper(): String = "Lib.fn:$tag"
    private val privProp: String
        get() = "Lib.prop:$tag"

    private fun String.privExt(): String = "Lib.ext:$this"
    private val String.privExtProp: String
        get() = "Lib.extProp:$this"

    fun format(x: String): String = format(x.length)
    private fun format(x: Int): String = "Lib.len:$x"

    open class Impl(override val tag: String = "impl") : LibApi {
        private fun privHelper(): String = "Impl.fn"
        private val privProp: String
            get() = "Impl.prop"
    }
}
"#;
    const USE: &str = r#"import lib.LibApi

class DelegDirect(val d: LibApi) : LibApi by d {
    private fun privHelper(): String = "Direct.fn"
    private val privProp: String
        get() = "Direct.prop"

    fun own(): String = privHelper() + "|" + privProp
}

class DelegImpl : LibApi by LibApi.Impl("impl") {
    private fun privHelper(): String = "DelegImpl.fn"
    private val privProp: String
        get() = "DelegImpl.prop"

    fun own(): String = privHelper() + "|" + privProp
}

fun box(): String {
    val direct = DelegDirect(LibApi.Impl("d"))
    val expectedDirect = "Lib.fn:d|Lib.prop:d|Lib.ext:d|Lib.extProp:d"
    if (direct.summary() != expectedDirect) return "fail direct: ${direct.summary()}"
    if (direct.format("abc") != "Lib.len:3") return "fail direct.format: ${direct.format("abc")}"
    if (direct.own() != "Direct.fn|Direct.prop") return "fail direct.own: ${direct.own()}"

    val impl = DelegImpl()
    val expectedImpl = "Lib.fn:impl|Lib.prop:impl|Lib.ext:impl|Lib.extProp:impl"
    if (impl.summary() != expectedImpl) return "fail impl: ${impl.summary()}"
    if (impl.format("a") != "Lib.len:1") return "fail impl.format: ${impl.format("a")}"
    if (impl.own() != "DelegImpl.fn|DelegImpl.prop") return "fail impl.own: ${impl.own()}"

    val api: LibApi = impl
    if (api.summary() != expectedImpl) return "fail api: ${api.summary()}"
    return "OK"
}
"#;
    let libout = common::compile_lib("interface_delegation_private_lib", LIB)
        .expect("reference compiler compiles library jar");
    let classes = common::classes_against_kotlinc_module_cp(
        &[("Use.kt", USE)],
        std::slice::from_ref(&libout),
    );
    assert!(classes.reference.contains_key("DelegDirect"));
    assert!(classes.reference.contains_key("DelegImpl"));
    assert_eq!(classes.differences(), Vec::<String>::new());

    let jdk = common::jdk_modules();
    let sl = common::stdlib_jar();
    assert_eq!(
        common::expect_box_run(USE, "Use", &[libout, sl], Some(jdk.as_path())),
        "OK"
    );
}

/// A delegate that is not the delegated interface is a type mismatch at the delegate and nothing
/// more: no forwarder is generated, so none can fail to find a member.
#[test]
fn a_delegate_that_is_not_the_interface_is_only_a_type_mismatch() {
    const SRC: &str = "interface Service {\n\
    fun run()\n\
}\n\
class FromString(val delegate: String) : Service by delegate\n\
class FromBound<T : Comparable<T>>(val delegate: T) : Service by delegate\n";
    let sources = [("Main.kt", SRC)];
    let reference_args = common::language_directives::kotlinc_args(SRC);
    common::assert_error_blocks_match_kotlinc(&sources, &reference_args);
    assert!(
        !common::reference_error_blocks(&sources, &reference_args).is_empty(),
        "a delegate that does not implement the interface is an error"
    );
}
