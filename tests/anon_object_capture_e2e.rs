use super::common;

fn run_ok(stem: &str, body: &str) {
    common::expect_box_ok_with_stdlib(body, stem);
}

#[test]
fn copied_anonymous_object_keeps_a_consumed_member_lambda_elided() {
    run_ok(
        "CopiedAnonymousConsumedLambda",
        "interface Source<out E> { suspend fun consume(sink: Sink<E>) }\n\
         interface Sink<in E> { suspend fun send(item: E); fun close(cause: Throwable?) }\n\
         suspend inline fun <E> Source<E>.consumeEach(crossinline action: suspend (E) -> Unit) {\n\
             consume(object : Sink<E> {\n\
                 override suspend fun send(item: E) = action(item)\n\
                 override fun close(cause: Throwable?) { cause?.let { throw it } }\n\
             })\n\
         }\n\
         suspend inline fun <E, R> Source<E>.fold(\n\
             initial: R,\n\
             crossinline operation: suspend (R, E) -> R,\n\
         ): R {\n\
             var accumulator = initial\n\
             consumeEach { accumulator = operation(accumulator, it) }\n\
             return accumulator\n\
         }\n\
         fun box(): String = \"OK\"\n",
    );
}

#[test]
fn nested_suspend_crossinline_object_reads_its_direct_capture_field() {
    run_ok(
        "NestedSuspendCrossinlineCapture",
        "import kotlin.coroutines.*\n\
         interface Stream<out E> { suspend fun collect(sink: Sink<E>) }\n\
         fun interface Sink<in E> { suspend fun emit(value: E) }\n\
         inline fun <E, R> Stream<E>.transform(\n\
             crossinline operation: suspend Sink<R>.(E) -> Unit,\n\
         ): Stream<R> = object : Stream<R> {\n\
             override suspend fun collect(sink: Sink<R>) {\n\
                 this@transform.collect { value -> sink.operation(value) }\n\
             }\n\
         }\n\
         inline fun <E, R : Any> Stream<E>.choose(\n\
             crossinline operation: suspend (E) -> R?,\n\
         ): Stream<R> = transform { value ->\n\
             val transformed = operation(value) ?: return@transform\n\
             emit(transformed)\n\
         }\n\
         fun Stream<String>.selected(): Stream<String> = choose { it }\n\
         fun builder(block: suspend () -> Unit) {\n\
             block.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })\n\
         }\n\
         fun box(): String {\n\
             var result = \"FAIL\"\n\
             val source = object : Stream<String> {\n\
                 override suspend fun collect(sink: Sink<String>) { sink.emit(\"OK\") }\n\
             }\n\
             builder {\n\
                 source.selected().collect(object : Sink<String> {\n\
                     override suspend fun emit(value: String) { result = value }\n\
                 })\n\
             }\n\
             return result\n\
         }\n",
    );
}

#[test]
fn captures_read_parameter() {
    run_ok(
        "AnonRead",
        "interface P { fun get(): Int }\n\
         fun mk(base: Int): P = object : P { override fun get(): Int = base + 1 }\n\
         fun box(): String { val p = mk(41); return if (p.get() == 42) \"OK\" else \"F\" }\n",
    );
}

#[test]
fn captures_multiple_parameters() {
    run_ok(
        "AnonMulti",
        "interface Q { fun sum(): Int }\n\
         fun mk(a: Int, b: Int, c: Int): Q = object : Q { override fun sum(): Int = a + b + c }\n\
         fun box(): String { return if (mk(1, 2, 3).sum() == 6) \"OK\" else \"F\" }\n",
    );
}

#[test]
fn captures_local_val() {
    run_ok(
        "AnonLocal",
        "interface R { fun v(): String }\n\
         fun box(): String {\n\
         val name = \"kt\"\n\
         val r = object : R { override fun v(): String = name + \"!\" }\n\
         return if (r.v() == \"kt!\") \"OK\" else \"F\" }\n",
    );
}

#[test]
fn mutable_local_capture_uses_one_shared_cell_across_anonymous_class() {
    run_ok(
        "AnonMutableLocal",
        "interface Setter { fun set(value: String) }\n\
         fun box(): String {\n\
         var result = \"fail\"\n\
         val setter = object : Setter {\n\
             override fun set(value: String) { result = value }\n\
         }\n\
         setter.set(\"OK\")\n\
         return result }\n",
    );
}

