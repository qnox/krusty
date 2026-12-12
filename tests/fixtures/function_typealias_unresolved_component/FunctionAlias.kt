// A function typealias whose right-hand side names a type this compile never loaded is still
// that alias. The unresolved name is reported on the right-hand side. Uses of the alias are not
// unresolved references.
typealias ReturnValueTransformer = (MissingContext, String, String?) -> String?
typealias ArgumentsTransformer = (MissingContext, String, List<String?>) -> List<String?>
typealias ExceptionHandler = (MissingContext, String?, Any) -> Boolean

fun createMethodEntry(onMethodEntry: ArgumentsTransformer) {}

fun createMethodExit(onMethodExit: ReturnValueTransformer) {}

fun createException(callback: ExceptionHandler) {}
