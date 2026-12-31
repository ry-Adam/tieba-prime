package com.tiebaprime.app

import android.app.ForegroundServiceStartNotAllowedException
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledExecutorService
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

/**
 * 对标 Bettbox / FlClash 的静音防误划常驻前台保活服务：
 * - `foregroundServiceType="specialUse"` 避免 Android 15 `dataSync` 6 小时超时限制
 * - 完整标准系统服务通知属性 + `setDeleteIntent` 防误划自动挂回
 * - `ACTION_STOP` / `ACTION_REFRESH` 经 `PatrolReviveReceiver` 广播安全分发，避免后台 FGS 竞态崩溃
 * - 通过 JNI `nativeGetStatusLine()` 零 HTTP 开销读取 Rust 实况摘要；亮屏每 60s 刷新，息屏立即停刷省电
 * - 联动 `PatrolWatchdogJobService`（`setPersisted=true`）+ `AlarmManager` + `PatrolTileService`
 */
class PatrolForegroundService : Service() {

    companion object {
        private const val TAG = "TiebaPatrolService"
        const val CHANNEL_ID = "tieba_prime_bg_patrol"
        const val CHANNEL_NAME = "后台巡检保活"
        const val NOTIFICATION_ID = 101

        const val ACTION_START = "com.tiebaprime.app.action.PATROL_START"
        const val ACTION_REVIVE = "com.tiebaprime.app.action.PATROL_REVIVE"
        const val ACTION_HEARTBEAT = "com.tiebaprime.app.action.PATROL_HEARTBEAT"
        const val ACTION_REFRESH = "com.tiebaprime.app.action.PATROL_REFRESH"
        const val ACTION_STOP = "com.tiebaprime.app.action.PATROL_STOP"

        private const val REQ_OPEN_APP = 3001
        private const val REQ_REFRESH_STATUS = 3002
        private const val REQ_STOP_SERVICE = 3003
        private const val REQ_NOTIFICATION_DISMISSED = 3004

        private const val STATUS_REFRESH_INTERVAL_MS = 60_000L

        @Volatile
        var isRunning: Boolean = false
            private set

        @Volatile
        var isCoreReady: Boolean = false
            private set

        @Volatile
        var isCoreFailed: Boolean = false
            private set

        @Volatile
        var lastNativeStatusLine: String = ""
            private set

        @Volatile
        private var stoppingExplicitlyGlobal: Boolean = false

        @Volatile
        private var nativeLibraryLoaded: Boolean = false

        private val nativeLibLock = Any()
        private val coreLock = Any()
        private val coreInitializing = AtomicBoolean(false)

        @JvmStatic
        private external fun nativeEnsureEmbeddedCore(dataDir: String): Boolean

        @JvmStatic
        private external fun nativeGetStatusLine(): String

        fun isStoppingExplicitly(): Boolean = stoppingExplicitlyGlobal

        private fun ensureNativeLibraryLoaded(): Boolean {
            if (nativeLibraryLoaded) return true
            synchronized(nativeLibLock) {
                if (nativeLibraryLoaded) return true
                return try {
                    System.loadLibrary("tieba_prime_mobile_lib")
                    nativeLibraryLoaded = true
                    true
                } catch (err: UnsatisfiedLinkError) {
                    Log.e(TAG, "加载 tieba_prime_mobile_lib 失败: ${err.message}", err)
                    false
                } catch (err: Throwable) {
                    Log.e(TAG, "加载 tieba_prime_mobile_lib 异常: ${err.message}", err)
                    false
                }
            }
        }

        /**
         * 同步确保内嵌 Rust 核心已启动并刷出首条实时状态摘要。
         * 供 `PatrolForegroundService` 与 `PatrolWatchdogJobService` 安全复用。
         */
        fun ensureCoreLoadedSync(context: Context): Boolean {
            val appCtx = context.applicationContext
            val dataDir = PatrolPrefs.getDataDir(appCtx)
            synchronized(coreLock) {
                if (!ensureNativeLibraryLoaded()) {
                    isCoreFailed = true
                    PatrolTileService.requestRefresh(appCtx)
                    return false
                }
                return try {
                    val ok = nativeEnsureEmbeddedCore(dataDir)
                    isCoreReady = ok
                    isCoreFailed = !ok
                    if (ok) {
                        refreshNativeStatusLineSync()
                    } else {
                        Log.w(TAG, "nativeEnsureEmbeddedCore 返回 false (dataDir=$dataDir)")
                    }
                    PatrolTileService.requestRefresh(appCtx)
                    ok
                } catch (err: UnsatisfiedLinkError) {
                    isCoreFailed = true
                    Log.e(TAG, "调用 nativeEnsureEmbeddedCore 链接失败: ${err.message}", err)
                    false
                } catch (err: Throwable) {
                    isCoreFailed = true
                    Log.e(TAG, "后台服务初始化内嵌核心异常: ${err.message}", err)
                    false
                }
            }
        }

        fun refreshNativeStatusLineSync(): String {
            if (!isCoreReady || !nativeLibraryLoaded) return lastNativeStatusLine
            val line = runCatching { nativeGetStatusLine().trim() }.getOrElse { err ->
                Log.w(TAG, "读取 Rust 实时状态摘要失败: ${err.message}")
                ""
            }
            if (line.isNotEmpty()) {
                lastNativeStatusLine = line.take(160)
            }
            return lastNativeStatusLine
        }

        fun refreshStatusNowSync(context: Context) {
            val appCtx = context.applicationContext
            if (isCoreReady) {
                refreshNativeStatusLineSync()
            }
            updateNotificationIfRunning(appCtx)
        }

        fun refreshStatusNowAsync(context: Context) {
            val appCtx = context.applicationContext
            Thread({
                refreshStatusNowSync(appCtx)
            }, "tieba-patrol-status-once").apply {
                isDaemon = true
                start()
            }
        }

        fun start(context: Context, action: String = ACTION_START): Boolean {
            val appCtx = context.applicationContext
            stoppingExplicitlyGlobal = false
            val intent = Intent(appCtx, PatrolForegroundService::class.java).apply {
                this.action = action
            }
            return try {
                ContextCompat.startForegroundService(appCtx, intent)
                true
            } catch (err: Exception) {
                if (
                    Build.VERSION.SDK_INT >= Build.VERSION_CODES.S &&
                    err is ForegroundServiceStartNotAllowedException
                ) {
                    Log.w(TAG, "系统限制后台启动前台服务: ${err.message}")
                } else {
                    Log.w(TAG, "启动前台保活服务失败 ($action): ${err.message}")
                }
                false
            }
        }

        fun stop(context: Context) {
            val appCtx = context.applicationContext
            stoppingExplicitlyGlobal = true
            isRunning = false
            PatrolPrefs.setEnabled(appCtx, false)
            PatrolReviveReceiver.cancelAll(appCtx)
            PatrolWatchdogJobService.cancel(appCtx)
            val manager = appCtx.getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager
            runCatching { manager?.cancel(NOTIFICATION_ID) }
            runCatching { appCtx.stopService(Intent(appCtx, PatrolForegroundService::class.java)) }
            PatrolTileService.requestRefresh(appCtx)
        }

        fun ensureChannel(context: Context) {
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
            val manager = context.getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager
                ?: return
            if (manager.getNotificationChannel(CHANNEL_ID) != null) return
            val channel = NotificationChannel(
                CHANNEL_ID,
                CHANNEL_NAME,
                NotificationManager.IMPORTANCE_LOW
            ).apply {
                description = "保持贴吧 Prime 本地核心在后台低打扰常驻运行"
                setShowBadge(false)
                enableVibration(false)
                setSound(null, null)
            }
            manager.createNotificationChannel(channel)
        }

        fun updateNotificationIfRunning(context: Context) {
            if (!isRunning || stoppingExplicitlyGlobal || !PatrolPrefs.isEnabled(context)) return
            repostNotification(context)
        }

        fun repostNotificationIfEnabled(context: Context) {
            if (stoppingExplicitlyGlobal || !PatrolPrefs.isEnabled(context)) return
            if (!PatrolPrefs.hasPostNotificationsPermission(context)) return
            repostNotification(context)
        }

        private fun repostNotification(context: Context) {
            val appCtx = context.applicationContext
            ensureChannel(appCtx)
            val manager = appCtx.getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager
                ?: return
            runCatching {
                manager.notify(NOTIFICATION_ID, buildNotification(appCtx))
            }.onFailure { err ->
                Log.w(TAG, "刷新常驻通知失败: ${err.message}")
            }
        }

        private fun buildReceiverPendingIntent(
            context: Context,
            requestCode: Int,
            action: String
        ): PendingIntent {
            val intent = Intent(context, PatrolReviveReceiver::class.java).apply {
                this.action = action
            }
            return PendingIntent.getBroadcast(
                context,
                requestCode,
                intent,
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
            )
        }

        private fun buildNotification(context: Context): Notification {
            val launchIntent = (context.packageManager.getLaunchIntentForPackage(context.packageName)
                ?: Intent(context, MainActivity::class.java)).apply {
                flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
            }
            val openPendingIntent = PendingIntent.getActivity(
                context,
                REQ_OPEN_APP,
                launchIntent,
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
            )
            val refreshPendingIntent = buildReceiverPendingIntent(
                context,
                REQ_REFRESH_STATUS,
                PatrolReviveReceiver.ACTION_REFRESH_STATUS
            )
            val stopPendingIntent = buildReceiverPendingIntent(
                context,
                REQ_STOP_SERVICE,
                PatrolReviveReceiver.ACTION_STOP_SERVICE
            )
            val deletePendingIntent = buildReceiverPendingIntent(
                context,
                REQ_NOTIFICATION_DISMISSED,
                PatrolReviveReceiver.ACTION_NOTIFICATION_DISMISSED
            )

            val nativeLine = lastNativeStatusLine.trim()
            val fallbackSummary = PatrolPrefs.getStatusSummary(context)
            val bootHint = if (PatrolPrefs.isAutoStartOnBoot(context)) {
                "开机自启已开启"
            } else {
                "划后台自动拉活"
            }
            val contentTitle = when {
                isCoreFailed -> "贴吧 Prime · 本地引擎异常"
                isCoreReady -> "贴吧 Prime · 后台巡检运行中"
                else -> "贴吧 Prime · 本地引擎启动中"
            }
            val contentText = when {
                isCoreFailed -> "本地引擎启动失败，请打开应用重试"
                nativeLine.isNotEmpty() && isCoreReady -> nativeLine
                fallbackSummary.isNotEmpty() && isCoreReady -> "$fallbackSummary · 本地引擎就绪"
                isCoreReady -> "后台保活就绪 · 本地引擎已就绪"
                else -> "本地引擎启动中…"
            }

            return NotificationCompat.Builder(context, CHANNEL_ID)
                .setSmallIcon(context.applicationInfo.icon)
                .setContentTitle(contentTitle)
                .setContentText(contentText)
                .setSubText(bootHint)
                .setStyle(NotificationCompat.BigTextStyle().bigText(contentText))
                .setOngoing(true)
                .setAutoCancel(false)
                .setOnlyAlertOnce(true)
                .setShowWhen(false)
                .setSilent(true)
                .setCategory(NotificationCompat.CATEGORY_SERVICE)
                .setPriority(NotificationCompat.PRIORITY_LOW)
                .setVisibility(NotificationCompat.VISIBILITY_PUBLIC)
                .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
                .setDeleteIntent(deletePendingIntent)
                .setContentIntent(openPendingIntent)
                .addAction(0, "打开", openPendingIntent)
                .addAction(0, "刷新状态", refreshPendingIntent)
                .addAction(0, "停止保活", stopPendingIntent)
                .build()
        }
    }