#[test]
fn nested_anonymous_object_uses_outer_capture_field_identity() {
    run_ok(
        "NestedAnonCaptureField",
        "interface Result { fun value(): String }\n\
         fun box(): String {\n\
             var first = \"O\"\n\
             var second = \"K\"\n\
             val outer = object {\n\
                 fun make(prefix: String) = object : Result {\n\
                     override fun value(): String {\n\
                         first = prefix\n\
                         return first + second\n\
                     }\n\
                 }\n\
             }\n\
             return outer.make(\"O\").value()\n\
         }\n",
    );
}

#[test]
fn generic_override_approximates_anonymous_result_to_declared_supertype() {
    run_ok(
        "GenericAnonymousResult",
        "interface Value<T> { fun get(): T }\n\
         interface Factory { fun <T> make(value: T): Value<T> }\n\
         fun factory(): Factory = object : Factory {\n\
             override fun <T> make(value: T) = object : Value<T> {\n\
                 override fun get(): T = value\n\
             }\n\
         }\n\
         fun box(): String = factory().make(\"OK\").get()\n",
    );
}

#[test]
fn nullable_primitive_capture_uses_reference_shared_cell() {
    run_ok(
        "AnonNullablePrimitiveCapture",
        "interface NullableSetter { fun set(value: Int?) }\n\
         fun box(): String {\n\
         var result: Int? = null\n\
         val setter = object : NullableSetter {\n\
             override fun set(value: Int?) { result = value }\n\
         }\n\
         setter.set(42)\n\
         return if (result == 42) \"OK\" else \"fail\" }\n",
    );
}

#[test]
fn mutable_local_capture_uses_one_shared_cell_across_local_class() {
    run_ok(
        "LocalClassMutableLocal",
        "fun box(): String {\n\
         var result = \"fail\"\n\
         class Setter { fun set(value: String) { result = value } }\n\
         Setter().set(\"OK\")\n\
         return result }\n",
    );
}

#[test]
fn captures_constructor_initialized_local() {
    run_ok(
        "AnonCtorLocal",
        "interface W { fun put(s: String) }\n\
         fun box(): String {\n\
         val sb = StringBuilder()\n\
         val w = object : W { override fun put(s: String) { sb.append(s) } }\n\
         w.put(\"O\")\n\
         w.put(\"K\")\n\
         return sb.toString() }\n",
    );
}

#[test]
fn captures_capitalized_function_result() {
    let library = "package lib\n\
        class Token(val value: String)\n\
        fun Token(value: Int): String = if (value == 1) \"OK\" else \"FAIL\"\n";
    let source = "import lib.Token\n\
        interface Text { fun read(): String }\n\
        fun box(): String {\n\
        val value = Token(1)\n\
        val text = object : Text { override fun read(): String = value }\n\
        return text.read() }\n";
    common::expect_box_ok_against("anon_capitalized_function_capture", library, source);
}

#[test]
fn captures_generic_constructor_result() {
    run_ok(
        "AnonGenericCtor",
        "interface Text { fun read(): String }\n\
         fun box(): String {\n\
         val values = ArrayList<String>()\n\
         values.add(\"OK\")\n\
         val text = object : Text { override fun read(): String = values[0] }\n\
         return text.read() }\n",
    );
}

#[test]
fn captures_qualified_constructor_result() {
    run_ok(
        "AnonQualifiedCtor",
        "interface Sink { fun add(value: String) }\n\
         fun box(): String {\n\
         val builder = java.lang.StringBuilder()\n\
         val sink = object : Sink { override fun add(value: String) { builder.append(value) } }\n\
         sink.add(\"O\")\n\
         sink.add(\"K\")\n\
         return builder.toString() }\n",
    );
}

#[test]
fn bound_name_shadows_capture() {
    run_ok(
        "AnonShadow",
        "interface S { fun f(x: Int): Int }\n\
         fun mk(base: Int): S = object : S { override fun f(x: Int): Int = x + base }\n\
         fun box(): String { return if (mk(10).f(5) == 15) \"OK\" else \"F\" }\n",
    );
}

#[test]
fn capture_used_in_property_initializer() {
    run_ok(
        "AnonProp",
        "interface T { fun g(): Int }\n\
         fun mk(seed: Int): T = object : T { val stored: Int = seed * 2; override fun g(): Int = stored }\n\
         fun box(): String { return if (mk(21).g() == 42) \"OK\" else \"F\" }\n",
    );
}

