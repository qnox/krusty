package krusty

import java.io.ByteArrayOutputStream
import java.io.File
import java.io.PrintWriter
import java.nio.file.Files
import java.util.spi.ToolProvider
import org.gradle.api.DefaultTask
import org.gradle.api.file.RegularFileProperty
import org.gradle.api.tasks.InputFile
import org.gradle.api.tasks.Optional
import org.gradle.api.tasks.OutputFile
import org.gradle.testfixtures.ProjectBuilder
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

abstract class DummyFingerprintProducerTask : DefaultTask() {
    @get:OutputFile
    abstract val fingerprint: RegularFileProperty
}

abstract class DummyFingerprintConsumerTask : DefaultTask() {
    @get:InputFile
    @get:Optional
    abstract val classpathFingerprint: RegularFileProperty
}

/**
 * Guards compatibility with older Gradle versions in the OSS corpus (for example Gradle 8.2.1):
 * the plugin is compiled against a newer Gradle API wrapper, so avoiding post-8.2 APIs like
 * `Provider.filter(Spec)` prevents runtime `NoSuchMethodError`s.
 */
class GradleApiCompatTest {
    @Test
    fun onlyExistingFileMapsMissingFilesToAbsentAndUpdatesWhenCreatedWithoutProviderFilter() {
        val projectDir = Files.createTempDirectory("krusty-provider-compat").toFile()
        try {
            val project = ProjectBuilder.builder().withProjectDir(projectDir).build()
            val presentFile = File(projectDir, "present.txt").apply { writeText("ok") }
            val missingFile = File(projectDir, "missing.txt")

            val source = project.objects.fileProperty()
            val filtered = source.onlyExistingFile(project.providers)

            source.set(presentFile)
            assertTrue(filtered.isPresent)
            assertEquals(presentFile, filtered.get().asFile)

            source.set(missingFile)
            assertFalse(filtered.isPresent)

            missingFile.writeText("created")
            assertTrue(filtered.isPresent)
            assertEquals(missingFile, filtered.get().asFile)
        } finally {
            projectDir.deleteRecursively()
        }
    }

    @Test
    fun producerDependencyAndFingerprintPresenceSurviveOnlyExistingFile() {
        val projectDir = Files.createTempDirectory("krusty-fingerprint-wiring").toFile()
        try {
            val project = ProjectBuilder.builder().withProjectDir(projectDir).build()
            val outFile = project.layout.buildDirectory.file("krusty/test/classpath-fingerprint.txt")
            val producer = project.tasks.register("testKrustyClasspath", DummyFingerprintProducerTask::class.java) {
                fingerprint.set(outFile)
            }
            val consumer = project.tasks.register("testWithKrusty", DummyFingerprintConsumerTask::class.java) {
                dependsOn(producer)
                classpathFingerprint.set(
                    producer.flatMap { it.fingerprint }.onlyExistingFile(project.providers),
                )
            }

            val consumerTask = consumer.get()
            val producerTask = producer.get()
            val deps = consumerTask.taskDependencies.getDependencies(consumerTask)
            assertTrue(
                deps.contains(producerTask),
                "expected consumer to depend on producer task, got: $deps",
            )
            assertFalse(consumerTask.classpathFingerprint.isPresent)

            producerTask.fingerprint.get().asFile.apply {
                parentFile.mkdirs()
                writeText("fp-hash\n")
            }
            assertTrue(consumerTask.classpathFingerprint.isPresent)
            assertEquals(producerTask.fingerprint.get().asFile, consumerTask.classpathFingerprint.get().asFile)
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
