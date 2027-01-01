import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

// the release key lives outside the repository; without it (another PC) the build is debug-signed: do not publish that
val keyDir = File(System.getProperty("user.home"), ".waku")
val keyFile = File(keyDir, "waku-release.jks")

android {
    namespace = "dev.waku.app"
    compileSdk { version = release(37) { minorApiLevel = 1 } }
    ndkVersion = "27.3.13750724"
    defaultConfig {
        applicationId = "dev.waku.app"
        minSdk = 26
        targetSdk = 36
        versionCode = 16
        versionName = "0.10.0"
        ndk { abiFilters += listOf("arm64-v8a", "x86_64") }
    }
    signingConfigs {
        if (keyFile.exists()) create("release") {
            val secret = keyDir.resolve("signing.properties").readLines().first { it.startsWith("storePassword=") }.substringAfter('=')
            storeFile = keyFile
            storePassword = secret
            keyAlias = "waku"
            keyPassword = secret
        }
    }
    buildTypes {
        release { signingConfig = signingConfigs.getByName(if (keyFile.exists()) "release" else "debug") }
    }
    buildFeatures { compose = true }
}

// waku-core (Rust) built for both ABIs and packed as jniLibs
val sdkDir = Properties().apply { rootProject.file("local.properties").inputStream().use { load(it) } }.getProperty("sdk.dir")
val jni = layout.buildDirectory.dir("rustJniLibs").get().asFile
val windows = System.getProperty("os.name").startsWith("Windows")
val host = if (windows) "windows-x86_64" else if (System.getProperty("os.name").startsWith("Mac")) "darwin-x86_64" else "linux-x86_64"
val llvm = "$sdkDir/ndk/${android.ndkVersion}/toolchains/llvm/prebuilt/$host/bin"
val rust = listOf("arm64-v8a" to "aarch64-linux-android", "x86_64" to "x86_64-linux-android").map { (abi, target) ->
    tasks.register<Exec>("cargo_$abi") {
        val clang = "$llvm/${target}26-clang" + if (windows) ".cmd" else ""
        val env = target.replace('-', '_')
        workingDir = rootProject.file("rust")
        environment("CARGO_TARGET_${env.uppercase()}_LINKER", clang)
        // 16 KB memory pages (newer Android devices)
        environment("CARGO_TARGET_${env.uppercase()}_RUSTFLAGS", "-Clink-arg=-Wl,-z,max-page-size=16384")
        environment("CC_$env", clang)
        environment("AR_$env", "$llvm/llvm-ar" + if (windows) ".exe" else "")
        commandLine("cargo", "build", "--release", "--target", target)
        doLast {
            rootProject.file("rust/target/$target/release/libwaku_android.so").copyTo(jni.resolve("$abi/libwaku_android.so"), overwrite = true)
        }
    }
}
jni.mkdirs()
androidComponents.onVariants { v ->
    v.sources.jniLibs?.addStaticSourceDirectory(jni.absolutePath)
    // hook.js: the same script the desktop's WebView2 helper injects
    v.sources.assets?.addStaticSourceDirectory(rootProject.file("../crates/waku-browser/src/js").absolutePath)
}
tasks.named("preBuild") { dependsOn(rust) }

dependencies {
    val bom = platform("androidx.compose:compose-bom:2026.12.00")
    implementation(bom)
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-extended:1.7.8")
    implementation("androidx.activity:activity-compose:1.13.0")
    implementation("androidx.media3:media3-exoplayer:1.8.0")
    implementation("androidx.media3:media3-exoplayer-hls:1.8.0")
    implementation("androidx.media3:media3-ui:1.8.0")
    implementation("androidx.media3:media3-session:1.8.0")
    implementation("androidx.media3:media3-datasource-okhttp:1.8.0")
    implementation("androidx.webkit:webkit:1.14.0")
    implementation("androidx.work:work-runtime-ktx:2.10.0")
    implementation("io.coil-kt.coil3:coil-compose:3.3.0")
    implementation("io.coil-kt.coil3:coil-network-okhttp:3.3.0")
}
