//! A builder lambda sees the type variables of the call it is an argument of. kotlinc's PCLA lets
//! an extension whose declared receiver fixes such a variable apply to the lambda's receiver
//! (`Buildee<UserKlass>.f()` on `Buildee<FT>`), and lets that receiver constrain the variable when
//! it flows into a typed local or invoked function value.

use super::common;

const EXTENSION_FUNCTION: &str = "class Buildee<CT>\n\
    fun <FT> build(instructions: Buildee<FT>.() -> Unit): Buildee<FT> {\n\
    \x20 val buildee = Buildee<FT>()\n\
    \x20 buildee.instructions()\n\
    \x20 return buildee\n\
    }\n\
    class UserKlass\n\
    fun Buildee<UserKlass>.source() {}\n\
    fun implicitReceiver() = build { source() }\n\
    fun explicitReceiver() = build { this.source() }\n\
    fun local(): Buildee<UserKlass> {\n\
    \x20 val buildee = build { source() }\n\
    \x20 return buildee\n\
    }\n\
    fun box(): String {\n\
    \x20 implicitReceiver()\n\
    \x20 explicitReceiver()\n\
    \x20 local()\n\
    \x20 return \"OK\"\n\
    }\n";

/// An extension on `Buildee<UserKlass>` called on the builder receiver, implicitly or through
/// `this`, infers `FT = UserKlass`: the expression-bodied functions return `Buildee<UserKlass>`.
#[test]
fn an_extension_receiver_infers_the_builder_variable() {
    common::assert_class_matches_kotlinc(
        "BuilderExtensionReceiver",
        EXTENSION_FUNCTION,
        "BuilderExtensionReceiverKt",
    );
    common::expect_box_same_as_kotlinc(EXTENSION_FUNCTION, "BuilderExtensionReceiverRun");
}

const EXTENSION_PROPERTY: &str = "class Buildee<CT>\n\
    fun <FT> build(instructions: Buildee<FT>.() -> Unit): Buildee<FT> {\n\
    \x20 val buildee = Buildee<FT>()\n\
    \x20 buildee.instructions()\n\
    \x20 return buildee\n\
    }\n\
    class UserKlass\n\
    val Buildee<UserKlass>.value: UserKlass get() = UserKlass()\n\
    var Buildee<UserKlass>.variable: UserKlass get() = UserKlass(); set(value) {}\n\
    fun implicitRead() = build { value }\n\
    fun explicitRead() = build { this.variable }\n\
    fun implicitWrite(): Buildee<UserKlass> {\n\
    \x20 val buildee = build { variable = UserKlass() }\n\
    \x20 return buildee\n\
    }\n\
    fun explicitWrite(): Buildee<UserKlass> {\n\
    \x20 val buildee = build { this.variable = UserKlass() }\n\
    \x20 return buildee\n\
    }\n\
    fun box(): String {\n\
    \x20 implicitRead()\n\
    \x20 explicitRead()\n\
    \x20 implicitWrite()\n\
    \x20 explicitWrite()\n\
    \x20 return \"OK\"\n\
    }\n";

/// Reading or writing an extension property declared on `Buildee<UserKlass>` through the builder
/// receiver infers `FT = UserKlass` the same way. The comparison covers code only: the one-line
/// accessor pair's metadata getter flags differ from kotlinc independently of inference.
#[test]
fn an_extension_property_receiver_infers_the_builder_variable() {
    common::assert_class_code_matches_kotlinc(
        "BuilderExtensionProperty",
        EXTENSION_PROPERTY,
        "BuilderExtensionPropertyKt",
    );
    common::expect_box_same_as_kotlinc(EXTENSION_PROPERTY, "BuilderExtensionPropertyRun");
}

const MEMBER_SHADOWS_EXTENSION_WRITE: &str = "class B<T> { var p: Int = 0 }\n\
    fun <T> build(block: B<T>.() -> Unit): B<T> {\n\
    \x20 val b = B<T>()\n\
    \x20 b.block()\n\
    \x20 return b\n\
    }\n\
    var B<String>.p: Int get() = 0; set(value) {}\n\
    fun B<Int>.fixInt() {}\n\
    fun explicitWrite(): B<Int> = build { this.p = 1 }\n\
    fun implicitWrite(): B<Int> = build { p = 2 }\n\
    fun explicitRead(): B<Int> = build { this.p }\n\
    fun postponedWrite(): B<Int> {\n\
    \x20 val b = build { this.p = 3; fixInt() }\n\
    \x20 return b\n\
    }\n\
    fun box(): String {\n\
    \x20 if (explicitWrite().p != 1) return \"explicit\"\n\
    \x20 if (implicitWrite().p != 2) return \"implicit\"\n\
    \x20 if (explicitRead().p != 0) return \"read\"\n\
    \x20 if (postponedWrite().p != 3) return \"postponed\"\n\
    \x20 return \"OK\"\n\
    }\n";

