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

# 贴吧 Prime Tauri 2 插件与深链入口保护，防止 Release R8 将桥接方法、常量或回调裁空
-keepattributes *Annotation*,Signature,InnerClasses,EnclosingMethod

-keep class com.tiebaprime.app.TiebaPrimeBridgePlugin {
    public <init>(...);
    @app.tauri.annotation.Command public <methods>;
    @app.tauri.annotation.ActivityCallback public <methods>;
    @app.tauri.annotation.PermissionCallback public <methods>;
    public void load(android.webkit.WebView);
    public void onDestroy(androidx.appcompat.app.AppCompatActivity);
}

-keep class com.tiebaprime.app.TiebaPrimeBridgePlugin$Companion {
    public static final java.lang.String NOTIFICATION_CHANNEL_ID;
    public static final java.lang.String NOTIFICATION_CHANNEL_NAME;
    public static final java.lang.String EXTRA_DEEP_LINK;
    public static final java.lang.String EXTRA_DEEP_LINK_CONSUMED;
    public static final java.lang.String EVENT_DEEP_LINK;
    public static final java.lang.String DOM_EVENT_UNIVERSAL_DEEP_LINK;
    public static final java.lang.String DOM_EVENT_LEGACY_DEEP_LINK;
    public static final int MAX_DEEP_LINK_LENGTH;
    public <methods>;
}

-keep class com.tiebaprime.app.TiebaPrimeBridgePlugin$DeepLinkPayload {
    *;
}

-keepclassmembers class com.tiebaprime.app.TiebaPrimeBridgePlugin {
    public static final java.lang.String NOTIFICATION_CHANNEL_ID;
    public static final java.lang.String NOTIFICATION_CHANNEL_NAME;
    public static final java.lang.String EXTRA_DEEP_LINK;
    public static final java.lang.String EVENT_DEEP_LINK;
    public static <methods>;
}

-keep @app.tauri.annotation.InvokeArg class com.tiebaprime.app.** {
    *;
}

-keep class com.tiebaprime.app.MainActivity {
    public <init>(...);
    protected void onCreate(android.os.Bundle);
    protected void onNewIntent(android.content.Intent);
    public void onWebViewCreate(android.webkit.WebView);
    public void setAppThemeMode(java.lang.String);
}

-keep class com.tiebaprime.app.PatrolForegroundService {
    public <init>(...);
    native <methods>;
    *;
}

-keep class com.tiebaprime.app.TiebaLoginActivity {
    public <init>(...);
    public static final java.lang.String EXTRA_CLEAR_COOKIES;
    public static final java.lang.String EXTRA_BDUSS;
    public static final java.lang.String EXTRA_STOKEN;
    public static final java.lang.String EXTRA_HAS_STOKEN;
}

-keep class com.tiebaprime.app.PatrolBootReceiver {
    public <init>(...);
}

-keep class com.tiebaprime.app.PatrolReviveReceiver {
    public <init>(...);
}

-keep class com.tiebaprime.app.PatrolTileService {
    public <init>(...);
}

-keep class com.tiebaprime.app.PatrolForegroundService$Companion {
    *;
}

-keep class com.tiebaprime.app.PatrolWatchdogJobService {
    public <init>(...);
}