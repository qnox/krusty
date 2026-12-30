package entries

import java.util.concurrent.TimeUnit
import kotlin.text.RegexOption.IGNORE_CASE

fun unit(): TimeUnit = TimeUnit.SECONDS

fun option(): RegexOption = IGNORE_CASE

fun qualified(): RegexOption = kotlin.text.RegexOption.MULTILINE

fun defaulted(option: RegexOption = RegexOption.MULTILINE): RegexOption = option

fun passed(): RegexOption = defaulted(RegexOption.LITERAL)