#[test]
fn captures_smart_cast_val() {
    run_ok(
        "AnonSmartVal",
        "interface L { fun g(): Int }\n\
         fun f(p: String?): Int {\n\
         val t: String? = p\n\
         if (t != null) {\n\
         val o = object : L { override fun g() = t.length }\n\
         return o.g() }\n\
         return -1 }\n\
         fun box(): String {\n\
         if (f(null) != -1) return \"FAIL null\"\n\
         return if (f(\"abc\") == 3) \"OK\" else \"FAIL\" }\n",
    );
}

#[test]
fn captures_smart_cast_var() {
    run_ok(
        "AnonSmartVar",
        "interface L { fun g(): Int }\n\
         fun f(p: String?): Int {\n\
         var t: String? = p\n\
         if (t != null) {\n\
         val o = object : L { override fun g() = t.length }\n\
         return o.g() }\n\
         return -1 }\n\
         fun box(): String {\n\
         if (f(null) != -1) return \"FAIL null\"\n\
         return if (f(\"abc\") == 3) \"OK\" else \"FAIL\" }\n",
    );
}

#[test]
fn captures_inner_shadowed_local() {
    run_ok(
        "AnonInnerShadow",
        "interface L { fun g(): Int }\n\
         fun f(b: Boolean): Int {\n\
         val t: Int = 1\n\
         if (b) {\n\
         val t: String = \"abc\"\n\
         val o = object : L { override fun g() = t.length }\n\
         return o.g() }\n\
         return -1 }\n\
         fun box(): String {\n\
         if (f(false) != -1) return \"FAIL false\"\n\
         return if (f(true) == 3) \"OK\" else \"FAIL\" }\n",
    );
}

#[test]
fn pass_two_captures_receiver_function_values_in_anonymous_object() {
    run_ok(
        "AnonReceiverFunctionCapture",
        "interface WriteContext { val prefix: String }\n\
         interface Codec<T> { fun WriteContext.encode(value: T): String }\n\
         fun <T> codec(block: WriteContext.(T) -> String): Codec<T> = object : Codec<T> {\n\
             override fun WriteContext.encode(value: T): String = block(value)\n\
         }\n\
         fun box(): String {\n\
             val codec = codec<String> { prefix + it }\n\
             val context = object : WriteContext { override val prefix: String get() = \"O\" }\n\
             return with(codec) { context.encode(\"K\") }\n\
         }\n",
    );
}

#[test]
fn pass_two_lifts_outer_receiver_through_lambda_into_anonymous_class() {
    run_ok(
        "AnonOuterReceiverThroughLambda",
        "fun execute(block: () -> Unit) { block() }\n\
         class Outer(result: String) {\n\
             var result: String = \"Failed\"\n\
             init {\n\
                 execute {\n\
                     object {\n\
                         init { execute { completed(result) } }\n\
                     }\n\
                 }\n\
             }\n\
             fun completed(value: String) { this.result = value }\n\
         }\n\
         fun box(): String = Outer(\"OK\").result\n",
    );
}

#[test]
fn pass_two_discovers_anonymous_super_outer_receiver_inside_local_class() {
    run_ok(
        "AnonInnerSuperInsideLocal",
        "fun box(): String {\n\
             class Local {\n\
                 open inner class Inner(val value: String) {\n\
                     open fun result(): String = \"Fail\"\n\
                 }\n\
                 val expected = \"OK\"\n\
                 val instance = object : Inner(expected) {\n\
                     override fun result(): String = value\n\
                 }\n\
             }\n\
             return Local().instance.result()\n\
         }\n",
    );
}

#[test]
fn property_initializer_captures_same_named_enclosing_value() {
    const SOURCE: &str = "interface Value { val value: Int; fun read(): Int }\n\
         fun make(value: Int): Value = object : Value {\n\
             override val value: Int = value + 1\n\
             override fun read(): Int = value\n\
         }\n\
         fun box(): String {\n\
             val result = make(41)\n\
             return if (result.value == 42 && result.read() == 41) \"OK\" else \"FAIL\"\n\
         }\n";
    assert_eq!(common::kotlinc_box_result(SOURCE), "OK");
    run_ok("AnonPropertyInitializerShadow", SOURCE);
}

#[test]
fn anonymous_object_in_a_super_constructor_argument_reads_the_constructor_capture() {
    const SOURCE: &str = "interface Callback { fun invoke(): String }\n\
         open class Base(val fn: Callback)\n\
         fun box(): String {\n\
         val ok = \"OK\"\n\
         class Local : Base(object : Callback { override fun invoke() = ok })\n\
         return Local().fn.invoke() }\n";
    assert_eq!(common::kotlinc_box_result(SOURCE), "OK");
    run_ok("AnonInSuperArgument", SOURCE);
}

