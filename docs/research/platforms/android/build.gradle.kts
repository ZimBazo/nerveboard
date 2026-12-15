plugins {
    id("com.android.application") version "9.5.1"
}

// Rust, Gradle и JNI используют один временный каталог за пределами исходников.
val output = file(providers.gradleProperty("probeOutput").get())
layout.buildDirectory.set(output.resolve("build"))

android {
    namespace = "dev.nervboard.probe"
    compileSdk = 37
    buildToolsVersion = "36.0.0"

    defaultConfig {
        minSdk = 28
        targetSdk = 36
        versionCode = 1
        versionName = "0.1"
        ndk { abiFilters += "arm64-v8a" }
    }

    sourceSets.getByName("main").jniLibs.directories.add(output.resolve("jniLibs").absolutePath)
    // Файл .so уже обработан llvm-strip в build.sh.
    packaging.jniLibs.keepDebugSymbols += "**/libnervboard_android_probe.so"
}

dependencies {
    implementation("androidx.games:games-activity:4.4.0")
    implementation("androidx.appcompat:appcompat:1.8.0")
}
