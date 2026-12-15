# The UniFFI bindings reach the Rust library through JNA, which uses reflection.
-keep class com.sun.jna.** { *; }
-keep class * extends com.sun.jna.** { *; }
-keep class io.github.andeznp.iptvplayer.core.** { *; }
-dontwarn java.awt.**
