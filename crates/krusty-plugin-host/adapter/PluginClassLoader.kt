package krusty.pluginhost

import java.net.JarURLConnection
import java.net.URL
import java.net.URLClassLoader
import java.security.CodeSource
import java.security.ProtectionDomain
import org.jetbrains.org.objectweb.asm.ClassReader
import org.jetbrains.org.objectweb.asm.ClassWriter
import org.jetbrains.org.objectweb.asm.commons.ClassRemapper
import org.jetbrains.org.objectweb.asm.commons.Remapper

/** Where `kotlin-compiler-embeddable` moves the libraries the compiler is built on. */
private const val RELOCATED = "org/jetbrains/kotlin/"

/**
 * A class loader for a plugin classpath over the [compiler]'s. A jar built against `kotlin-compiler`,
 * as the distribution's plugin jars are, names the libraries the compiler is built on where they
 * come from, such as `com/intellij/psi/PsiElement`, while the embeddable compiler this host runs has
 * them relocated. A class name neither the compiler nor the plugin classpath has, but the compiler
 * has relocated, is read as the relocated one, as the plugin's embeddable build would name it.
 */
internal class PluginClassLoader(urls: Array<URL>, private val compiler: ClassLoader) :
    URLClassLoader(urls, compiler) {
    /** Each class name a plugin class mentions, mapped to the name it is read as. */
    private val names = HashMap<String, String>()

    override fun findClass(name: String): Class<*> {
        val path = name.replace('.', '/') + ".class"
        val resource = findResource(path) ?: return super.findClass(name)
        val connection = resource.openConnection()
        connection.useCaches = false
        // The jar stays open as long as the stream, and its manifest and signers are read from it.
        connection.getInputStream().use { input ->
            val relocated = relocate(input.readBytes()) ?: return super.findClass(name)
            // The class keeps what `URLClassLoader` would give it: the classpath entry it came
            // from, that entry's signers and manifest.
            val jar = connection as? JarURLConnection
            val location = jar?.jarFileURL
                ?: urLs.first { resource.toExternalForm().startsWith(it.toExternalForm()) }
            val source = CodeSource(location, jar?.jarEntry?.codeSigners)
            definePackageOf(name, jar, location)
            val domain = ProtectionDomain(source, getPermissions(source), this, null)
            return defineClass(name, relocated, 0, relocated.size, domain)
        }
    }

    private fun definePackageOf(name: String, jar: JarURLConnection?, location: URL) {
        val packageName = name.substringBeforeLast('.', "")
        if (packageName.isEmpty() || getDefinedPackage(packageName) != null) return
        val manifest = jar?.manifest
        try {
            if (manifest != null) {
                definePackage(packageName, manifest, location)
            } else {
                definePackage(packageName, null, null, null, null, null, null, null)
            }
        } catch (_: IllegalArgumentException) {
            // Another thread defined it first.
        }
    }

    private fun readAs(name: String): String = synchronized(names) {
        names.getOrPut(name) {
            val moved = compiler.getResource("$name.class") == null &&
                findResource("$name.class") == null &&
                compiler.getResource("$RELOCATED$name.class") != null
            if (moved) "$RELOCATED$name" else name
        }
    }

    /**
     * [classFile] with the classes it names relocated, or `null` when none of them moves. Only names
     * of classes move, in descriptors and signatures too: a string constant stays what was written.
     */
    private fun relocate(classFile: ByteArray): ByteArray? {
        var changed = false
        val remapper = object : Remapper() {
            override fun map(internalName: String): String {
                val read = readAs(internalName)
                changed = changed || read != internalName
                return read
            }
        }
        val writer = ClassWriter(0)
        ClassReader(classFile).accept(ClassRemapper(writer, remapper), 0)
        return if (changed) writer.toByteArray() else null
    }
}
