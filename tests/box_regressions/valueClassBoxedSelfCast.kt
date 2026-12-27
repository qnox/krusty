// JVM_PLATFORM_BEHAVIOR: NullCastToNonNullTypeIsClassCast
// FIX_KOTLINC_DEFECTS: NullableBoxedValueClassCastToSupertypeKeepsNull, NullablePrimitiveUnboxTraps
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

interface I

OPTIONAL_JVM_INLINE_ANNOTATION
value class IC(val i: I) : I

OPTIONAL_JVM_INLINE_ANNOTATION
value class ICInt(val x: Int)

class Wrapper(val s: String) : I

interface IBar {
    suspend fun bar(): I
}

interface IBarNullable {
    suspend fun bar(): I?
}

class Test : IBar, IBarNullable {
    override suspend fun bar(): IC = IC(Wrapper("OK"))

    suspend fun testDirectCast(): String {
        return ((bar() as IC).i as Wrapper).s
    }

    suspend fun testSuperInterfaceCast(): String {
        val b: IBar = this
        return ((b.bar() as IC).i as Wrapper).s
    }

    suspend fun testNullableSuperInterfaceCast(): String {
        val b: IBarNullable = this
        return ((b.bar() as IC).i as Wrapper).s
    }

    suspend fun testTailUpcastToInterface(): I = bar() as I

    suspend fun testNonTailUpcastToAny(): Any {
        val x: Any = bar() as Any
        return x
    }
}

fun castNullablePrimitiveVc(ic: ICInt?): Int = (ic as ICInt).x

fun upcastNullablePrimitiveVcToAny(ic: ICInt?): Any = ic as Any

fun castGenericPrimitiveVc(f: () -> ICInt): Int = (f() as ICInt).x

fun throwsNullPointerException(block: () -> Any?): Boolean =
    try {
        block()
        false
    } catch (e: NullPointerException) {
        true
    }

fun runSuspend(block: suspend () -> String): String {
    var result = "FAIL"
    block.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    return result
}

fun box(): String {
    val test = Test()
    val r1 = runSuspend { test.testDirectCast() }
    if (r1 != "OK") return "FAIL direct: $r1"
    val r2 = runSuspend { test.testSuperInterfaceCast() }
    if (r2 != "OK") return "FAIL super: $r2"
    val r3 = runSuspend { test.testNullableSuperInterfaceCast() }
    if (r3 != "OK") return "FAIL nullable super: $r3"
    var iface: I? = null
    suspend { iface = test.testTailUpcastToInterface() }
        .startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    if (iface !is IC) return "FAIL upcast interface"
    var anyVal: Any? = null
    suspend { anyVal = test.testNonTailUpcastToAny() }
        .startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    if (anyVal !is IC) return "FAIL upcast any"
    if (castNullablePrimitiveVc(ICInt(40)) != 40) return "FAIL nullable primitive vc"
    if (upcastNullablePrimitiveVcToAny(ICInt(2)) != ICInt(2)) return "FAIL upcast nullable vc"
    if (castGenericPrimitiveVc { ICInt(42) } != 42) return "FAIL generic primitive vc"
    if (!throwsNullPointerException { castNullablePrimitiveVc(null) }) return "FAIL null as value class"
    if (!throwsNullPointerException { upcastNullablePrimitiveVcToAny(null) }) return "FAIL null upcast to Any"
    return "OK"
}
