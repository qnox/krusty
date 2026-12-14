package krusty

import java.nio.file.Files
import org.gradle.api.DefaultTask
import org.gradle.api.file.ConfigurableFileCollection
import org.gradle.api.file.RegularFileProperty
import org.gradle.api.tasks.InputFiles
import org.gradle.api.tasks.OutputFile
import org.gradle.api.tasks.PathSensitive
import org.gradle.api.tasks.PathSensitivity
import org.gradle.testfixtures.ProjectBuilder
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

abstract class DummyFingerprintProducerTask : DefaultTask() {
    @get:OutputFile
    abstract val fingerprint: RegularFileProperty
}

abstract class DummyFingerprintConsumerTask : DefaultTask() {
    @get:InputFiles
    @get:PathSensitive(PathSensitivity.NONE)
    abstract val classpathFingerprint: ConfigurableFileCollection
}

/**
 * Verifies that wiring `classpathFingerprint` as an `@InputFiles ConfigurableFileCollection` via
 * `flatMap` preserves the inferred producer task dependency while tolerating a missing file
 * before execution.
 */
class GradleApiCompatTest {
    @Test
    fun classpathFingerprintFileCollectionPreservesProducerDependencyAndMissingFileTolerance() {
        val projectDir = Files.createTempDirectory("krusty-fingerprint-wiring").toFile()
        try {
            val project = ProjectBuilder.builder().withProjectDir(projectDir).build()
            val outFile = project.layout.buildDirectory.file("krusty/test/classpath-fingerprint.txt")
            val producer = project.tasks.register("testKrustyClasspath", DummyFingerprintProducerTask::class.java) {
                fingerprint.set(outFile)
            }
            val consumer = project.tasks.register("testWithKrusty", DummyFingerprintConsumerTask::class.java) {
                classpathFingerprint.from(producer.flatMap { it.fingerprint })
            }

            val consumerTask = consumer.get()
            val producerTask = producer.get()
            val deps = consumerTask.taskDependencies.getDependencies(consumerTask)
            assertTrue(
                deps.contains(producerTask),
                "expected consumer to infer dependency on producer task, got: $deps",
            )
            val expectedFile = producerTask.fingerprint.get().asFile
            assertEquals(expectedFile, consumerTask.classpathFingerprint.singleFile)

            expectedFile.parentFile.mkdirs()
            expectedFile.writeText("fp-hash\n")
            assertEquals(expectedFile, consumerTask.classpathFingerprint.singleFile)
        } finally {
            projectDir.deleteRecursively()
        }
    }
}
