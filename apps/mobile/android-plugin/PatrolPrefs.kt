package com.tiebaprime.app

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import android.os.PowerManager
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat

/**
 * Android 后台保活与开机自启动偏好持久化（与 Tauri 共享同一份 SharedPreferences）。
 */
object PatrolPrefs {
    private const val PREFS_NAME = "tieba_prime_bg_patrol"
    private const val KEY_ENABLED = "enabled"
    private const val KEY_AUTO_START_ON_BOOT = "auto_start_on_boot"
    private const val KEY_DATA_DIR = "data_dir"
    private const val KEY_STATUS_SUMMARY = "status_summary"

    private fun prefs(context: Context) =
        context.applicationContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)

    fun isEnabled(context: Context): Boolean =
        prefs(context).getBoolean(KEY_ENABLED, false)

    fun setEnabled(context: Context, enabled: Boolean) {
        prefs(context).edit().putBoolean(KEY_ENABLED, enabled).apply()
    }

    fun isAutoStartOnBoot(context: Context): Boolean =
        prefs(context).getBoolean(KEY_AUTO_START_ON_BOOT, true)

    fun setAutoStartOnBoot(context: Context, enabled: Boolean) {
        prefs(context).edit().putBoolean(KEY_AUTO_START_ON_BOOT, enabled).apply()
    }

    /**
     * 固化与 Tauri Android `app.path().app_data_dir()` 一致的私有数据目录，
     * 保证无界面开机自启 / 拉活与前台 UI 打开同一份 SQLite 数据库与加密主密钥。
     */
    fun ensureDataDir(context: Context): String {
        val appCtx = context.applicationContext
        val dir = appCtx.filesDir.absolutePath
        prefs(appCtx).edit().putString(KEY_DATA_DIR, dir).apply()
        return dir
    }

    fun setDataDir(context: Context, dataDir: String) {
        val trimmed = dataDir.trim()
        if (trimmed.isEmpty()) return
        prefs(context).edit().putString(KEY_DATA_DIR, trimmed).apply()
    }

    fun getDataDir(context: Context): String {
        val saved = prefs(context).getString(KEY_DATA_DIR, null)?.trim()
        if (!saved.isNullOrEmpty()) return saved
        return ensureDataDir(context)
    }

    fun getStatusSummary(context: Context): String =
        prefs(context).getString(KEY_STATUS_SUMMARY, "")?.trim().orEmpty()

    fun setStatusSummary(context: Context, summary: String) {
        prefs(context).edit().putString(KEY_STATUS_SUMMARY, summary.trim().take(120)).apply()
    }

    fun hasPostNotificationsPermission(context: Context): Boolean {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return true
        return ContextCompat.checkSelfPermission(
            context,
            Manifest.permission.POST_NOTIFICATIONS
        ) == PackageManager.PERMISSION_GRANTED
    }

    fun isNotificationGranted(context: Context): Boolean =
        hasPostNotificationsPermission(context) &&
            NotificationManagerCompat.from(context).areNotificationsEnabled()

    fun isIgnoringBatteryOptimizations(context: Context): Boolean {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.M) return true
        val pm = context.getSystemService(Context.POWER_SERVICE) as? PowerManager ?: return true
        return pm.isIgnoringBatteryOptimizations(context.packageName)
    }

    fun buildStatusText(
        context: Context,
        serviceRunning: Boolean,
        coreReady: Boolean,
        coreFailed: Boolean,
        liveStatusLine: String = ""
    ): String {
        if (!isEnabled(context)) {
            return "后台保活已关闭，划掉应用后本地核心将随进程暂停"
        }
        if (!hasPostNotificationsPermission(context)) {
            return "未授予通知权限，请先允许通知以展示常驻服务窗口"
        }
        if (serviceRunning) {
            return when {
                coreReady -> {
                    val boot = if (isAutoStartOnBoot(context)) "已开启开机自启" else "划后台自动拉活"
                    val summary = liveStatusLine.trim()
                    if (summary.isNotEmpty()) "$summary · $boot" else "常驻服务与本地核心运行中 · $boot"
                }
                coreFailed -> "常驻服务已运行，但本地核心启动失败，请打开应用重试"
                else -> "常驻服务已启动，正在唤醒本地核心…"
            }
        }
        return "后台保活已启用，等待系统服务拉起"
    }
}
