rootProject.name = "notesimple"

pluginManagement {
    repositories {
        google {
            mavenContent {
                includeGroupAndSubgroups("androidx")
                includeGroupAndSubgroups("com.android")
                includeGroupAndSubgroups("com.google")
            }
        }
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    repositories {
        google {
            mavenContent {
                includeGroupAndSubgroups("androidx")
                includeGroupAndSubgroups("com.android")
                includeGroupAndSubgroups("com.google")
            }
        }
        mavenCentral()
    }
}

include(":androidApp")
include(":shared:ui")
include(":shared:common")
include(":shared:core")

if (providers.systemProperty("idea.sync.active").orNull == "true") {
    val hookInstall = providers.exec {
        workingDir(settingsDir)
        commandLine("sh", "scripts/install-git-hooks.sh")
        isIgnoreExitValue = true
    }
    if (hookInstall.result.get().exitValue != 0) {
        logger.warn("Could not install Git hooks: ${hookInstall.standardError.asText.get().trim()}")
    }
}
