plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

android {
    namespace = "org.openiptv.player"
    compileSdk = 37
    ndkVersion = "30.0.16248370"

    defaultConfig {
        applicationId = "org.openiptv.player"
        minSdk = 24
        targetSdk = 36
        // One number for every platform. The stage shown in the app comes from core's about.rs.
        val workspaceVersion = Regex("(?m)^version = \"(.+)\"")
            .find(rootProject.projectDir.parentFile.resolve("Cargo.toml").readText())!!
            .groupValues[1]
        versionName = workspaceVersion
        // Android needs a larger number each time, so 1.2.3 becomes 1002003.
        versionCode = workspaceVersion.split(".").map(String::toInt).let { (major, minor, patch) -> major * 1_000_000 + minor * 1_000 + patch }
    }

    buildFeatures {
        compose = true
    }

    sourceSets["main"].kotlin.directories.add(layout.buildDirectory.dir("generated/uniffi").get().asFile.path)
    // The desktop's icons, so they exist once. Only this folder: assets/screens must never ship.
    sourceSets["main"].assets.directories.add(rootProject.projectDir.parentFile.resolve("assets/home_icons").path)

    androidResources {
        ignoreAssetsPattern = "!Mockup.png"
    }
}

// The Rust core is built with the app, so this repository stays the one source of truth.
val repoRoot: File = rootProject.projectDir.parentFile
val nativeLibs = project.file("src/main/jniLibs")

val ndkDirectory = androidComponents.sdkComponents.ndkDirectory

val buildRust = tasks.register<Exec>("buildRust") {
    workingDir = repoRoot
    doFirst { environment("ANDROID_NDK_HOME", ndkDirectory.get().asFile.path) }
    commandLine(
        "cargo", "ndk",
        "-t", "arm64-v8a", "-t", "armeabi-v7a", "-t", "x86_64",
        "-P", "24",
        "-o", nativeLibs.path,
        "build", "-p", "openiptv-mobile", "--release", "--lib",
    )
}

val generateBindings = tasks.register<Exec>("generateBindings") {
    dependsOn(buildRust)
    workingDir = repoRoot
    commandLine(
        "cargo", "run", "-q", "-p", "openiptv-mobile", "--features", "bindgen", "--bin", "uniffi-bindgen", "--",
        "generate", "--library", nativeLibs.resolve("arm64-v8a/libopeniptv_mobile.so").path,
        "--language", "kotlin", "--no-format",
        "--out-dir", layout.buildDirectory.dir("generated/uniffi").get().asFile.path,
    )
}

tasks.named("preBuild") {
    dependsOn(generateBindings)
}

dependencies {
    val media3 = "1.11.1"
    implementation(platform("androidx.compose:compose-bom:2026.09.00"))
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.activity:activity-compose:1.13.0")
    implementation("androidx.tv:tv-material:1.1.0")
    implementation("androidx.media3:media3-exoplayer:$media3")
    implementation("androidx.media3:media3-exoplayer-hls:$media3")
    implementation("androidx.media3:media3-exoplayer-dash:$media3")
    implementation("androidx.media3:media3-exoplayer-smoothstreaming:$media3")
    implementation("androidx.media3:media3-exoplayer-rtsp:$media3")
    implementation("androidx.media3:media3-ui:$media3")
    implementation("net.java.dev.jna:jna:5.19.1@aar")
    implementation(project(":decoder-ffmpeg"))
    implementation("io.coil-kt:coil-compose:2.7.0")
    implementation("io.coil-kt:coil-svg:2.7.0")
    implementation("com.caverock:androidsvg-aar:1.4")
}
