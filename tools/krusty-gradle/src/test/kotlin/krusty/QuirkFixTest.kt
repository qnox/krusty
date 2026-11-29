package krusty

import kotlin.test.Test
import kotlin.test.assertEquals

class QuirkFixTest {
    @Test
    fun aPropertyValueFixesEveryQuirkOfItsKindOrOnlyTheNamedOnes() {
        assertEquals("-Xfix-kotlinc-defects", QuirkFix.DEFECTS.argumentFor("true"))
        assertEquals("-Xfix-kotlinc-defects", QuirkFix.DEFECTS.argumentFor("True"))
        assertEquals(null, QuirkFix.DEFECTS.argumentFor("false"))
        assertEquals(null, QuirkFix.DEFECTS.argumentFor("False"))
        assertEquals(null, QuirkFix.JVM_PLATFORM_BEHAVIOR.argumentFor(" "))
        assertEquals(
            "-Xjvm-platform-behavior=NativeClassInitializesAlone,ArrayListAddAllGrowsBeforeReadingItsArgument",
            QuirkFix.JVM_PLATFORM_BEHAVIOR.argumentFor(
                "NativeClassInitializesAlone,ArrayListAddAllGrowsBeforeReadingItsArgument",
            ),
        )
    }

    @Test
    fun anArgumentNamesTheFixThatProducedIt() {
        for (fix in QuirkFix.entries) {
            assertEquals(fix, QuirkFix.of(fix.argumentFor("true")!!))
            assertEquals(fix, QuirkFix.of(fix.argumentFor("SomeQuirk")!!))
        }
        assertEquals(null, QuirkFix.of("-Xfix-kotlinc-defectsx"))
    }
}
