import java.util.Properties
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("rust")
}

val tauriProperties = Properties().apply {
    val propFile = file("tauri.properties")
    if (propFile.exists()) {
        propFile.inputStream().use { load(it) }
    }
}

// The Kotlin verifier must match the native crate selected by Cargo.
val rustlsAndroidVersion = providers.fileContents(layout.projectDirectory.file("../../../Cargo.lock")).asText.map { lockfile ->
    Regex("""(?m)^name = "rustls-platform-verifier-android"\r?\nversion = "([^"]+)"""")
        .find(lockfile)?.groupValues?.get(1) ?: error("Missing rustls-platform-verifier-android in Cargo.lock")
}

val newPipeBuild = layout.buildDirectory.dir("generated/newpipe")
val onlineTools = rootProject.file("../../../tools/online")
val prepareNewPipe = tasks.register<Exec>("prepareNewPipe") {
    inputs.file(rootProject.file("../../../LICENSE"))
    inputs.files(fileTree(onlineTools) {
        include("prepare-android.mjs", "prepare.mjs", "artifacts.lock.json", "THIRD_PARTY.md")
    })
    outputs.dir(newPipeBuild)
    commandLine("node", onlineTools.resolve("prepare-android.mjs"), newPipeBuild.get().asFile)
}

repositories {
    maven {
        url = uri("https://raw.githubusercontent.com/rustls/rustls-platform-verifier/maven-archive/android-release-support/maven/")
        content { includeModule("org.rustls", "rustls-platform-verifier") }
    }
}

android {
    compileSdk = 36
    namespace = "com.virya.tauri_app"
    defaultConfig {
        applicationId = "com.virya.tauri_app"
        minSdk = 24
        targetSdk = 36
        versionCode = tauriProperties.getProperty("tauri.android.versionCode", "1").toInt()
        versionName = tauriProperties.getProperty("tauri.android.versionName", "1.0")
    }
    buildTypes {
        getByName("debug") {
            applicationIdSuffix = ".debug"
            isDebuggable = true
            isJniDebuggable = true
            isMinifyEnabled = false
            packaging {
                jniLibs.keepDebugSymbols.add("*/arm64-v8a/*.so")
                jniLibs.keepDebugSymbols.add("*/armeabi-v7a/*.so")
                jniLibs.keepDebugSymbols.add("*/x86/*.so")
                jniLibs.keepDebugSymbols.add("*/x86_64/*.so")
            }
        }
        getByName("release") {
            optimization {
               enable = true
            }
            proguardFiles(
                *fileTree(".") {
                  include("**/*.pro")
                  exclude("build/**")
                }.files.toTypedArray()
            )
        }
    }
    compileOptions {
        isCoreLibraryDesugaringEnabled = true
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    sourceSets.named("main") {
        // Share the extractor operations with the Windows subprocess. Each has its own HTTP transport.
        java.srcDir(rootProject.file("../../../tools/newpipe/shared"))
        assets.srcDir(newPipeBuild.get().dir("assets").asFile)
    }
    packaging.resources.excludes.addAll(setOf("META-INF/DEPENDENCIES", "META-INF/LICENSE*", "META-INF/NOTICE*"))
    buildFeatures {
        buildConfig = true
    }
}

kotlin {
    compilerOptions {
        jvmTarget = JvmTarget.JVM_17
    }
}

rust {
    rootDirRel = "../../../"
}

dependencies {
    coreLibraryDesugaring("com.android.tools:desugar_jdk_libs_nio:2.1.5")
    implementation(fileTree(newPipeBuild.map { it.dir("libs") }) { include("*.jar") }.builtBy(prepareNewPipe))
    implementation(rustlsAndroidVersion.map { "org.rustls:rustls-platform-verifier:$it" })
    implementation("androidx.webkit:webkit:1.14.0")
    implementation("androidx.appcompat:appcompat:1.7.1")
    implementation("androidx.activity:activity-ktx:1.10.1")
    implementation("com.google.android.material:material:1.12.0")
    implementation("com.google.android.gms:play-services-auth:22.0.0")
    implementation("androidx.lifecycle:lifecycle-process:2.10.0")
    testImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test.ext:junit:1.1.4")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.5.0")
}

tasks.named("preBuild") { dependsOn(prepareNewPipe) }

apply(from = file("tauri.build.gradle.kts"))
