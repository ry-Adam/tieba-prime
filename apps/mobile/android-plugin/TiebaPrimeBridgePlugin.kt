package com.tiebaprime.app

import android.Manifest
import android.app.Activity
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.ActivityNotFoundException
import android.content.ComponentName
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import android.provider.Settings
import android.util.Base64
import android.webkit.WebView
import androidx.activity.result.ActivityResult
import androidx.appcompat.app.AppCompatActivity
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File
import java.lang.ref.WeakReference
import java.util.concurrent.atomic.AtomicInteger
import org.json.JSONObject

@InvokeArg
class OpenLoginArgs {
    var clearCookies: Boolean = false
}

@InvokeArg
class OpenExternalUrlArgs {
    var url: String = ""
}

@InvokeArg
class ShowNotificationArgs {
    var title: String = ""
    var body: String = ""
    var deep_link: String? = null
    var sound: Boolean = true
}

@InvokeArg
class SystemBarsThemeArgs {
    var theme: String = "system"
}

@InvokeArg
class SaveFileArgs {
    var filename: String = "tieba-prime-export.bin"
    var mimeType: String = "application/octet-stream"
    var dataBase64: String = ""
}

@InvokeArg
class SyncPatrolDataDirArgs {
    var dataDir: String = ""
}

@InvokeArg
class PatrolToggleArgs {
    var enabled: Boolean = false
}

@InvokeArg
class PatrolSummaryArgs {
    var summary: String = ""
}

/**
 * Tauri 2 Android 原生桥接插件
 *
 * 对应 Rust 侧 `api.register_android_plugin("com.tiebaprime.app", "TiebaPrimeBridgePlugin")`。
 */
@TauriPlugin(
    permissions = [
        Permission(strings = [Manifest.permission.POST_NOTIFICATIONS], alias = "notifications")
    ]
)
class TiebaPrimeBridgePlugin(private val activity: Activity) : Plugin(activity) {

    data class DeepLinkPayload(
        val value: String,
        val url: String? = null,
        val text: String? = null,
        val action: String = Intent.ACTION_VIEW,
        val isLegacyNotification: Boolean = false,
    )

