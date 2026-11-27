// Media3's FFmpeg audio decoder, source from androidx/media 1.11.1 (Apache-2.0, see LICENSE-media3).
// src/main/jniLibs holds an LGPL build of FFmpeg 6.0. See NOTICE and build_ffmpeg.sh.
plugins {
    id("com.android.library")
}

android {
    namespace = "androidx.media3.decoder.ffmpeg"
    compileSdk = 37

    defaultConfig {
        minSdk = 24
        consumerProguardFiles("proguard-rules.txt")
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_11
        targetCompatibility = JavaVersion.VERSION_11
    }
}

dependencies {
    val media3 = "1.11.1"
    api("androidx.media3:media3-decoder:$media3")
    implementation("androidx.media3:media3-exoplayer:$media3")
    implementation("androidx.annotation:annotation:1.9.1")
    compileOnly("org.checkerframework:checker-qual:3.49.0")
}