/// A member property outranks an extension property on the builder receiver. The shadowed
/// `B<String>.p` is never selected, so it contributes no `T = String` constraint: the expected
/// `B<Int>`, or the later `fixInt()` while `T` is still postponed, alone fixes `T`, and the write
/// goes to the member.
#[test]
fn a_member_write_on_the_builder_receiver_ignores_a_shadowed_extension() {
    common::assert_class_code_matches_kotlinc(
        "BuilderMemberShadowsExtension",
        MEMBER_SHADOWS_EXTENSION_WRITE,
        "BuilderMemberShadowsExtensionKt",
    );
    common::expect_box_same_as_kotlinc(
        MEMBER_SHADOWS_EXTENSION_WRITE,
        "BuilderMemberShadowsExtensionRun",
    );
}

const SELECTED_EXTENSION_WRITE: &str = "class B<T>\n\
    fun <T> build(block: B<T>.() -> Unit): B<T> {\n\
    \x20 val b = B<T>()\n\
    \x20 b.block()\n\
    \x20 return b\n\
    }\n\
    var written = -1\n\
    var B<String>.p: Int get() = written; set(value) { written = value }\n\
    fun explicitWrite(): B<String> {\n\
    \x20 val b = build { this.p = 1 }\n\
    \x20 return b\n\
    }\n\
    fun implicitWrite(): B<String> {\n\
    \x20 val b = build { p = 2 }\n\
    \x20 return b\n\
    }\n\
    fun box(): String {\n\
    \x20 if (explicitWrite().p != 1) return \"explicit\"\n\
    \x20 if (implicitWrite().p != 2) return \"implicit\"\n\
    \x20 return \"OK\"\n\
    }\n";

/// With no member `p`, the extension on `B<String>` is the selected write target and its
/// receiver constraint infers `T = String` for the builder call.
#[test]
fn a_selected_extension_write_on_the_builder_receiver_infers_the_variable() {
    common::assert_class_code_matches_kotlinc(
        "BuilderSelectedExtensionWrite",
        SELECTED_EXTENSION_WRITE,
        "BuilderSelectedExtensionWriteKt",
    );
    common::expect_box_same_as_kotlinc(
        SELECTED_EXTENSION_WRITE,
        "BuilderSelectedExtensionWriteRun",
    );
}

const MEMBER_EXTENSION_ARGUMENT: &str = r#"interface Clause<in P, out Q> {
    fun offer(param: P): Q
}

class Channel<E> {
    val items = mutableListOf<E>()
    val onSend: Clause<E, Channel<E>> = object : Clause<E, Channel<E>> {
        override fun offer(param: E): Channel<E> {
            items += param
            return this@Channel
        }
    }
}

fun <E> produce(block: Channel<E>.() -> Unit): Channel<E> {
    val channel = Channel<E>()
    channel.block()
    return channel
}

class Host {
    fun <P, Q> Clause<P, Q>.send(param: P): Q = offer(param)

    fun sentLength(): Int {
        val channel = produce { onSend.send("direct") }
        return channel.items.single().length
    }
}

fun box(): String = if (Host().sentLength() == 6) "OK" else "fail"
"#;

/// A member extension whose extension receiver mentions the builder variable (`onSend`'s
/// `Clause<E, Channel<E>>`) solves only its own type parameters from the call: its argument then
/// constrains the enclosing `produce` call's `E` instead of fixing `E` inside the nested
/// candidate, so `produce` infers `Channel<String>` and `.length` resolves.
#[test]
fn a_member_extension_argument_infers_the_builder_variable() {
    common::assert_classes_identical_to_kotlinc(
        "BuilderMemberExtensionArgument",
        MEMBER_EXTENSION_ARGUMENT,
        &["Host", "BuilderMemberExtensionArgumentKt"],
    );
    common::expect_box_same_as_kotlinc(
        MEMBER_EXTENSION_ARGUMENT,
        "BuilderMemberExtensionArgumentRun",
    );
}

