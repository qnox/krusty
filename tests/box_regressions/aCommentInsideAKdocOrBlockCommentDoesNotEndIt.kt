class Query {
    /**
     * Appends a comment wrapped by `/* */`, like the `/*FORCE_MASTER*/` hint.
     */
    fun comment(): String = "O"
}
/* outer /* inner */ still a comment */ val k = "K"
fun box(): String = Query().comment() + k
