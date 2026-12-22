package fixture.annotatedfunctions

@Target(AnnotationTarget.TYPE)
@Retention(AnnotationRetention.BINARY)
annotation class Whole

@Target(AnnotationTarget.TYPE)
@Retention(AnnotationRetention.BINARY)
annotation class Input

@Target(AnnotationTarget.TYPE)
@Retention(AnnotationRetention.BINARY)
annotation class Output

fun <T> functionTypes(
    plain: @Whole (@Input Int) -> @Output String,
    suspended: @Whole suspend (@Input T) -> @Output T,
) {}
