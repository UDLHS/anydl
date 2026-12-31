import java.util.Properties
import javax.inject.Inject
import org.gradle.process.ExecOperations

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
    id("com.chaquo.python")
}

android {
    namespace = "io.github.udlhs.anydl"
    compileSdk = 36
    ndkVersion = "28.2.13676358"

    defaultConfig {
        // Permanent: Android sees another ID as another app.
        applicationId = "io.github.udlhs.anydl"
        minSdk = 30
        targetSdk = 36
        versionCode = 5
        versionName = "0.1.4"
        // curl_cffi is published for 64-bit ARM Android only.
        ndk { abiFilters += "arm64-v8a" }
        // Where anydl looks for its updates. Another address is for testing them.
        val releases = providers.gradleProperty("anydl.releases").getOrElse("https://api.github.com/repos/UDLHS/anydl/releases?per_page=30")
        resValue("string", "releases", releases)
    }
    buildFeatures {
        compose = true
        resValues = true
    }
    // The licences of everything inside, which Settings shows.
    sourceSets["main"].assets.directories.add("../licenses")

    // The key is not in the repository. This file, outside of it, says where
    // it is: storeFile, storePassword, keyAlias and keyPassword.
    val signing = providers.gradleProperty("anydl.signing").orNull?.let { path ->
        val values = Properties().apply { file(path).inputStream().use(::load) }
        signingConfigs.create("release") {
            storeFile = file(values.getProperty("storeFile"))
            storePassword = values.getProperty("storePassword")
            keyAlias = values.getProperty("keyAlias")
            keyPassword = values.getProperty("keyPassword")
        }
    }
    buildTypes {
        // Beside the real app, with its own list.
        debug {
            applicationIdSuffix = ".test"
            resValue("string", "app_name", "anydl test")
        }
        release {
            signingConfig = signing
            resValue("string", "app_name", "anydl")
        }
    }
}

/** Builds mobile/core (the anydl engine and the download list) for the phone. */
abstract class BuildEngine : DefaultTask() {
    @get:Inject abstract val exec: ExecOperations
    @get:Internal abstract val crate: DirectoryProperty
    @get:Internal abstract val ndk: DirectoryProperty
    @get:OutputDirectory abstract val output: DirectoryProperty

    // Cargo knows best what has changed, so it is always asked.
    init { outputs.upToDateWhen { false } }

    @TaskAction
    fun build() {
        val windows = System.getProperty("os.name").startsWith("Windows")
        val host = when {
            windows -> "windows-x86_64"
            System.getProperty("os.name").startsWith("Mac") -> "darwin-x86_64"
            else -> "linux-x86_64"
        }
        val bin = ndk.get().dir("toolchains/llvm/prebuilt/$host/bin").asFile
        val clang = bin.resolve("aarch64-linux-android30-clang" + if (windows) ".cmd" else "").path
        val dir = crate.get().asFile
        exec.exec {
            workingDir = dir
            environment("CC_aarch64_linux_android", clang)
            environment("AR_aarch64_linux_android", bin.resolve("llvm-ar" + if (windows) ".exe" else "").path)
            environment("CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER", clang)
            environment("CARGO_TARGET_DIR", dir.resolve("target").path)
            commandLine("cargo", "build", "--lib", "--release", "--locked", "--target", "aarch64-linux-android")
        }
        dir.resolve("target/aarch64-linux-android/release/libanydl_mobile.so")
            .copyTo(output.get().file("arm64-v8a/libanydl_mobile.so").asFile, overwrite = true)
    }
}

val buildEngine = tasks.register<BuildEngine>("buildEngine") {
    crate = layout.projectDirectory.dir("../../core")
    ndk = androidComponents.sdkComponents.ndkDirectory
}

androidComponents.onVariants { variant ->
    variant.sources.jniLibs?.addGeneratedSourceDirectory(buildEngine, BuildEngine::output)
}

dependencies {
    implementation("androidx.activity:activity-compose:1.10.1")
    implementation("androidx.compose.foundation:foundation:1.8.1")
    implementation("androidx.compose.material3:material3:1.3.2")
    // The player, and reading sign-ins from the web view.
    implementation("androidx.media3:media3-exoplayer:1.8.0")
    implementation("androidx.media3:media3-session:1.8.0")
    implementation("androidx.media3:media3-ui:1.8.0")
    implementation("androidx.webkit:webkit:1.14.0")
    // Same version as rustls-platform-verifier-android in mobile/core/Cargo.lock.
    implementation("org.rustls:rustls-platform-verifier:0.2.0")
}

chaquopy {
    defaultConfig {
        version = "3.13"
        pip {
            // Every package is listed in requirements.txt, with the reason.
            options("--no-deps")
            install("-r", "requirements.txt")
        }
    }
}
