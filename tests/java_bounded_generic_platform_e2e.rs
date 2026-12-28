//! A Java value that binds a type parameter with a not-null bound keeps its flexibility: the
//! result of `same(java())` is still `String!`, so kotlinc checks it where a `String` is required.

use super::common;

const SOURCE: &str = "\
fun <T : Any> same(t: T): T = t\n\
fun <T : CharSequence> T.self(): T = this\n\
fun <T> unbounded(t: T): T = t\n\
fun <T : Any> pick(a: T, b: T): T = b\n\
class Box<T : Any>(val t: T) {\n\
    fun get(): T = t\n\
}\n\
\n\
fun argument(): String {\n\
    val v: String = same(System.getProperty(\"java.version\"))\n\
    return v\n\
}\n\
\n\
fun receiver(): String {\n\
    val v: String = System.getProperty(\"java.version\").self()\n\
    return v\n\
}\n\
\n\
fun carried(): String {\n\
    val v = same(System.getProperty(\"java.version\"))\n\
    val w: String = v\n\
    return w\n\
}\n\
\n\
fun nullable(): String {\n\
    val v: String = unbounded(System.getProperty(\"java.version\"))\n\
    return v\n\
}\n\
\n\
fun joined(): String {\n\
    val v = pick(\"a\", System.getProperty(\"java.version\"))\n\
    val w: String = v\n\
    return w\n\
}\n\
\n\
fun member(): String {\n\
    val v: String = Box(System.getProperty(\"java.version\")).get()\n\
    return v\n\
}\n\
\n\
fun constructed(): String {\n\
    val v: String = Box(System.getProperty(\"java.version\")).t\n\
    return v\n\
}\n\
\n\
fun written(m: MutableMap<String, String>) {\n\
    m[same(System.getProperty(\"a\"))] = same(System.getProperty(\"b\"))\n\
    m.put(same(System.getProperty(\"a\")), same(System.getProperty(\"b\")))\n\
}\n\
";

#[test]
fn a_bounded_generic_result_of_a_java_value_is_checked_like_kotlinc() {
    common::assert_class_code_matches_kotlinc(
        "BoundedGenericPlatform",
        SOURCE,
        "BoundedGenericPlatformKt",
    );
}
