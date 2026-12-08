// WITH_STDLIB
// WORKS_WHEN_VALUE_CLASS

OPTIONAL_JVM_INLINE_ANNOTATION
value class First(val value: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Second(val value: Int)

fun castParameter(left: First, right: Second): Boolean = (left as Any) == right

fun castNullableParameter(left: First?, right: Second): Boolean = (left as Any?) == right

fun castBoth(left: First, right: Second): Boolean = (left as Any) == (right as Any)

fun box(): String {
    if (castParameter(First(1), Second(1))) return "parameter"
    if (castNullableParameter(null, Second(1))) return "nullable parameter"
    if (castBoth(First(1), Second(1))) return "both operands"
    if ((First(1) as Any) == Second(1)) return "temporary"
    return "OK"
}
