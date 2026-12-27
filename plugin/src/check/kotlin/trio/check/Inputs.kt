package trio.check

import kotlin.random.Random

internal object Inputs {
    /** What a person could write into any box. */
    val TYPED =
        listOf(
            "",
            " ",
            "a",
            "<html><b>bold</b><img src=x>",
            "<html><h1>big",
            "\u202Egnp.exe",
            "\uD83D\uDE00\uD83D",
            "../../etc/passwd",
            "C:\\con\\nul",
            "%s%n%d",
            "/apply",
            "/limit 0",
            "@",
            "@nobody hi",
            "@all",
            "\u0000\u0007\u001b[31m",
            "مرحبا שלום",
            "x".repeat(400),
            "w ".repeat(6000),
            "[a](%zz)",
            "[a](file:///C:/../x#L99999999)",
            "`",
            "**",
            "| a | b |",
            "1\n2\n\n3",
            "\$(calc)",
            "'\"\\",
            "Give builder work",
            "Alpha",
            "null",
            "0",
        )
    /** What makes the pretend agents write, ask, fail, hand over work or run out. */
    val ASKED =
        listOf(
            "WRITE a.txt one",
            "WRITE b/c.txt two|three",
            "WRITE <html>.txt x",
            "ASK",
            "ASK",
            "FAILS",
            "SLOW",
            "LIMIT",
            "TEST ok npm test",
            "TEST bad pytest",
            "GIVE builder: WRITE d.txt four",
            "GIVE reviewer: look",
            "USE what_changed {} USE report_finding {\"file\":\"a.txt\",\"line\":1,\"level\":\"must\",\"title\":\"<html><b>x\",\"why\":\"w\"}",
            "USE judge_finding {\"id\":\"f1\",\"fixed\":true}",
            "COST 3.5",
            "ECHO <html><b>x</b> [l](%zz) ```",
            "hello",
            "WRITE a.txt " + "long|".repeat(300),
        )

    /** A plan as a lead would propose it, of steps that end in every way. */
    fun proposal(rnd: Random, seats: List<String>) =
        List(1 + rnd.nextInt(4)) { i ->
                val task = listOf("WRITE p.txt x", "SLOW", "FAR 1 3", "hello", "FAILS").random(rnd)
                """{"to":"${seats.random(rnd)}","task":"$task","after":[${if (i > 0 && rnd.nextBoolean()) i else ""}]}"""
            }
            .joinToString(",", """{"goal":"Any order","steps":[""", "]}")
}