    companion object {
        const val NOTIFICATION_CHANNEL_ID = "tieba_prime_alerts"
        const val NOTIFICATION_CHANNEL_NAME = "贴吧 Prime 提醒"
        const val EXTRA_DEEP_LINK = "tieba_prime_deep_link"
        const val EXTRA_DEEP_LINK_CONSUMED = "tieba_prime_deep_link_consumed"
        const val EVENT_DEEP_LINK = "deep-link"
        const val DOM_EVENT_UNIVERSAL_DEEP_LINK = "tieba-prime:deeplink"
        const val DOM_EVENT_LEGACY_DEEP_LINK = "tiebaprime:deep-link"
        const val MAX_DEEP_LINK_LENGTH = 4096
        private const val MAX_ACTION_VIEW_URI_LENGTH = 8192
        private const val MAX_PENDING_DEEP_LINKS = 16
        private val ALLOWED_VIEW_SCHEMES = setOf(
            "http",
            "https",
            "com.baidu.tieba",
            "tbopen",
            "tieba",
            "tiebaprime",
        )
        private val notificationSeq = AtomicInteger(1000)
        private val deepLinkLock = Any()
        private val pendingDeepLinks = ArrayDeque<String>()

        @Volatile
        private var activePluginRef: WeakReference<TiebaPrimeBridgePlugin>? = null

        private fun isDirectUri(raw: String): Boolean {
            val scheme = raw.substringBefore(':', missingDelimiterValue = "").lowercase()
            return scheme in ALLOWED_VIEW_SCHEMES && raw.contains("://") && !raw.any { it.isWhitespace() }
        }

        private fun sanitizeSharedText(raw: CharSequence?): String? {
            if (raw == null) return null
            val trimmed = raw.toString().trim()
            if (trimmed.isEmpty()) return null
            return if (trimmed.length > MAX_DEEP_LINK_LENGTH) {
                trimmed.substring(0, MAX_DEEP_LINK_LENGTH)
            } else {
                trimmed
            }
        }

        /**
         * 统一提取 4 入口（Web 域名 / 官方与自定义 Scheme / 系统分享 / 划词菜单）与通知深链。
         * - 忽略历史启动（FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY）与已消费标记 Intent，防止旋转/重建重复触发；
         * - 对分享/划词文本执行 4096 字符长度上限保护；
         * - 严格校验 ACTION_VIEW scheme 白名单，拒绝 javascript:/file:/content: 等非预期协议。
         */
        fun extractDeepLinkPayload(intent: Intent?, markConsumed: Boolean = true): DeepLinkPayload? {
            if (intent == null) return null
            if ((intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0) return null
            if (intent.getBooleanExtra(EXTRA_DEEP_LINK_CONSUMED, false)) return null

            val extraRaw = intent.getStringExtra(EXTRA_DEEP_LINK)
                ?.trim()
                ?.takeIf { it.isNotEmpty() }
            if (extraRaw != null) {
                val capped = extraRaw.take(MAX_DEEP_LINK_LENGTH)
                if (markConsumed) {
                    intent.removeExtra(EXTRA_DEEP_LINK)
                    intent.putExtra(EXTRA_DEEP_LINK_CONSUMED, true)
                }
                return DeepLinkPayload(
                    value = capped,
                    url = if (isDirectUri(capped)) capped else null,
                    text = if (isDirectUri(capped)) null else capped,
                    action = "notification",
                    isLegacyNotification = true,
                )
            }

            val action = intent.action ?: return null
            val payload = when (action) {
                Intent.ACTION_VIEW -> {
                    val uri = intent.data ?: return null
                    val scheme = uri.scheme?.lowercase().orEmpty()
                    if (scheme !in ALLOWED_VIEW_SCHEMES) return null
                    if ((scheme == "http" || scheme == "https") && uri.host.isNullOrBlank()) return null
                    val raw = uri.toString().trim()
                    if (raw.isEmpty() || raw.length > MAX_ACTION_VIEW_URI_LENGTH) return null
                    DeepLinkPayload(
                        value = raw,
                        url = raw,
                        text = null,
                        action = Intent.ACTION_VIEW,
                    )
                }

                Intent.ACTION_SEND -> {
                    val primary = sanitizeSharedText(intent.getCharSequenceExtra(Intent.EXTRA_TEXT))
                        ?: sanitizeSharedText(intent.getCharSequenceExtra(Intent.EXTRA_SUBJECT))
                        ?: return null
                    val looksLikeUrl = isDirectUri(primary)
                    DeepLinkPayload(
                        value = primary,
                        url = if (looksLikeUrl) primary else null,
                        text = if (looksLikeUrl) null else primary,
                        action = Intent.ACTION_SEND,
                    )
                }

                Intent.ACTION_PROCESS_TEXT -> {
                    val readonlyFallback = runCatching {
                        intent.extras?.get(Intent.EXTRA_PROCESS_TEXT_READONLY) as? CharSequence
                    }.getOrNull()
                    val selected = sanitizeSharedText(intent.getCharSequenceExtra(Intent.EXTRA_PROCESS_TEXT))
                        ?: sanitizeSharedText(readonlyFallback)
                        ?: return null
                    val looksLikeUrl = isDirectUri(selected)
                    DeepLinkPayload(
                        value = selected,
                        url = if (looksLikeUrl) selected else null,
                        text = if (looksLikeUrl) null else selected,
                        action = Intent.ACTION_PROCESS_TEXT,
                    )
                }

                else -> null
            } ?: return null

            if (markConsumed) {
                intent.putExtra(EXTRA_DEEP_LINK_CONSUMED, true)
            }
            return payload
        }

        /** 使用 org.json.JSONObject 严格序列化事件 detail，杜绝恶意 Intent 触发 JS 注入 */
        fun buildDeepLinkDetailJson(payload: DeepLinkPayload): JSONObject =
            JSONObject().apply {
                if (!payload.url.isNullOrBlank()) put("url", payload.url)
                if (!payload.text.isNullOrBlank()) put("text", payload.text)
                put("action", payload.action)
            }

        /** 生成热启动 CustomEvent 派发脚本（JSONObject 序列化并额外转义 U+2028/U+2029） */
        fun buildUniversalDeepLinkEventJs(payload: DeepLinkPayload): String {
            val detailJson = buildDeepLinkDetailJson(payload)
                .toString()
                .replace("\u2028", "\\u2028")
                .replace("\u2029", "\\u2029")
            return "(function(){ try { var ev = new CustomEvent('$DOM_EVENT_UNIVERSAL_DEEP_LINK', { detail: $detailJson, cancelable: true }); window.dispatchEvent(ev); return ev.defaultPrevented; } catch (_) { return false; } })()"
        }

        /** 生成既有通知点击事件派发脚本（保持 tiebaprime:deep-link 协议 100% 兼容） */
        fun buildLegacyDeepLinkEventJs(deepLink: String): String {
            val detailJson = JSONObject()
                .apply { put("deepLink", deepLink) }
                .toString()
                .replace("\u2028", "\\u2028")
                .replace("\u2029", "\\u2029")
            return "(function(){ try { var ev = new CustomEvent('$DOM_EVENT_LEGACY_DEEP_LINK', { detail: $detailJson, cancelable: true }); window.dispatchEvent(ev); return ev.defaultPrevented; } catch (_) { return false; } })()"
        }

        /** 线程安全写入待消费深链（兼顾冷启动插件未初始化阶段与多条通知排队） */
        fun enqueueDeepLink(raw: String?): String? {
            val trimmed = raw?.trim().orEmpty()
            if (trimmed.isEmpty()) return null
            synchronized(deepLinkLock) {
                if (pendingDeepLinks.lastOrNull() == trimmed) {
                    return trimmed
                }
                while (pendingDeepLinks.size >= MAX_PENDING_DEEP_LINKS) {
                    pendingDeepLinks.removeFirst()
                }
                pendingDeepLinks.addLast(trimmed)
            }
            return trimmed
        }

        /** 若前端已注册 Tauri 插件 `deep-link` 监听，则立即派发并返回 true */
        fun tryTriggerDeepLinkListener(deepLink: String): Boolean {
            val plugin = activePluginRef?.get() ?: return false
            return runCatching {
                if (!plugin.hasListener(EVENT_DEEP_LINK)) {
                    false
                } else {
                    plugin.trigger(
                        EVENT_DEEP_LINK,
                        JSObject().apply { put("deepLink", deepLink) }
                    )
                    true
                }
            }.getOrDefault(false)
        }

        /** 非破坏性查看当前待消费深链队列（FIFO） */
        fun peekPendingDeepLinks(): List<String> = synchronized(deepLinkLock) {
            pendingDeepLinks.toList()
        }

        /** 原子取走并清空全部待消费深链队列（FIFO） */
        fun takePendingDeepLinks(): List<String> = synchronized(deepLinkLock) {
            val items = pendingDeepLinks.toList()
            pendingDeepLinks.clear()
            items
        }

        /** 当 WebView 监听方确认消费指定深链后，仅移除首个匹配项 */
        fun consumePendingDeepLink(value: String): Boolean = synchronized(deepLinkLock) {
            val idx = pendingDeepLinks.indexOfFirst { it == value }
            if (idx >= 0) {
                pendingDeepLinks.removeAt(idx)
                true
            } else {
                false
            }
        }

        private fun buildPendingDeepLinkResult(items: List<String>): JSObject =
            JSObject().apply {
                put("deepLink", items.lastOrNull() ?: JSONObject.NULL)
                put("pending", JSArray().apply {
                    for (item in items) {
                        put(item)
                    }
                })
            }
    }

    init {
        activePluginRef = WeakReference(this)
    }

    override fun load(webView: WebView) {
        super.load(webView)
        activePluginRef = WeakReference(this)
    }

    override fun onDestroy(activity: AppCompatActivity) {
        if (activePluginRef?.get() === this) {
            activePluginRef = null
        }
        super.onDestroy(activity)
    }

    /** 取走并清空待消费深链（前端启动就绪后调用） */
    @Command
    fun takePendingDeepLink(invoke: Invoke) {
        invoke.resolve(buildPendingDeepLinkResult(takePendingDeepLinks()))
    }

    /** 查看待消费深链但不清空队列 */
    @Command
    fun getPendingDeepLink(invoke: Invoke) {
        invoke.resolve(buildPendingDeepLinkResult(peekPendingDeepLinks()))
    }

    @Command
    fun openTiebaLogin(invoke: Invoke) {
        val args = invoke.parseArgs(OpenLoginArgs::class.java)
        val intent = Intent(activity, TiebaLoginActivity::class.java).apply {
            putExtra(TiebaLoginActivity.EXTRA_CLEAR_COOKIES, args.clearCookies)
        }
        startActivityForResult(invoke, intent, "onTiebaLoginResult")
    }

    @ActivityCallback
    fun onTiebaLoginResult(invoke: Invoke, result: ActivityResult) {
        if (result.resultCode != Activity.RESULT_OK) {
            invoke.reject("已取消登录")
            return
        }
        val data = result.data
        val bduss = data?.getStringExtra(TiebaLoginActivity.EXTRA_BDUSS).orEmpty()
        val stoken = data?.getStringExtra(TiebaLoginActivity.EXTRA_STOKEN).orEmpty()
        val hasStoken = data?.getBooleanExtra(TiebaLoginActivity.EXTRA_HAS_STOKEN, false) ?: false

        if (bduss.isBlank()) {
            invoke.reject("未能读取登录状态，请重试")
            return
        }

        val ret = JSObject().apply {
            put("bduss", bduss)
            put("stoken", if (stoken.isBlank()) null else stoken)
            put("has_stoken", hasStoken)
        }
        invoke.resolve(ret)
    }

    @Command
    fun openExternalUrl(invoke: Invoke) {
        val args = invoke.parseArgs(OpenExternalUrlArgs::class.java)
        val raw = args.url.trim()
        val uri = runCatching { Uri.parse(raw) }.getOrNull()
        val scheme = uri?.scheme?.lowercase()
        if (
            uri == null ||
            (scheme != "https" && scheme != "http") ||
            uri.host.isNullOrBlank() ||
            !uri.userInfo.isNullOrEmpty()
        ) {
            invoke.reject("仅支持打开不含认证信息的 http 或 https 网页链接")
            return
        }
        runCatching {
            val intent = Intent(Intent.ACTION_VIEW, uri).apply {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
            activity.startActivity(intent)
        }.onSuccess {
            invoke.resolve(JSObject().apply { put("ok", true) })
        }.onFailure { err ->
            invoke.reject("无法打开外部链接：${err.message ?: "未知错误"}")
        }
    }

    @Command
    fun showNotification(invoke: Invoke) {
        val args = invoke.parseArgs(ShowNotificationArgs::class.java)
        if (args.title.isBlank() && args.body.isBlank()) {
            invoke.reject("通知标题与内容不能同时为空")
            return
        }

        ensureNotificationChannel(activity)

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            val granted = ContextCompat.checkSelfPermission(
                activity,
                Manifest.permission.POST_NOTIFICATIONS
            ) == PackageManager.PERMISSION_GRANTED
            if (!granted) {
                invoke.reject("尚未授予系统通知权限，请在系统设置中开启")
                return
            }
        }

        val launchIntent = activity.packageManager.getLaunchIntentForPackage(activity.packageName)
            ?.apply {
                flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
                if (!args.deep_link.isNullOrBlank()) {
                    putExtra(EXTRA_DEEP_LINK, args.deep_link)
                }
            }

        val notifyId = notificationSeq.incrementAndGet()
        val pendingIntent = launchIntent?.let {
            PendingIntent.getActivity(
                activity,
                notifyId,
                it,
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
            )
        }

        val builder = NotificationCompat.Builder(activity, NOTIFICATION_CHANNEL_ID)
            .setSmallIcon(activity.applicationInfo.icon)
            .setContentTitle(args.title.ifBlank { "贴吧 Prime" })
            .setContentText(args.body)
            .setStyle(NotificationCompat.BigTextStyle().bigText(args.body))
            .setAutoCancel(true)
            .setPriority(NotificationCompat.PRIORITY_DEFAULT)
            .setSilent(!args.sound)
            .setDefaults(if (args.sound) NotificationCompat.DEFAULT_ALL else NotificationCompat.DEFAULT_LIGHTS)

        if (pendingIntent != null) {
            builder.setContentIntent(pendingIntent)
        }

        runCatching {
            NotificationManagerCompat.from(activity).notify(notifyId, builder.build())
        }.onSuccess {
            invoke.resolve(JSObject().apply {
                put("ok", true)
                put("id", notifyId)
            })
        }.onFailure { err ->
            invoke.reject("发送系统通知失败：${err.message ?: "权限不足"}")
        }
    }

    private fun ensureNotificationChannel(context: Context) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        val manager = context.getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager
            ?: return
        if (manager.getNotificationChannel(NOTIFICATION_CHANNEL_ID) != null) return
        val channel = NotificationChannel(
            NOTIFICATION_CHANNEL_ID,
            NOTIFICATION_CHANNEL_NAME,
            NotificationManager.IMPORTANCE_DEFAULT
        ).apply {
            description = "贴吧巡检待审、循环封禁与吧务告警提醒"
        }
        manager.createNotificationChannel(channel)
    }

