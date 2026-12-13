import fixture.accessorcall.delegatedOverride
import fixture.accessorcall.inheritedDefault
import fixture.accessorcall.qualifiedDefault

fun main() {
    check(inheritedDefault() == null)
    check(qualifiedDefault() == null)
    println(delegatedOverride())
}
