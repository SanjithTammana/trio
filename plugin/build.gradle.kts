plugins {
    id("org.jetbrains.kotlin.jvm") version "2.4.21"
    id("org.jetbrains.intellij.platform") version "2.20.1"
    // One look for all code: `gradlew ktfmtFormat` writes it, the build on GitHub checks it.
    id("com.ncorti.ktfmt.gradle") version "0.29.0"
}

group = "dev.trio"

// GitHub gives each release its number (.github/workflows/build.yml).
version = providers.gradleProperty("pluginVersion").getOrElse("0.5.0")

repositories {
    mavenCentral()
    intellijPlatform { defaultRepositories() }
}

dependencies {
    intellijPlatform {
        // The IDE on this machine when there is one; a downloaded one elsewhere, for example on GitHub.
        val here = providers.gradleProperty("ideHome").orNull?.takeIf { it.isNotBlank() && file(it).isDirectory }
        if (here != null) local(here) else pycharm(providers.gradleProperty("ideVersion"))
        bundledPlugin("com.intellij.platform.vcs")
        bundledModule("intellij.platform.vcs.core")
        bundledModule("intellij.platform.vcs.shared")
        bundledModule("intellij.platform.vcs.impl.shared")
        pluginVerifier()
        zipSigner()
    }
    testImplementation(kotlin("stdlib"))
    testImplementation("org.junit.jupiter:junit-jupiter:5.13.4")
    testRuntimeOnly("org.junit.platform:junit-platform-launcher")
}

kotlin { jvmToolchain(25) }

ktfmt {
    kotlinLangStyle()
    maxWidth = 140
}

intellijPlatform {
    buildSearchableOptions = false
    instrumentCode = false
    pluginConfiguration {
        ideaVersion {
            sinceBuild = "263"
            untilBuild = provider { null }
        }
    }
    pluginVerification {
        ides {
            providers
                .gradleProperty("verifyWith")
                .orNull
                ?.split(";")
                ?.filter { it.isNotBlank() }
                ?.map(::file)
                ?.filter { it.isDirectory }
                ?.ifEmpty { null }
                ?.forEach { local(it) } ?: recommended()
        }
    }
    signing {
        certificateChain = providers.environmentVariable("CERTIFICATE_CHAIN")
        privateKey = providers.environmentVariable("PRIVATE_KEY")
        password = providers.environmentVariable("PRIVATE_KEY_PASSWORD")
    }
    publishing { token = providers.environmentVariable("PUBLISH_TOKEN") }
}

// Trio's own program goes with the plugin, one for each kind of computer: `bin/windows-aarch64/trio.exe`, built from Trio's source (see
// README).
val programs = providers.gradleProperty("trioPrograms").get().split(";").map { it.trim().split("=", limit = 2) }

tasks.named<org.jetbrains.intellij.platform.gradle.tasks.PrepareSandboxTask>("prepareSandbox") {
    for ((kind, file) in programs) from(file) { into(pluginName.map { "$it/bin/$kind" }) }
}

tasks.test { useJUnitPlatform() }

// Where the IDE is that this is built against, for tools/attack.mjs.
tasks.register("whereIde") {
    val at = intellijPlatform.platformPath.toString()
    doLast { println(at) }
}

// Test driver for the sandbox. Left out of normal builds.
val check = providers.gradleProperty("check").isPresent

if (check) sourceSets.main { kotlin.srcDir("src/check/kotlin") }

val pluginXml =
    tasks.register<Copy>("pluginXml") {
        val hook = if (check) """<postStartupActivity implementation="trio.check.Driver"/>""" else ""
        inputs.property("hook", hook)
        from("src/main/resources/META-INF/plugin.xml")
        into(layout.buildDirectory.dir("pluginXml"))
        filter { it.replace("<!-- check -->", hook) }
    }

tasks.patchPluginXml { inputFile = layout.file(pluginXml.map { it.destinationDir.resolve("plugin.xml") }) }
