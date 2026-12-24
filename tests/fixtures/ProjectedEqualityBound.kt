// LANGUAGE: +StrictEquals

class ProjectedEqualityBound<T>(val value: T) {
    override fun equals(@EqualityBound(ProjectedEqualityBound::class) other: Any?): Boolean =
        other.marker == "any"
}

private val ProjectedEqualityBound<String>.marker: String get() = "string"
private val Any.marker: String get() = "any"

fun box(): String =
    if (ProjectedEqualityBound(1) == ProjectedEqualityBound(2)) "OK" else "equality-bound projection"
