package annotationwire

@Target(
    AnnotationTarget.CLASS,
    AnnotationTarget.CONSTRUCTOR,
    AnnotationTarget.FUNCTION,
    AnnotationTarget.PROPERTY,
    AnnotationTarget.PROPERTY_GETTER,
    AnnotationTarget.PROPERTY_SETTER,
    AnnotationTarget.FIELD,
    AnnotationTarget.VALUE_PARAMETER,
    AnnotationTarget.TYPE
)
annotation class Mark

@Mark
class Result @Mark constructor(
    @param:Mark @property:Mark @get:Mark @set:Mark @field:Mark var value: String
)

@Mark
fun result(value: @Mark String): Result = Result(value)

fun box(): String {
    val result = result("FAIL")
    result.value = "OK"
    return result.value
}
