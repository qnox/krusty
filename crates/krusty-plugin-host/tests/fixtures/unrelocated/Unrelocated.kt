// A plugin built against `kotlin-compiler`, as the distribution's plugin jars are: it names an
// IntelliJ class where it comes from. It reports what it sees of itself by failing to register.
package fixture.unrelocated

import com.intellij.psi.PsiElement
import org.jetbrains.kotlin.compiler.plugin.CompilerPluginRegistrar
import org.jetbrains.kotlin.compiler.plugin.ExperimentalCompilerApi
import org.jetbrains.kotlin.config.CompilerConfiguration

/** A string constant spelled as the class is named in the constant pool. */
const val NAMED = "com/intellij/psi/PsiElement"

/** A string constant spelled as a descriptor of the class. */
const val DESCRIBED = "Lcom/intellij/psi/PsiElement;"

@OptIn(ExperimentalCompilerApi::class)
class UnrelocatedRegistrar : CompilerPluginRegistrar() {
    override val pluginId: String get() = "fixture.unrelocated"
    override val supportsK2: Boolean get() = true

    override fun ExtensionStorage.registerExtensions(configuration: CompilerConfiguration) {
        val source = UnrelocatedRegistrar::class.java.protectionDomain.codeSource
        error(
            "named=$NAMED described=$DESCRIBED " +
                "linked=${PsiElement::class.java.name} " +
                "from=${source?.location?.path?.trimEnd('/')?.substringAfterLast('/')}",
        )
    }
}
