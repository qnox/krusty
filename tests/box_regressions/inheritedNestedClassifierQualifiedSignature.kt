// MODULE: lib
// FILE: Dep.kt
package dep

abstract class DepBase<T : DepBase.Dir> {
    sealed class Dir(val tag: String) {
        class Sub(tag: String) : Dir(tag)
    }

    abstract fun T.render(): String
    abstract fun echo(d: Dir.Sub): Dir.Sub
}

// MODULE: main(lib)
// FILE: Base.kt
package app

abstract class AbstractBase<T : AbstractBase.SourceDirectory> {
    sealed class SourceDirectory(val path: String) {
        class ForDump(path: String) : SourceDirectory(path)
    }

    abstract fun T.describe(): String
}

abstract class AbstractDumpBase : AbstractBase<AbstractBase.SourceDirectory.ForDump>() {
    override fun AbstractBase.SourceDirectory.ForDump.describe(): String = path
}

class Dir

// FILE: Child.kt
package app

import dep.DepBase

abstract class DepMid(val initial: Dir.Sub) : DepBase<DepBase.Dir.Sub>() {
    override fun Dir.Sub.render(): String = "dep:$tag"
    override fun echo(d: Dir.Sub): Dir.Sub = d

    class Nested {
        fun unwrap(d: Dir.Sub): String = d.tag
    }
}

class DepLeaf(initial: Dir.Sub) : DepMid(initial)

abstract class AbstractCoverage : AbstractDumpBase() {
    override fun SourceDirectory.ForDump.describe(): String = "cov:$path"
}

class ConcreteCoverage : AbstractCoverage()

// FILE: Main.kt
package app

import dep.DepBase

fun box(): String {
    val sub = DepBase.Dir.Sub("leaf")
    val dep = DepLeaf(sub)
    val nested = DepMid.Nested().unwrap(dep.echo(dep.initial))
    val rendered = with(dep) { sub.render() }
    val cov = ConcreteCoverage()
    val described = with(cov) { AbstractBase.SourceDirectory.ForDump("dir").describe() }
    return if (nested == "leaf" && rendered == "dep:leaf" && described == "cov:dir") {
        "OK"
    } else {
        "FAIL:$nested:$rendered:$described"
    }
}