#[test]
fn nested_anonymous_objects_in_a_super_constructor_argument_read_the_constructor_capture() {
    const SOURCE: &str = "interface Callback { fun invoke(): String }\n\
         open class Base(val fn: Callback) : Callback { override fun invoke() = fn.invoke() }\n\
         fun box(): String {\n\
         val ok = \"OK\"\n\
         class Local : Base(object : Base(object : Callback { override fun invoke() = ok }) {})\n\
         return Local().fn.invoke() }\n";
    assert_eq!(common::kotlinc_box_result(SOURCE), "OK");
    run_ok("NestedAnonInSuperArgument", SOURCE);
}

#[test]
fn an_anonymous_object_in_a_local_function_forwards_the_shared_cell() {
    const SOURCE: &str = "interface C { fun i(): String }\n\
         fun box(): String {\n\
         var ok = \"fail\"\n\
         fun mk(): C = object : C { override fun i() = ok }\n\
         val c = mk()\n\
         ok = \"OK\"\n\
         return c.i() }\n";
    assert_eq!(common::kotlinc_box_result(SOURCE), "OK");
    run_ok("AnonSharedCellInLocalFn", SOURCE);
}

#[test]
fn an_anonymous_object_in_a_lambda_forwards_the_shared_cell() {
    const SOURCE: &str = "interface C { fun i(): String }\n\
         fun box(): String {\n\
         var ok = \"fail\"\n\
         val mk = { object : C { override fun i() = ok } }\n\
         val c = mk()\n\
         ok = \"OK\"\n\
         return c.i() }\n";
    assert_eq!(common::kotlinc_box_result(SOURCE), "OK");
    run_ok("AnonSharedCellInLambda", SOURCE);
}

#[test]
fn an_anonymous_object_in_a_local_class_forwards_the_shared_cell() {
    const SOURCE: &str = "interface C { fun i(): String }\n\
         fun box(): String {\n\
         var ok = \"fail\"\n\
         class L { val fn: C = object : C { override fun i() = ok } }\n\
         val l = L()\n\
         ok = \"OK\"\n\
         return l.fn.i() }\n";
    assert_eq!(common::kotlinc_box_result(SOURCE), "OK");
    run_ok("AnonSharedCellInLocalClass", SOURCE);
}

#[test]
fn an_anonymous_object_two_callables_deep_writes_through_the_shared_cell() {
    const SOURCE: &str = "interface C { fun set(value: String) }\n\
         fun box(): String {\n\
         var ok = \"fail\"\n\
         fun mk(): C = object : C { override fun set(value: String) { ok = value } }\n\
         mk().set(\"OK\")\n\
         return ok }\n";
    assert_eq!(common::kotlinc_box_result(SOURCE), "OK");
    run_ok("AnonSharedCellWriteThrough", SOURCE);
}

/// An inlined suspend lambda stored on the anonymous object is that object's capture.
/// `coroutines/unsafeTransform.kt` NPEs when the generated field `block` is left null.
#[test]
fn an_inlined_suspend_lambda_capture_is_initialized() {
    const SOURCE: &str = "import kotlin.coroutines.*\n\
         interface Flow<T> { suspend fun collect(collector: FlowCollector<T>) }\n\
         fun interface FlowCollector<T> { suspend fun emit(value: T) }\n\
         inline fun <T> unsafeFlow(crossinline block: suspend FlowCollector<T>.() -> Unit): Flow<T> {\n\
             return object : Flow<T> {\n\
                 override suspend fun collect(collector: FlowCollector<T>) { collector.block() }\n\
             }\n\
         }\n\
         fun builder(c: suspend () -> Unit) {\n\
             c.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })\n\
         }\n\
         fun box(): String {\n\
             var seen = \"fail\"\n\
             builder { unsafeFlow<String> { emit(\"OK\") }.collect { seen = it } }\n\
             return seen\n\
         }\n";
    assert_eq!(common::kotlinc_box_result(SOURCE), "OK");
    run_ok("AnonInlineSuspendLambdaCapture", SOURCE);
}

