package krusty.pluginhost

import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.DataInputStream
import java.io.DataOutputStream
import java.net.URL
import java.net.URLClassLoader

/** Where `kotlin-compiler-embeddable` moves the libraries the compiler is built on. */
private const val RELOCATED = "org/jetbrains/kotlin/"

private val INTERNAL_NAME = Regex("""[A-Za-z_$][\w$]*(/[\w$]+)+""")

/** A class named inside a descriptor or a generic signature. */
private val DESCRIBED_NAME = Regex("""L([A-Za-z_$][\w$]*(?:/[\w$]+)+)(?=[;<])""")

/**
 * A class loader for a plugin classpath over the [compiler]'s. A jar built against `kotlin-compiler`,
 * as the distribution's plugin jars are, names the libraries the compiler is built on where they
 * come from, such as `com/intellij/psi/PsiElement`, while the embeddable compiler this host runs has
 * them relocated. A name neither the compiler nor the plugin classpath has, but the compiler has
 * relocated, is read as the relocated one, as the plugin's embeddable build would name it.
 */
internal class PluginClassLoader(urls: Array<URL>, private val compiler: ClassLoader) :
    URLClassLoader(urls, compiler) {
    /** Each class name a plugin class mentions, mapped to the name it is read as. */
    private val names = HashMap<String, String>()

    override fun findClass(name: String): Class<*> {
        val resource = findResource(name.replace('.', '/') + ".class") ?: return super.findClass(name)
        val relocated = relocate(resource.openStream().use { it.readBytes() }) ?: return super.findClass(name)
        val packageName = name.substringBeforeLast('.', "")
        if (packageName.isNotEmpty() && getPackage(packageName) == null) {
            definePackage(packageName, null, null, null, null, null, null, null)
        }
        return defineClass(name, relocated, 0, relocated.size)
    }

    private fun readAs(name: String): String = synchronized(names) {
        names.getOrPut(name) {
            val moved = compiler.getResource("$name.class") == null &&
                findResource("$name.class") == null &&
                compiler.getResource("$RELOCATED$name.class") != null
            if (moved) "$RELOCATED$name" else name
        }
    }

    private fun rewrite(constant: String): String =
        if (INTERNAL_NAME.matches(constant)) {
            readAs(constant)
        } else {
            DESCRIBED_NAME.replace(constant) { "L" + readAs(it.groupValues[1]) }
        }

    /** [classFile] with its constant pool's names relocated, or `null` when none of them moves. */
    private fun relocate(classFile: ByteArray): ByteArray? {
        val input = DataInputStream(ByteArrayInputStream(classFile))
        val bytes = ByteArrayOutputStream(classFile.size)
        val output = DataOutputStream(bytes)
        var changed = false
        output.writeInt(input.readInt())
        output.writeInt(input.readInt())
        val count = input.readUnsignedShort()
        output.writeShort(count)
        var index = 1
        while (index < count) {
            val tag = input.readUnsignedByte()
            output.writeByte(tag)
            if (tag == 1) {
                val constant = input.readUTF()
                val read = rewrite(constant)
                changed = changed || read != constant
                output.writeUTF(read)
            } else {
                val size = when (tag) {
                    7, 8, 16, 19, 20 -> 2
                    15 -> 3
                    3, 4, 9, 10, 11, 12, 17, 18 -> 4
                    5, 6 -> 8
                    else -> throw Refused("a plugin class has a constant of unknown tag $tag")
                }
                val entry = ByteArray(size)
                input.readFully(entry)
                output.write(entry)
                // A long or a double takes two slots.
                if (tag == 5 || tag == 6) index++
            }
            index++
        }
        if (!changed) return null
        input.copyTo(output)
        output.flush()
        return bytes.toByteArray()
    }
}
