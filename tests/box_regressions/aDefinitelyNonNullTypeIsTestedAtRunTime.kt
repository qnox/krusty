// WITH_STDLIB
// LANGUAGE: +AllowReifiedTypeInCatchClause
fun <T> cast(x: Any?): String = try { (x as (T & Any)).toString() } catch (e: NullPointerException) { "npe" }
inline fun <reified E> safe(x: Any?): String = (x as? (E & Any))?.toString() ?: "none"
fun <T> arr(a: Array<T & Any>, x: T & Any): String { a[0] = x; return a[0].toString() }
fun box(): String {
    val results = cast<String?>("a") + cast<String?>(null) + safe<String?>("q") + safe<String?>(3) + arr<String?>(arrayOf("z"), "w") + caught<RuntimeException>(RuntimeException("x"))
    return if (results == "anpeqnonewOKx") "OK" else results
}

inline fun <reified E : Throwable?> caught(value: Throwable): String =
    try { throw value } catch (error: E & Any) { "OK" + (error as Throwable).message }