    @Volatile
    private var stoppingExplicitly: Boolean = false

    @Volatile
    private var screenInteractive: Boolean = true

    @Volatile
    private var screenReceiverRegistered: Boolean = false

    private val scheduleLock = Any()
    private var statusRefreshFuture: ScheduledFuture<*>? = null
    private val statusExecutor: ScheduledExecutorService =
        Executors.newSingleThreadScheduledExecutor { runnable ->
            Thread(runnable, "tieba-patrol-status").apply { isDaemon = true }
        }

    private val screenReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent?) {
            when (intent?.action) {
                Intent.ACTION_SCREEN_ON -> {
                    screenInteractive = true
                    if (isRunning && !stoppingExplicitly && PatrolPrefs.isEnabled(this@PatrolForegroundService)) {
                        startStatusLoop()
                    }
                }
                Intent.ACTION_SCREEN_OFF -> {
                    screenInteractive = false
                    stopStatusLoop()
                }
            }
        }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        val pm = getSystemService(Context.POWER_SERVICE) as? PowerManager
        screenInteractive = pm?.isInteractive ?: true
        registerScreenReceiver()
    }

    private fun registerScreenReceiver() {
        if (screenReceiverRegistered) return
        val filter = IntentFilter().apply {
            addAction(Intent.ACTION_SCREEN_ON)
            addAction(Intent.ACTION_SCREEN_OFF)
        }
        runCatching {
            // Android 14+ 接收系统广播 ACTION_SCREEN_ON / ACTION_SCREEN_OFF 必须显式指定导出标志
            ContextCompat.registerReceiver(
                this,
                screenReceiver,
                filter,
                ContextCompat.RECEIVER_EXPORTED
            )
            screenReceiverRegistered = true
        }.onFailure { err ->
            Log.w(TAG, "注册亮/息屏监听失败: ${err.message}")
        }
    }

    private fun unregisterScreenReceiver() {
        if (!screenReceiverRegistered) return
        runCatching {
            unregisterReceiver(screenReceiver)
        }.onFailure { err ->
            Log.w(TAG, "注销亮/息屏监听失败: ${err.message}")
        }
        screenReceiverRegistered = false
    }

    private fun startStatusLoop() {
        synchronized(scheduleLock) {
            if (statusExecutor.isShutdown || !screenInteractive || stoppingExplicitly) return
            statusRefreshFuture?.cancel(false)
            val appCtx = applicationContext
            statusRefreshFuture = statusExecutor.scheduleWithFixedDelay(
                {
                    if (!isRunning || stoppingExplicitly || !screenInteractive || !PatrolPrefs.isEnabled(appCtx)) {
                        return@scheduleWithFixedDelay
                    }
                    refreshStatusNowSync(appCtx)
                },
                0L,
                STATUS_REFRESH_INTERVAL_MS,
                TimeUnit.MILLISECONDS
            )
        }
    }

    private fun stopStatusLoop() {
        synchronized(scheduleLock) {
            statusRefreshFuture?.cancel(false)
            statusRefreshFuture = null
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val action = intent?.action.orEmpty()
        if (action == ACTION_STOP || !PatrolPrefs.isEnabled(this)) {
            // 若本次 onStartCommand 是由 startForegroundService 触发且尚未进入前台，
            // Android 8+ 要求先执行一次 startForeground 再 stopForeground/stopSelf，
            // 否则可能抛出 ForegroundServiceDidNotStartInTimeException 崩溃。
            if (!isRunning) {
                runCatching { promoteToForeground() }
            }
            handleExplicitStop()
            return START_NOT_STICKY
        }

        stoppingExplicitly = false
        stoppingExplicitlyGlobal = false
        isRunning = true
        if (!promoteToForeground()) {
            stopStatusLoop()
            isRunning = false
            PatrolTileService.requestRefresh(this)
            stopSelf()
            return START_NOT_STICKY
        }
        PatrolWatchdogJobService.schedule(this)
        PatrolReviveReceiver.scheduleHeartbeat(this)
        PatrolTileService.requestRefresh(this)
        ensureEmbeddedCoreAsync()

        if (screenInteractive) {
            startStatusLoop()
        } else {
            stopStatusLoop()
        }
        if (action == ACTION_REFRESH) {
            refreshStatusNowAsync(this)
        }
        return START_STICKY
    }

    private fun handleExplicitStop() {
        stoppingExplicitly = true
        stoppingExplicitlyGlobal = true
        isRunning = false
        stopStatusLoop()
        PatrolPrefs.setEnabled(this, false)
        PatrolReviveReceiver.cancelAll(this)
        PatrolWatchdogJobService.cancel(this)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N) {
            stopForeground(STOP_FOREGROUND_REMOVE)
        } else {
            @Suppress("DEPRECATION")
            stopForeground(true)
        }
        val manager = getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager
        runCatching { manager?.cancel(NOTIFICATION_ID) }
        PatrolTileService.requestRefresh(this)
        stopSelf()
    }

    private fun promoteToForeground(): Boolean {
        ensureChannel(this)
        val notification = buildNotification(this)
        return try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                startForeground(
                    NOTIFICATION_ID,
                    notification,
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE
                )
            } else {
                startForeground(NOTIFICATION_ID, notification)
            }
            true
        } catch (err: Exception) {
            Log.e(TAG, "提升为前台服务失败: ${err.message}", err)
            false
        }
    }

    private fun ensureEmbeddedCoreAsync() {
        if (!coreInitializing.compareAndSet(false, true)) return
        val appCtx = applicationContext
        Thread({
            try {
                ensureCoreLoadedSync(appCtx)
            } finally {
                coreInitializing.set(false)
                updateNotificationIfRunning(appCtx)
                PatrolTileService.requestRefresh(appCtx)
            }
        }, "tieba-patrol-core-init").apply {
            isDaemon = true
            start()
        }
    }

    override fun onTimeout(startId: Int, fgsType: Int) {
        Log.w(TAG, "收到系统前台服务超时回调 (startId=$startId, fgsType=$fgsType)，优雅停服并交由保活通道续拉")
        isRunning = false
        stopStatusLoop()
        PatrolTileService.requestRefresh(this)
        if (!stoppingExplicitly && !stoppingExplicitlyGlobal && PatrolPrefs.isEnabled(this)) {
            PatrolWatchdogJobService.schedule(this)
            PatrolReviveReceiver.scheduleRevive(this, PatrolReviveReceiver.DEFAULT_REVIVE_DELAY_MS)
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N) {
            runCatching { stopForeground(STOP_FOREGROUND_REMOVE) }
        }
        stopSelf(startId)
    }

    override fun onTaskRemoved(rootIntent: Intent?) {
        super.onTaskRemoved(rootIntent)
        if (!stoppingExplicitly && !stoppingExplicitlyGlobal && PatrolPrefs.isEnabled(this)) {
            PatrolWatchdogJobService.schedule(this)
            PatrolReviveReceiver.scheduleRevive(this, PatrolReviveReceiver.DEFAULT_REVIVE_DELAY_MS)
            runCatching {
                start(applicationContext, ACTION_REVIVE)
            }
        }
    }

    override fun onDestroy() {
        isRunning = false
        stopStatusLoop()
        runCatching { statusExecutor.shutdownNow() }
        unregisterScreenReceiver()
        PatrolTileService.requestRefresh(this)
        if (!stoppingExplicitly && !stoppingExplicitlyGlobal && PatrolPrefs.isEnabled(this)) {
            PatrolWatchdogJobService.schedule(this)
            PatrolReviveReceiver.scheduleRevive(this, PatrolReviveReceiver.DEFAULT_REVIVE_DELAY_MS)
        }
        super.onDestroy()
    }
}