/// A construction inside one retained inline body can be specialized again when another inline
/// body expands around it. The terminal copy owns the constructor descriptor; an intermediate copy
/// must neither overwrite that descriptor nor reject the construction after ownership moves.
#[test]
fn a_nested_crossinline_object_has_one_terminal_constructor_owner() {
    const SOURCE: &str = r#"
fun interface Receiver<in T> {
    fun accept(value: T)
}

interface Producer<out T> {
    fun produce(receiver: Receiver<T>)
}

inline fun <T> producer(crossinline block: Receiver<T>.() -> Unit): Producer<T> =
    object : Producer<T> {
        override fun produce(receiver: Receiver<T>) {
            receiver.block()
        }
    }

inline fun <T, R> Producer<T>.convert(
    crossinline transform: Receiver<R>.(T) -> Unit
): Producer<R> = producer {
    produce { value -> transform(value) }
}

fun box(): String {
    val source = producer<String> { accept("OK") }
    var result = "FAIL"
    source.convert<String, String> { accept(it) }.produce { result = it }
    return result
}
"#;
    assert_eq!(common::kotlinc_box_result(SOURCE), "OK");
    run_ok("NestedCrossinlineObject", SOURCE);
}

/// A copied anonymous object can be copied again while its checked member-property read still
/// names the original declaration. The terminal class owns the capture field; it must not call an
/// accessor on the original class with the terminal instance as its receiver.
#[test]
fn a_retransformed_crossinline_object_reads_its_terminal_capture_field() {
    const SOURCE: &str = r#"
import kotlin.coroutines.*

interface FlowCollector<T> {
    suspend fun emit(value: T)
}

interface Flow<T : Any> {
    suspend fun collect(collector: FlowCollector<T>)
}

inline fun <T : Any> flow(
    crossinline block: suspend FlowCollector<T>.() -> Unit,
): Flow<T> = object : Flow<T> {
    override suspend fun collect(collector: FlowCollector<T>) = collector.block()
}

inline fun <T : Any, R : Any> Flow<T>.flowWith(
    crossinline builderBlock: suspend Flow<T>.() -> Flow<R>,
): Flow<T> = flow { builderBlock() }

fun builder(block: suspend () -> Unit) {
    block.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
}

fun box(): String {
    builder {
        flow<Int> { emit(1) }
            .flowWith { this }
            .collect(object : FlowCollector<Int> {
                override suspend fun emit(value: Int) {}
            })
    }
    return "OK"
}
"#;
    assert_eq!(common::kotlinc_box_result(SOURCE), "OK");
    run_ok("RetransformedCrossinlineObjectCapture", SOURCE);
}

/// A `by lazy { object : … { override fun f() = property } }` delegate. The lambda's result type is
/// inferred from the object, so the construction is visited again once the `lazy` call settles.
/// The member's inferred result was completed on the first visit; the revisit must still read its
/// body when deciding captures, or the object loses its outer instance while the member reads it.
#[test]
fn lazy_delegate_object_keeps_outer_instance_for_inferred_member() {
    common::expect_box_same_as_kotlinc(
        "abstract class Source { abstract fun read(): String }\n\
         class Holder(private val value: String) {\n\
             private val source: Source by lazy {\n\
                 object : Source() {\n\
                     override fun read() = value\n\
                 }\n\
             }\n\
             fun get() = source.read()\n\
         }\n\
         fun box(): String = Holder(\"OK\").get()\n",
        "AnonLazyDelegateOuter",
    );
}

#[test]
fn a_forwarded_nested_object_uses_its_anonymous_storage_owners_final_prefix() {
    const SOURCE: &str = include_str!("box_regressions/captureStorageForwardedNestedObject.kt");
    assert_eq!(common::kotlinc_box_result(SOURCE), "OK");
    run_ok("ForwardedAnonymousStorageOwner", SOURCE);
}

/// A captured `var` that changes is read from its cell, so the check on its platform value holds
/// it in a temporary. That temporary must not take the slot of the operand evaluated at the
/// construction site.
#[test]
fn a_super_argument_temporary_keeps_the_forwarded_parameters() {
    run_ok(
        "SuperArgumentTemporaryKeepsForwardedParameters",
        "import java.lang.reflect.Method\n\
         import java.lang.reflect.Type\n\
         abstract class Base(val type: Type, val count: Int) { abstract fun get(): String }\n\
         fun make(method: Method): Base {\n\
             var result = method.genericReturnType\n\
             val params = method.genericParameterTypes\n\
             result = method.genericReturnType\n\
             return object : Base(type = result, count = params.size) {\n\
                 override fun get(): String = \"\" + result + count\n\
             }\n\
         }\n\
         fun box(): String {\n\
             val made = make(java.lang.Object::class.java.getMethod(\"toString\")).get()\n\
             return if (made.endsWith(\"String0\")) \"OK\" else made\n\
         }\n",
    );
}