    @Command
    fun setSystemBarsTheme(invoke: Invoke) {
        val args = invoke.parseArgs(SystemBarsThemeArgs::class.java)
        (activity as? MainActivity)?.setAppThemeMode(args.theme)
        invoke.resolve(JSObject())
    }

    @Command
    fun syncPatrolDataDir(invoke: Invoke) {
        val args = invoke.parseArgs(SyncPatrolDataDirArgs::class.java)
        if (args.dataDir.isNotBlank()) {
            PatrolPrefs.setDataDir(activity, args.dataDir)
        } else {
            PatrolPrefs.ensureDataDir(activity)
        }
        invoke.resolve(JSObject().apply {
            put("ok", true)
            put("dataDir", PatrolPrefs.getDataDir(activity))
        })
    }

    private fun buildPatrolStatus(): JSObject {
        val enabled = PatrolPrefs.isEnabled(activity)
        val autoStartOnBoot = PatrolPrefs.isAutoStartOnBoot(activity)
        val serviceRunning = PatrolForegroundService.isRunning
        val notificationGranted = PatrolPrefs.isNotificationGranted(activity)
        val ignoringBatteryOptimizations = PatrolPrefs.isIgnoringBatteryOptimizations(activity)
        val statusText = PatrolPrefs.buildStatusText(
            activity,
            serviceRunning = serviceRunning,
            coreReady = PatrolForegroundService.isCoreReady,
            coreFailed = PatrolForegroundService.isCoreFailed,
            liveStatusLine = PatrolForegroundService.lastNativeStatusLine
        )
        return JSObject().apply {
            put("supported", true)
            put("enabled", enabled)
            put("autoStartOnBoot", autoStartOnBoot)
            put("serviceRunning", serviceRunning)
            put("notificationGranted", notificationGranted)
            put("ignoringBatteryOptimizations", ignoringBatteryOptimizations)
            put("statusText", statusText)
        }
    }