const SUSPEND_MEMBER_EXTENSION_ARGUMENT: &str = r#"import kotlin.coroutines.Continuation
import kotlin.coroutines.CoroutineContext
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

class Completion<T>(private val sink: (T) -> Unit) : Continuation<T> {
    override val context: CoroutineContext get() = EmptyCoroutineContext
    override fun resumeWith(result: Result<T>) = sink(result.getOrThrow())
}

interface Clause<in P, out Q> {
    fun offer(param: P): Q
}

class Channel<E> {
    val items = mutableListOf<E>()
    val onSend: Clause<E, Channel<E>> = object : Clause<E, Channel<E>> {
        override fun offer(param: E): Channel<E> {
            items += param
            return this@Channel
        }
    }
}

fun <E> produce(block: suspend Channel<E>.() -> Unit): Channel<E> {
    val channel = Channel<E>()
    block.startCoroutine(channel, Completion {})
    return channel
}

class Selector<R> {
    var result: R? = null

    operator fun <P, Q> Clause<P, Q>.invoke(param: P, block: suspend (Q) -> R) {
        block.startCoroutine(offer(param), Completion { result = it })
    }
}

inline fun <R> select(crossinline builder: Selector<R>.() -> Unit): R {
    val selector = Selector<R>()
    selector.builder()
    @Suppress("UNCHECKED_CAST")
    return selector.result as R
}

class Host {
    fun <P, Q> Clause<P, Q>.send(param: P): Q = offer(param)

    fun sentLength(): Int {
        val channel = produce { onSend.send("direct") }
        return channel.items.single().length
    }
}

fun box(): String {
    val selected = produce { select<Unit> { onSend("O") { } } }
    return selected.items.single() + if (Host().sentLength() == 6) "K" else "fail"
}
"#;

/// KT-47744's shape: the member operator `invoke` of an inline builder's receiver
/// (`Selector.invoke`) and a dispatch-receiver member extension (`Host.send`), each called inside a
/// suspend builder lambda. Both infer `E = String`, so each suspend lambda class publishes kotlinc's
/// generic signature and `@Metadata` instead of naming a type parameter it never declared.
#[test]
fn a_member_extension_argument_infers_a_suspend_builder_variable() {
    for class in [
        "BuilderSuspendMemberExtensionKt$box$selected$1$1$1",
        "Host$sentLength$channel$1",
    ] {
        common::assert_class_matches_kotlinc(
            "BuilderSuspendMemberExtension",
            SUSPEND_MEMBER_EXTENSION_ARGUMENT,
            class,
        );
    }
    common::expect_box_same_as_kotlinc(
        SUSPEND_MEMBER_EXTENSION_ARGUMENT,
        "BuilderSuspendMemberExtensionRun",
    );
}

const FIXED_TYPE_VALUE_FLOWS: &str = r#"class Chan<E> {
    val items = ArrayList<E>()
    fun send(e: E) { items.add(e) }
}

fun <E> build(block: Chan<E>.() -> Unit): List<E> {
    val c = Chan<E>()
    c.block()
    return c.items
}

class W<R>(val ch: Chan<R>) {
    fun out(r: R) = ch.send(r)
}

fun <X> wrap(c: Chan<X>): W<X> = W(c)

fun <R> invokeOnWrapper(r: R, action: W<R>.(Int) -> Unit) = build { W(this).action(1) }
fun <R> invokeOnLocal(r: R, action: W<R>.(Int) -> Unit) = build { val w = W(this); w.action(2) }
fun <R> invokeWithWrapper(r: R, action: W<R>.(Int) -> Unit) = build { action(W(this), 3) }

fun <R> declaredWrapper(r: R) = build { val w: W<R> = W(this); w.out(r) }
fun <R> declaredReceiver(r: R) = build { val c: Chan<R> = this; c.send(r) }
fun declaredConcrete() = build { val c: Chan<String> = this; c.send("d") }
fun <R> functionArgument(r: R, f: (Chan<R>) -> Unit) = build { f(this) }
fun <R> wrappedArgument(r: R, f: (W<R>) -> Unit) = build { f(wrap(this)) }
fun <R> implicitReceiver(r: R, f: Chan<R>.() -> Unit) = build { f() }
fun <R> explicitReceiver(r: R, f: Chan<R>.() -> Unit) = build { this.f() }

