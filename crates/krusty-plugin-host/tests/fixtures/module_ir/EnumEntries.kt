package entries

import java.util.concurrent.TimeUnit
import kotlin.text.RegexOption.IGNORE_CASE
import kotlin.text.RegexOption.COMMENTS as C

fun unit(): TimeUnit = TimeUnit.SECONDS

fun option(): RegexOption = IGNORE_CASE

fun qualified(): RegexOption = kotlin.text.RegexOption.MULTILINE

fun defaulted(option: RegexOption = RegexOption.MULTILINE): RegexOption = option

fun passed(): RegexOption = defaulted(RegexOption.LITERAL)

fun aliased(): RegexOption = C

fun quoted(): TimeUnit = TimeUnit.`DAYS`

fun quotedInCall(): RegexOption = defaulted(RegexOption.`LITERAL`)
