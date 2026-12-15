-keep class com.airrelay.android.core.AirRelayNative { *; }
-keepclasseswithmembernames class * {
    native <methods>;
}
-keepattributes *Annotation*, Signature
