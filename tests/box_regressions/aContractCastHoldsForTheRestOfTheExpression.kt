import kotlin.contracts.ExperimentalContracts
import kotlin.contracts.contract

open class Bot

class MockBot : Bot() {
    val client = "O"
    fun send(first: String, second: String) = first + second
}

@OptIn(ExperimentalContracts::class)
fun Bot.mock(): MockBot {
    contract { returns() implies (this@mock is MockBot) }
    return this as MockBot
}

fun pair(first: MockBot, second: String) = second

fun inArguments(bot: Bot): String = bot.mock().send(first = bot.client, second = "K")

fun inSiblingArgument(bot: Bot): String = pair(bot.mock(), bot.client)

fun inRightOperand(bot: Bot): String = bot.mock().client + bot.client

fun inLambda(bot: Bot): String {
    bot.mock().let { return bot.client }
}

fun box(): String {
    val bot = MockBot()
    val result = inArguments(bot) + inSiblingArgument(bot) + inRightOperand(bot) + inLambda(bot)
    return if (result == "OKOOOO") "OK" else result
}