fun box(): String {
    val a: List<String> = invokeOnWrapper("a") { out("x$it") }
    val b: List<String> = invokeOnLocal("b") { out("y$it") }
    val c: List<String> = invokeWithWrapper("c") { out("z$it") }
    if (a + b + c != listOf("x1", "y2", "z3")) return "invoke: $a $b $c"
    val d: List<String> = declaredWrapper("w") + declaredReceiver("r") + declaredConcrete()
    if (d != listOf("w", "r", "d")) return "declared: $d"
    val e: List<Int> = functionArgument(0) { it.send(4) } + wrappedArgument(0) { it.out(5) }
    if (e != listOf(4, 5)) return "arguments: $e"
    val f: List<Int> = implicitReceiver(0) { send(6) } + explicitReceiver(0) { send(7) }
    if (f != listOf(6, 7)) return "receivers: $f"
    return "OK"
}
"#;

/// A builder receiver flowing into a typed local, an invoked function value's argument, or its
/// extension receiver constrains the builder variable rather than leaving it at `Any?`.
#[test]
fn fixed_type_value_flows_constrain_the_builder_variable() {
    common::assert_accepted_like_kotlinc(FIXED_TYPE_VALUE_FLOWS);
    common::expect_box_same_as_kotlinc(FIXED_TYPE_VALUE_FLOWS, "BuilderFixedTypeConstraintsRun");
}

const CONTEXT_FUNCTION_EXPECTED_VALUE_FLOW: &str = r#"class Chan<E>

class Holder<E> { val action: context(Chan<E>) () -> Unit = {} }

fun <E> holder(block: Holder<E>.() -> Unit): Holder<E> {
    val value = Holder<E>()
    value.block()
    return value
}

fun inferred() = holder { context(Chan<String>()) { action() } }

fun box(): String {
    val value: Holder<String> = inferred()
    return "OK"
}
"#;

/// A fixed implicit context constrains the postponed expected context type. A postponed builder
/// receiver is deliberately not eligible as a fixed context input: kotlinc does not select it.
#[test]
fn fixed_context_constrains_a_function_values_expected_context_type() {
    common::assert_accepted_like_kotlinc(CONTEXT_FUNCTION_EXPECTED_VALUE_FLOW);
    common::expect_box_same_as_kotlinc(
        CONTEXT_FUNCTION_EXPECTED_VALUE_FLOW,
        "BuilderFixedContextConstraintsRun",
    );
}

/// An `if` without `else` is a `Unit` statement, but the builder call in its branch still
/// constrains the builder variable of an inferred property type.
#[test]
fn a_builder_call_in_an_if_without_else_infers_the_builder_variable() {
    common::expect_box_same_as_kotlinc(
        "val f = run {\n\
         \x20   sequence {\n\
         \x20       if (true) {\n\
         \x20           yield(\"OK\")\n\
         \x20       }\n\
         \x20   }.toList()\n\
         }\n\
         fun box(): String = f[0]\n",
        "BuilderIfWithoutElse",
    );
}

/// A builder variable that no statement of the receiver lambda constrains is uninferred, exactly
/// as one nothing constrains in a lambda with a value parameter.
#[test]
fn an_unconstrained_builder_variable_cannot_be_inferred() {
    let result = common::compiler_diagnostics(
        &[(
            "Use.kt",
            "interface Base<K>\n\
             interface Controller<T> : Base<T>\n\
             fun <S> generate(g: Controller<S>.() -> Unit): S = TODO()\n\
             fun Base<*>.starBase() {}\n\
             val untouched = generate { }\n\
             val star = generate { starBase() }\n",
        )],
        &[common::stdlib_jar()],
    );
    assert_eq!(common::compiler_errors(&result.reference_stderr).len(), 2);
    common::expect_identical_rejection(&result, "unconstrained builder variable");
}

