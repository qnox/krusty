// WITH_POWER_ASSERT
// WITH_STDLIB
// BUILT_IN_PLUGINS
fun aligned(m: Int): String {
    try {
        require(m == 1 ||
            m == 2)
    } catch (e: IllegalArgumentException) {
        return "${e.message}"
    }
    return "passed"
}

fun lessIndented(m: Int): String {
    try {
        if (m > 0) require(m == 3 ||
  m == 4)
    } catch (e: IllegalArgumentException) {
        return "${e.message}"
    }
    return "passed"
}

fun blankLines(m: Int): String {
    try {
        if (m > 0) require(

        m ==

            5
        )
    } catch (e: IllegalArgumentException) {
        return "${e.message}"
    }
    return "passed"
}

fun tabs(m: Int): String {
    try {
		require(m == 7 &&
			m > 0)
    } catch (e: IllegalArgumentException) {
        return "${e.message}"
    }
    return "passed"
}

fun unindented(m: Int): String {
    try {
        if (m > 0) require(m
== 7)
    } catch (e: IllegalArgumentException) {
        return "${e.message}"
    }
    return "passed"
}

fun farIndented(m: Int): String {
    try {
        if (m > 0) require(m == 8 ||
                                m == 9)
    } catch (e: IllegalArgumentException) {
        return "${e.message}"
    }
    return "passed"
}

fun shortBlankLine(m: Int): String {
    try {
        require(m == 10 ||
  
            m == 11)
    } catch (e: IllegalArgumentException) {
        return "${e.message}"
    }
    return "passed"
}

fun twoBlankLines(m: Int): String {
    try {
        require(m == 12 ||


            m == 13)
    } catch (e: IllegalArgumentException) {
        return "${e.message}"
    }
    return "passed"
}

fun spacedBlankLine(m: Int): String {
    try {
        require(m == 14 ||
                    
            m == 15)
    } catch (e: IllegalArgumentException) {
        return "${e.message}"
    }
    return "passed"
}

fun innerTabs(m: Int): String {
    try {
        require(m	==	16 &&	m >		17 || m ==	18)
    } catch (e: IllegalArgumentException) {
        return "${e.message}"
    }
    return "passed"
}

fun box(): String {
    val alignedMessage = aligned(6)
    if (alignedMessage != "\nrequire(m == 1 ||\n        | |\n        | false\n        6\n\n    m == 2)\n    | |\n    | false\n    6\n") return "aligned: $alignedMessage"
    val lessIndentedMessage = lessIndented(6)
    if (lessIndentedMessage != "\n                 require(m == 3 ||\n                         | |\n                         | false\n                         6\n\nm == 4)\n| |\n| false\n6\n") return "lessIndented: $lessIndentedMessage"
    val blankLinesMessage = blankLines(6)
    if (blankLinesMessage != "\n           require(\n\nm ==\n| |\n| false\n6\n\n    5\n)\n") return "blankLines: $blankLinesMessage"
    val tabsMessage = tabs(6)
    if (tabsMessage != "\nrequire(m == 7 &&\n        | |\n        | false\n        6\n\n\tm > 0)\n") return "tabs: $tabsMessage"
    val unindentedMessage = unindented(6)
    if (unindentedMessage != "\n                   require(m\n                           |\n                           6\n\n== 7)\n|\nfalse\n") return "unindented: $unindentedMessage"
    val farIndentedMessage = farIndented(6)
    if (farIndentedMessage != "\nrequire(m == 8 ||\n        | |\n        | false\n        6\n\n             m == 9)\n             | |\n             | false\n             6\n") return "farIndented: $farIndentedMessage"
    val shortBlankLineMessage = shortBlankLine(6)
    if (shortBlankLineMessage != "\nrequire(m == 10 ||\n        | |\n        | false\n        6\n\n    m == 11)\n    | |\n    | false\n    6\n") return "shortBlankLine: $shortBlankLineMessage"
    val twoBlankLinesMessage = twoBlankLines(6)
    if (twoBlankLinesMessage != "\nrequire(m == 12 ||\n        | |\n        | false\n        6\n\n\n    m == 13)\n    | |\n    | false\n    6\n") return "twoBlankLines: $twoBlankLinesMessage"
    val spacedBlankLineMessage = spacedBlankLine(6)
    if (spacedBlankLineMessage != "\nrequire(m == 14 ||\n        | |\n        | false\n        6\n            \n    m == 15)\n    | |\n    | false\n    6\n") return "spacedBlankLine: $spacedBlankLineMessage"
    val innerTabsMessage = innerTabs(6)
    if (innerTabsMessage != "\nrequire(m\t==\t16 &&\tm >\t\t17 || m ==\t18)\n        |\t| \t     \t   \t\t      | |\n        |\t| \t     \t   \t\t      | false\n        |\t| \t     \t   \t\t      6\n        |\tfalse\n        6\n") return "innerTabs: $innerTabsMessage"
    return "OK"
}
