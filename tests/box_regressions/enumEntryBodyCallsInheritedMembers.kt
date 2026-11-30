// An enum entry's body is a subclass of its enum. A member it inherits from the enum is called
// through the entry's own class, as any subclass calls an inherited member through `this`:
// implicitly, through an explicit `this`, and for an inherited property's getter.

enum class Both(val n: Int) {
    ONE(1) {
        override fun twice() = n * 2
        override fun named() = this.label() + this.n
    },
    TWO(2) {
        override fun twice() = n + offset()
        override fun named() = label() + n
    };

    abstract fun twice(): Int
    abstract fun named(): String
    fun offset() = n
    fun label() = name.lowercase()
}

fun box(): String {
    if (Both.ONE.twice() + Both.TWO.twice() != 6) return "Fail twice: ${Both.ONE.twice()} ${Both.TWO.twice()}"
    if (Both.ONE.named() + Both.TWO.named() != "one1two2") return "Fail named: ${Both.ONE.named()}"
    return "OK"
}