    private fun enablePatrolService(invoke: Invoke) {
        PatrolPrefs.ensureDataDir(activity)
        PatrolPrefs.setEnabled(activity, true)
        PatrolWatchdogJobService.schedule(activity)
        PatrolReviveReceiver.scheduleHeartbeat(activity)
        val started = PatrolForegroundService.start(activity, PatrolForegroundService.ACTION_START)
        if (!started) {
            PatrolPrefs.setEnabled(activity, false)
            PatrolReviveReceiver.cancelAll(activity)
            PatrolWatchdogJobService.cancel(activity)
            PatrolTileService.requestRefresh(activity)
            invoke.reject("无法启动前台保活服务，请在系统设置中检查后台运行与通知权限")
            return
        }
        PatrolTileService.requestRefresh(activity)
        invoke.resolve(buildPatrolStatus())
    }

    @Command
    fun getBackgroundPatrolStatus(invoke: Invoke) {
        invoke.resolve(buildPatrolStatus())
    }

    @Command
    fun setBackgroundPatrolEnabled(invoke: Invoke) {
        val args = invoke.parseArgs(PatrolToggleArgs::class.java)
        if (!args.enabled) {
            PatrolForegroundService.stop(activity)
            invoke.resolve(buildPatrolStatus())
            return
        }
        if (
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            !PatrolPrefs.hasPostNotificationsPermission(activity)
        ) {
            requestPermissionForAlias("notifications", invoke, "onNotificationPermissionResult")
            return
        }
        enablePatrolService(invoke)
    }

