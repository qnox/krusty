package krusty

import java.io.ByteArrayOutputStream
import java.io.File
import java.io.PrintWriter
import java.nio.file.Files
import java.util.spi.ToolProvider
import org.gradle.testfixtures.ProjectBuilder
import kotlin.test.Test
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/**
 * Guards compatibility with older Gradle versions in the OSS corpus (for example Gradle 8.2.1):
 * the plugin is compiled against a newer Gradle API wrapper, so avoiding post-8.2 APIs like
 * `Provider.filter(Spec)` prevents runtime `NoSuchMethodError`s.
 */
class GradleApiCompatTest {
    @Test
    fun onlyExistingFileMapsMissingFilesToAbsentWithoutProviderFilter() {
        val projectDir = Files.createTempDirectory("krusty-provider-compat").toFile()
        try {
            val project = ProjectBuilder.builder().withProjectDir(projectDir).build()
            val presentFile = File(projectDir, "present.txt").apply { writeText("ok") }
            val missingFile = File(projectDir, "missing.txt")

            val source = project.objects.fileProperty()
            val absent = project.objects.fileProperty()
            val filtered = source.onlyExistingFile(project.providers, absent)

            source.set(presentFile)
            assertTrue(filtered.isPresent)
            assertTrue(filtered.get().asFile == presentFile)

            source.set(missingFile)
            assertFalse(filtered.isPresent)
        } finally {
            projectDir.deleteRecursively()
        }
    }

    @Test
    fun compiledPluginBytecodeDoesNotCallGradle85ProviderFilter() {
        val javap = ToolProvider.findFirst("javap").orElseThrow()
        val classUrl = KrustyKotlinPlugin::class.java.protectionDomain.codeSource.location
        val classesRoot = File(classUrl.toURI())
        val classFiles = classesRoot.walkTopDown().filter { it.isFile && it.extension == "class" }.toList()
        assertTrue(classFiles.isNotEmpty(), "expected compiled plugin classes under $classesRoot")

        for (classFile in classFiles) {
            val stdout = ByteArrayOutputStream()
            val stderr = ByteArrayOutputStream()
            val exit = javap.run(
                PrintWriter(stdout, true),
                PrintWriter(stderr, true),
                "-c",
                "-p",
                classFile.absolutePath,
            )
            assertTrue(exit == 0, "javap failed on ${classFile.name}: $stderr")
            val text = stdout.toString(Charsets.UTF_8)
            assertFalse(
                text.contains("org/gradle/api/provider/Provider.filter:"),
                "${classFile.name} calls Gradle 8.5+ Provider.filter:\n$text",
            )
        }
    }
}
