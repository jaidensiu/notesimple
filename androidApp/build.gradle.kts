import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    alias(libs.plugins.androidApplication)
    alias(libs.plugins.composeCompiler)
}

kotlin {
    compilerOptions {
        jvmTarget = JvmTarget.JVM_11
    }
}
// ---- Rust core + PDFium native libraries -------------------------------------------------
val rustJniDir = layout.buildDirectory.dir("notesimpleJniLibs")
val coreDir = rootProject.file("core")
val pdfiumDir = rootProject.file("third_party/pdfium")

val fetchPdfium = tasks.register<Exec>("fetchPdfium") {
    description = "Downloads pinned PDFium binaries (checksum-verified)"
    commandLine(rootProject.file("scripts/fetch-pdfium.sh").absolutePath)
    outputs.dir(pdfiumDir)
    val pdf = pdfiumDir
    onlyIf {
        !pdf.resolve("android-arm64/lib/libpdfium.so").exists() ||
            !pdf.resolve("android-x64/lib/libpdfium.so").exists()
    }
}

val buildRustCore = tasks.register<Exec>("buildRustCore") {
    description = "Builds the Rust core for Android ABIs with cargo-ndk"
    dependsOn(fetchPdfium)
    workingDir = coreDir
    inputs.dir(coreDir.resolve("src"))
    inputs.file(coreDir.resolve("Cargo.toml"))
    inputs.file(coreDir.resolve("Cargo.lock")).optional()
    outputs.dir(rustJniDir)
    val out = rustJniDir.get().asFile
    val cargoOut = temporaryDir
    val cargo =
        File(System.getProperty("user.home"), ".cargo/bin/cargo").takeIf { it.exists() }?.absolutePath ?: "cargo"
    commandLine(
        cargo,
        "ndk",
        "-t",
        "arm64-v8a",
        "-t",
        "x86_64",
        "--platform",
        "29",
        "-o",
        cargoOut.absolutePath,
        "build",
        "--release",
    )
    val pdf = pdfiumDir
    doLast {
        for ((abi, dir) in listOf("arm64-v8a" to "android-arm64", "x86_64" to "android-x64")) {
            // cargo-ndk also copies libraries left by earlier builds.
            cargoOut.resolve(
                "$abi/libnotesimple_core.so",
            ).copyTo(out.resolve("$abi/libnotesimple_core.so"), overwrite = true)
            pdf.resolve("$dir/lib/libpdfium.so").copyTo(out.resolve("$abi/libpdfium.so"), overwrite = true)
        }
    }
}
tasks.named("preBuild") { dependsOn(buildRustCore) }

dependencies {
    implementation(project(":shared:ui"))
    implementation(libs.androidx.fragment)

    implementation(libs.androidx.activity.compose)

    implementation(libs.compose.uiToolingPreview)
    debugImplementation(libs.compose.uiTooling)
}

android {
    namespace = "com.jaidensiu.notesimple"
    compileSdk {
        version = release(libs.versions.android.compileSdk.get().toInt()) {
            minorApiLevel = libs.versions.android.compileSdkMinor.get().toInt()
        }
    }

    defaultConfig {
        applicationId = "com.jaidensiu.notesimple"
        minSdk = libs.versions.android.minSdk.get().toInt()
        targetSdk = libs.versions.android.targetSdk.get().toInt()
        versionCode = 1
        versionName = "1.0"
        // the Rust core and PDFium are only built for these
        ndk { abiFilters += listOf("arm64-v8a", "x86_64") }
    }
    packaging {
        resources {
            excludes += "/META-INF/{AL2.0,LGPL2.1}"
        }
    }
    buildTypes {
        release {
            isMinifyEnabled = false
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro",
            )
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_11
        targetCompatibility = JavaVersion.VERSION_11
    }
    buildFeatures {
        compose = true
    }
    sourceSets.getByName("main").jniLibs.directories.add(rustJniDir.get().asFile.absolutePath)
}