    @PermissionCallback
    fun onNotificationPermissionResult(invoke: Invoke) {
        if (!PatrolPrefs.hasPostNotificationsPermission(activity)) {
            PatrolPrefs.setEnabled(activity, false)
            invoke.resolve(buildPatrolStatus())
            return
        }
        enablePatrolService(invoke)
    }

    @Command
    fun setBackgroundAutoStart(invoke: Invoke) {
        val args = invoke.parseArgs(PatrolToggleArgs::class.java)
        PatrolPrefs.setAutoStartOnBoot(activity, args.enabled)
        PatrolForegroundService.updateNotificationIfRunning(activity)
        invoke.resolve(buildPatrolStatus())
    }

    @Command
    fun setBackgroundPatrolSummary(invoke: Invoke) {
        val args = invoke.parseArgs(PatrolSummaryArgs::class.java)
        PatrolPrefs.setStatusSummary(activity, args.summary)
        PatrolForegroundService.refreshStatusNowAsync(activity)
        invoke.resolve(JSObject().apply { put("ok", true) })
    }

    @Command
    fun requestBatteryOptimizationExemption(invoke: Invoke) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.M || PatrolPrefs.isIgnoringBatteryOptimizations(activity)) {
            invoke.resolve(JSObject().apply { put("ok", true) })
            return
        }
        val pkgUri = Uri.parse("package:${activity.packageName}")
        val requestIntent = Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, pkgUri)
        val fallbackListIntent = Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS)
        val fallbackDetailsIntent = Intent(
            Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
            Uri.fromParts("package", activity.packageName, null)
        )
        val opened = listOf(requestIntent, fallbackListIntent, fallbackDetailsIntent).any { intent ->
            runCatching {
                activity.startActivity(intent)
                true
            }.getOrDefault(false)
        }
        if (opened) {
            invoke.resolve(JSObject().apply { put("ok", true) })
        } else {
            invoke.reject("无法打开电池优化设置，请在系统设置中手动放行")
        }
    }

    @Command
    fun openAppNotificationSettings(invoke: Invoke) {
        val primary = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).apply {
                putExtra(Settings.EXTRA_APP_PACKAGE, activity.packageName)
            }
        } else {
            Intent(
                Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                Uri.fromParts("package", activity.packageName, null)
            )
        }
        val fallback = Intent(
            Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
            Uri.fromParts("package", activity.packageName, null)
        )
        val opened = listOf(primary, fallback).any { intent ->
            runCatching {
                activity.startActivity(intent)
                true
            }.getOrDefault(false)
        }
        if (opened) {
            invoke.resolve(JSObject().apply { put("ok", true) })
        } else {
            invoke.reject("无法打开系统通知设置")
        }
    }

    @Command
    fun openAutoStartSettings(invoke: Invoke) {
        val oemHint = "${Build.MANUFACTURER} ${Build.BRAND}".lowercase()
        val candidates = listOf(
            // 小米 / Redmi / HyperOS
            Pair(listOf("xiaomi", "redmi", "poco"), ComponentName("com.miui.securitycenter", "com.miui.permcenter.autostart.AutoStartManagementActivity")),
            // 华为 / 荣耀
            Pair(listOf("huawei"), ComponentName("com.huawei.systemmanager", "com.huawei.systemmanager.startupmgr.ui.StartupNormalAppListActivity")),
            Pair(listOf("huawei"), ComponentName("com.huawei.systemmanager", "com.huawei.systemmanager.optimize.process.ProtectActivity")),
            Pair(listOf("huawei"), ComponentName("com.huawei.systemmanager", "com.huawei.systemmanager.appcontrol.activity.StartupAppControlActivity")),
            Pair(listOf("honor"), ComponentName("com.hihonor.systemmanager", "com.hihonor.systemmanager.startupmgr.ui.StartupNormalAppListActivity")),
            Pair(listOf("honor"), ComponentName("com.hihonor.systemmanager", "com.hihonor.systemmanager.optimize.process.ProtectActivity")),
            // OPPO / 一加 / 真我（ColorOS）
            Pair(listOf("oppo", "oneplus", "realme"), ComponentName("com.coloros.safecenter", "com.coloros.safecenter.permission.startup.StartupAppListActivity")),
            Pair(listOf("oppo", "oneplus", "realme"), ComponentName("com.coloros.safecenter", "com.coloros.safecenter.startupapp.StartupAppListActivity")),
            Pair(listOf("oppo", "oneplus", "realme"), ComponentName("com.oplus.safecenter", "com.oplus.safecenter.permission.startup.StartupAppListActivity")),
            Pair(listOf("oppo", "oneplus", "realme"), ComponentName("com.oplus.safecenter", "com.oplus.safecenter.startupapp.StartupAppListActivity")),
            Pair(listOf("oppo", "oneplus", "realme"), ComponentName("com.oppo.safe", "com.oppo.safe.permission.startup.StartupAppListActivity")),
            Pair(listOf("oppo", "oneplus", "realme"), ComponentName("com.coloros.oppoguardelf", "com.coloros.powermanager.fuelgaue.PowerUsageModelActivity")),
            // vivo / iQOO（OriginOS / FuntouchOS）
            Pair(listOf("vivo", "iqoo"), ComponentName("com.iqoo.secure", "com.iqoo.secure.ui.phoneoptimize.AddWhiteListActivity")),
            Pair(listOf("vivo", "iqoo"), ComponentName("com.iqoo.secure", "com.iqoo.secure.ui.phoneoptimize.BgStartUpManager")),
            Pair(listOf("vivo", "iqoo"), ComponentName("com.vivo.permissionmanager", "com.vivo.permissionmanager.activity.BgStartUpManagerActivity")),
            // 魅族 / 三星
            Pair(listOf("meizu"), ComponentName("com.meizu.safe", "com.meizu.safe.permission.SmartBGActivity")),
            Pair(listOf("meizu"), ComponentName("com.meizu.safe", "com.meizu.safe.powerui.PowerAppPermissionActivity")),
            Pair(listOf("samsung"), ComponentName("com.samsung.android.lool", "com.samsung.android.sm.ui.battery.BatteryActivity")),
            Pair(listOf("samsung"), ComponentName("com.samsung.android.lool", "com.samsung.android.sm.battery.ui.BatteryActivity")),
            Pair(listOf("samsung"), ComponentName("com.samsung.android.sm", "com.samsung.android.sm.ui.battery.BatteryActivity"))
        )

        val prioritized = candidates.sortedByDescending { (brands, _) ->
            if (brands.any { oemHint.contains(it) }) 1 else 0
        }

        val pm = activity.packageManager
        for ((_, component) in prioritized) {
            val intent = Intent().apply {
                this.component = component
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
            val resolved = runCatching {
                pm.resolveActivity(intent, PackageManager.MATCH_DEFAULT_ONLY)
            }.getOrNull() ?: continue
            if (resolved.activityInfo == null) continue
            val launched = runCatching {
                activity.startActivity(intent)
                true
            }.getOrDefault(false)
            if (launched) {
                invoke.resolve(JSObject().apply {
                    put("opened", true)
                    put("target", "oem_autostart")
                })
                return
            }
        }

        val fallback = Intent(
            Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
            Uri.fromParts("package", activity.packageName, null)
        ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        runCatching {
            activity.startActivity(fallback)
        }.onSuccess {
            invoke.resolve(JSObject().apply {
                put("opened", true)
                put("target", "app_details")
            })
        }.onFailure { err ->
            invoke.reject("无法打开自启动管理或应用详情页：${err.message ?: "未知错误"}")
        }
    }

    @Command
    fun openAppDetailsSettings(invoke: Invoke) {
        val intent = Intent(
            Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
            Uri.fromParts("package", activity.packageName, null)
        )
        runCatching {
            activity.startActivity(intent)
        }.onSuccess {
            invoke.resolve(JSObject().apply { put("ok", true) })
        }.onFailure { err ->
            invoke.reject("无法打开应用详情页：${err.message ?: "未知错误"}")
        }
    }

    /** 打开 Android 12+「默认打开 → 支持的链接」设置页，旧版本或异常 ROM 自动回退至应用详情页 */
    @Command
    fun openAppLinksSettings(invoke: Invoke) {
        val pkgUri = Uri.parse("package:${activity.packageName}")
        val candidates = buildList {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                add(
                    Intent(Settings.ACTION_APP_OPEN_BY_DEFAULT_SETTINGS, pkgUri).apply {
                        addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                    }
                )
            }
            add(
                Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, pkgUri).apply {
                    addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                }
            )
        }
        var lastError: Throwable? = null
        for (intent in candidates) {
            try {
                activity.startActivity(intent)
                invoke.resolve(JSObject().apply { put("ok", true) })
                return
            } catch (err: ActivityNotFoundException) {
                lastError = err
            } catch (err: Throwable) {
                lastError = err
            }
        }
        invoke.reject("无法打开默认打开链接设置：${lastError?.message ?: "系统不支持"}")
    }

    /**
     * 通过系统 MediaStore（Android 10+）或 FileProvider 分享（Android 7–9）保存图片/导出文件。
     * 解决 Android WebView 中 `<a href="blob:..." download>` 静默失效的问题。
     */
    @Command
    fun saveFile(invoke: Invoke) {
        val args = invoke.parseArgs(SaveFileArgs::class.java)
        val rawB64 = args.dataBase64.trim()
        if (rawB64.isEmpty()) {
            invoke.reject("待保存的文件内容为空")
            return
        }
        // 32 MB 原始字节 ≈ 43 MB Base64，防止异常大文件撑爆内存
        if (rawB64.length > 45_000_000) {
            invoke.reject("导出文件过大（超过 32 MB 限制）")
            return
        }

        val mime = args.mimeType.trim().ifEmpty { "application/octet-stream" }
        val safeName = sanitizeExportFilename(args.filename, mime)
        val appCtx = activity.applicationContext

        Thread({
            runCatching {
                val bytes = Base64.decode(rawB64, Base64.DEFAULT)
                if (bytes.isEmpty()) {
                    throw IllegalArgumentException("文件内容为空")
                }
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                    val isImage = mime.startsWith("image/", ignoreCase = true)
                    val collection = if (isImage) {
                        MediaStore.Images.Media.EXTERNAL_CONTENT_URI
                    } else {
                        MediaStore.Downloads.EXTERNAL_CONTENT_URI
                    }
                    val relDir = if (isImage) {
                        "${Environment.DIRECTORY_PICTURES}/TiebaPrime"
                    } else {
                        "${Environment.DIRECTORY_DOWNLOADS}/TiebaPrime"
                    }
                    val values = ContentValues().apply {
                        put(MediaStore.MediaColumns.DISPLAY_NAME, safeName)
                        put(MediaStore.MediaColumns.MIME_TYPE, mime)
                        put(MediaStore.MediaColumns.RELATIVE_PATH, relDir)
                        put(MediaStore.MediaColumns.IS_PENDING, 1)
                    }
                    val resolver = appCtx.contentResolver
                    val uri = resolver.insert(collection, values)
                        ?: throw IllegalStateException("系统媒体库拒绝创建文件")
                    try {
                        resolver.openOutputStream(uri)?.use { out ->
                            out.write(bytes)
                            out.flush()
                        } ?: throw IllegalStateException("无法写入目标文件流")
                        val done = ContentValues().apply {
                            put(MediaStore.MediaColumns.IS_PENDING, 0)
                        }
                        resolver.update(uri, done, null, null)
                    } catch (e: Throwable) {
                        runCatching { resolver.delete(uri, null, null) }
                        throw e
                    }
                    if (isImage) "相册（Pictures/TiebaPrime）" else "下载目录（Download/TiebaPrime）"
                } else {
                    val exportDir = File(appCtx.cacheDir, "exports").apply { mkdirs() }
                    val outFile = File(exportDir, safeName)
                    outFile.writeBytes(bytes)
                    val contentUri = FileProvider.getUriForFile(
                        appCtx,
                        "${appCtx.packageName}.fileprovider",
                        outFile
                    )
                    val shareIntent = Intent(Intent.ACTION_SEND).apply {
                        type = mime
                        putExtra(Intent.EXTRA_STREAM, contentUri)
                        putExtra(Intent.EXTRA_SUBJECT, safeName)
                        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                    }
                    val chooser = Intent.createChooser(shareIntent, "保存或分享 $safeName").apply {
                        addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                    }
                    activity.runOnUiThread {
                        activity.startActivity(chooser)
                    }
                    "系统分享/保存菜单"
                }
            }.onSuccess { location ->
                invoke.resolve(JSObject().apply {
                    put("ok", true)
                    put("location", location)
                    put("filename", safeName)
                })
            }.onFailure { err ->
                invoke.reject("保存文件失败：${err.message ?: "未知错误"}")
            }
        }, "tieba-save-file").apply {
            isDaemon = true
            start()
        }
    }

    private fun sanitizeExportFilename(raw: String, mime: String): String {
        val cleaned = raw
            .trim()
            .replace(Regex("[/\\\\:*?\"<>|\\u0000-\\u001F]"), "_")
            .trimStart('.')
            .take(120)
        if (cleaned.isNotEmpty()) return cleaned
        val ext = when {
            mime.equals("image/png", ignoreCase = true) -> "png"
            mime.equals("image/jpeg", ignoreCase = true) -> "jpg"
            mime.equals("image/webp", ignoreCase = true) -> "webp"
            mime.equals("image/gif", ignoreCase = true) -> "gif"
            mime.equals("application/json", ignoreCase = true) -> "json"
            mime.equals("application/zip", ignoreCase = true) -> "zip"
            mime.equals("text/csv", ignoreCase = true) -> "csv"
            mime.equals("text/markdown", ignoreCase = true) -> "md"
            mime.startsWith("text/", ignoreCase = true) -> "txt"
            else -> "bin"
        }
        return "tieba-prime-${System.currentTimeMillis()}.$ext"
    }
}