/// A caller type parameter spelled like the callee's formal is a solution, not the unsolved
/// formal: `generate<S> { }` and `generate(g)` inside `fun <S>` infer `S`.
#[test]
fn a_caller_type_parameter_spelled_like_the_formal_solves_it() {
    common::assert_accepted_like_kotlinc(
        "interface Controller<T>\n\
         fun <S> generate(g: Controller<S>.() -> Unit): S = TODO()\n\
         fun <S> explicit(): S = generate<S> { }\n\
         fun <S> forwarded(g: Controller<S>.() -> Unit): S = generate(g)\n\
         fun <S> branch(flag: Boolean, value: S): S = if (flag) generate<S> { } else value\n\
         fun <S> both(flag: Boolean): S = if (flag) generate<S> { } else generate<S> { }\n\
         fun <S> statement(flag: Boolean) { if (flag) generate<S> { } else generate<S> { } }\n\
         fun <S> passed(flag: Boolean, g: Controller<S>.() -> Unit) { if (flag) generate(g) else generate(g) }\n\
         fun <S> chosen(k: Int) { when (k) { 1 -> generate<S> { }; else -> generate<S> { } } }\n",
    );
}

const BUILDEE_DECLARATIONS: &str = "open class Buildee<TV> {\n\
    fun get(): TV = TODO()\n\
}\n\
class Derived<TA> : Buildee<TA>()\n\
class Target\n\
fun <PTV> build(instructions: Buildee<PTV>.() -> Unit): Buildee<PTV> =\n\
    Buildee<PTV>().apply(instructions)\n";

/// A builder lambda whose discarded tail is typed by the builder variable still constrains it, a
/// cast of `this` keeps the declared receiver for a bare member call, and an anonymous function's
/// declared return type constrains it through its expression body.
#[test]
fn a_builder_variable_used_by_the_tail_a_cast_or_an_anonymous_function_is_inferred() {
    common::assert_accepted_like_kotlinc(&format!(
        "{BUILDEE_DECLARATIONS}\
         fun tail() = build {{ get() }}\n\
         fun cast() = build {{ this as Derived<*>; get() }}\n\
         fun anonymous() {{ build {{ fun(): Buildee<Target> = this }} }}\n\
         fun consume(value: Any?) {{}}\n\
         fun used() {{ build {{ this as Derived<*>; val value = get(); consume(value) }} }}\n\
         fun <T> Buildee<T>.declared(): T {{ this as Derived<*>; return get() }}\n"
    ));
}

/// A builder variable only a cast, a declaration or a discarded statement mentions stays open, and
/// an anonymous function's expression body must conform to its declared return type.
#[test]
fn builder_variables_without_evidence_and_a_mismatched_anonymous_body_are_rejected() {
    let result = common::compiler_diagnostics(
        &[(
            "Use.kt",
            &format!(
                "{BUILDEE_DECLARATIONS}\
                 fun cast() {{ build {{ this as Derived<*> }} }}\n\
                 fun declaration() {{ build {{ val derived = this as Derived<*> }} }}\n\
                 fun consume(value: Any?) {{}}\n\
                 fun argument() {{ build {{ this as Derived<*>; consume(get()) }} }}\n\
                 fun typed() {{ build {{ this as Derived<*>; val value: Any? = get() }} }}\n\
                 fun mismatch() {{ val f = fun(): Int = \"s\" }}\n"
            ),
        )],
        &[common::stdlib_jar()],
    );
    assert_eq!(common::compiler_errors(&result.reference_stderr).len(), 5);
    common::expect_identical_rejection(&result, "builder variables without evidence");
}

/// A lambda coerced to `Unit` checks its last expression against `Unit`, so a call whose result is
/// its own open formal infers it, and a context argument supplied by a builder lambda's receiver
/// constrains the builder variable as an extension receiver does.
#[test]
fn a_unit_coerced_tail_and_a_context_argument_constrain_open_variables() {
    common::assert_accepted_like_kotlinc(
        "fun coerceToUnit(f: () -> Unit) {}\n\
         class Inv<T>\n\
         fun <K> builder(block: Inv<K>.() -> Unit): K = TODO()\n\
         fun <K> make(): K = TODO()\n\
         fun tail() { coerceToUnit { builder {} } }\n\
         fun block() { coerceToUnit { val x = 1; make() } }\n\
         interface Either<out A, out B>\n\
         interface Raise<in E>\n\
         fun <E, A> either(block: Raise<E>.() -> A): Either<E, A> = TODO()\n\
         context(_: Raise<String>)\n\
         fun findUser(): String = TODO()\n\
         context(_: Raise<String>)\n\
         val prop: String get() = TODO()\n\
         fun function() { either { findUser() } }\n\
         fun property() { either { prop } }\n",
    );
}
