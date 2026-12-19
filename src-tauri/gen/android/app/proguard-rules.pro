# Add project specific ProGuard rules here.
# You can control the set of applied configuration files using the
# proguardFiles setting in build.gradle.
#
# For more details, see
#   http://developer.android.com/guide/developing/tools/proguard.html

# If your project uses WebView with JS, uncomment the following
# and specify the fully qualified class name to the JavaScript interface
# class:
#-keepclassmembers class fqcn.of.javascript.interface.for.webview {
#   public *;
#}

# Uncomment this to preserve the line number information for
# debugging stack traces.
#-keepattributes SourceFile,LineNumberTable

# If you keep the line number information, uncomment this to
# hide the original source file name.
#-renamesourcefileattribute SourceFile

# Loaded by the Rust TLS verifier through JNI.
-keep, includedescriptorclasses class org.rustls.platformverifier.** { *; }

-keep class com.virya.tauri_app.AndroidYoutubeExtractor {
    public static java.lang.String run(java.lang.String, java.lang.String);
}
# Required by NewPipeExtractor for its JavaScript interpreter.
-keep class org.mozilla.javascript.** { *; }
-keep class org.mozilla.classfile.ClassFileWriter
-dontwarn org.mozilla.javascript.tools.**
# Rhino ships desktop Java integration alongside the interpreter used on Android.
-dontwarn java.beans.*
-dontwarn jdk.dynalink.**
