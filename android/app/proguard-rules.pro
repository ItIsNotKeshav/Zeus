# UniFFI bindings call into the engine through JNA, which reflects on these.
-keep class com.sun.jna.** { *; }
-keep class * implements com.sun.jna.** { *; }
-keep class app.zeus.core.** { *; }
-dontwarn java.awt.**
-dontwarn com.sun.jna.**
