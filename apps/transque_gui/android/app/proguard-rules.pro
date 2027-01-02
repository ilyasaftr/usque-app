# JNI entry points are resolved by exact Java class and method names.
-keep class net.klawu.transque.NativeEngine {
    *;
}
-keepclasseswithmembernames class * {
    native <methods>;
}

# Android instantiates these components from the manifest. Keep the service's
# @Keep callbacks as their names are also resolved by Rust through JNI.
-keep class net.klawu.transque.MainActivity { *; }
-keep class net.klawu.transque.TransqueVpnService { *; }
-keep @androidx.annotation.Keep class * { *; }
-keepclassmembers class * {
    @androidx.annotation.Keep <methods>;
}
