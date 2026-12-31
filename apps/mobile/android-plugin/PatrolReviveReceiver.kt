package com.tiebaprime.app

import android.app.AlarmManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.SystemClock
import android.util.Log

/**
 * 接收 `onTaskRemoved` / `onDestroy` / 15 分钟周期心跳闹钟，以及通知栏安全操作广播：
 * - `ACTION_NOTIFICATION_DISMISSED`：防误划自动重挂常驻消息窗
 * - `ACTION_REFRESH_STATUS`：异步刷新 Rust 实时摘要
 * - `ACTION_STOP_SERVICE`：经广播干净停止服务，避免后台竞态触发 FGS 崩溃
 */
class PatrolReviveReceiver : BroadcastReceiver() {

    companion object {
        private const val TAG = "TiebaPatrolRevive"
        const val ACTION_REVIVE = "com.tiebaprime.app.action.PATROL_REVIVE"
        const val ACTION_HEARTBEAT = "com.tiebaprime.app.action.PATROL_HEARTBEAT"
        const val ACTION_NOTIFICATION_DISMISSED = "com.tiebaprime.app.action.PATROL_NOTIFICATION_DISMISSED"
        const val ACTION_REFRESH_STATUS = "com.tiebaprime.app.action.PATROL_REFRESH_STATUS"
        const val ACTION_STOP_SERVICE = "com.tiebaprime.app.action.PATROL_STOP_SERVICE"

        private const val REQ_REVIVE = 2001
        private const val REQ_HEARTBEAT = 2002
        const val DEFAULT_REVIVE_DELAY_MS = 1500L
        const val HEARTBEAT_INTERVAL_MS = 15 * 60 * 1000L

        private fun buildPendingIntent(
            context: Context,
            requestCode: Int,
            action: String
        ): PendingIntent {
            val intent = Intent(context.applicationContext, PatrolReviveReceiver::class.java).apply {
                this.action = action
            }
            val flags = PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
            return PendingIntent.getBroadcast(context.applicationContext, requestCode, intent, flags)
        }

        private fun scheduleAlarm(context: Context, requestCode: Int, action: String, delayMs: Long) {
            val appCtx = context.applicationContext
            val alarmManager = appCtx.getSystemService(Context.ALARM_SERVICE) as? AlarmManager ?: return
            val triggerAt = SystemClock.elapsedRealtime() + delayMs.coerceAtLeast(500L)
            val pendingIntent = buildPendingIntent(appCtx, requestCode, action)
            runCatching {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
                    alarmManager.setAndAllowWhileIdle(
                        AlarmManager.ELAPSED_REALTIME_WAKEUP,
                        triggerAt,
                        pendingIntent
                    )
                } else {
                    alarmManager.set(AlarmManager.ELAPSED_REALTIME_WAKEUP, triggerAt, pendingIntent)
                }
            }.onFailure { err ->
                Log.w(TAG, "调度拉活闹钟失败 ($action): ${err.message}")
            }
        }

        fun scheduleRevive(context: Context, delayMs: Long = DEFAULT_REVIVE_DELAY_MS) {
            if (!PatrolPrefs.isEnabled(context)) return
            scheduleAlarm(context, REQ_REVIVE, ACTION_REVIVE, delayMs)
        }

        fun scheduleHeartbeat(context: Context, intervalMs: Long = HEARTBEAT_INTERVAL_MS) {
            if (!PatrolPrefs.isEnabled(context)) return
            scheduleAlarm(context, REQ_HEARTBEAT, ACTION_HEARTBEAT, intervalMs)
        }

        fun cancelAll(context: Context) {
            val appCtx = context.applicationContext
            val alarmManager = appCtx.getSystemService(Context.ALARM_SERVICE) as? AlarmManager
            if (alarmManager != null) {
                runCatching {
                    alarmManager.cancel(buildPendingIntent(appCtx, REQ_REVIVE, ACTION_REVIVE))
                    alarmManager.cancel(buildPendingIntent(appCtx, REQ_HEARTBEAT, ACTION_HEARTBEAT))
                }.onFailure { err ->
                    Log.w(TAG, "取消拉活闹钟失败: ${err.message}")
                }
            }
            PatrolWatchdogJobService.cancel(appCtx)
        }
    }

    override fun onReceive(context: Context, intent: Intent?) {
        val action = intent?.action.orEmpty()
        val appCtx = context.applicationContext

        if (action == ACTION_STOP_SERVICE) {
            PatrolForegroundService.stop(appCtx)
            return
        }

        if (action == ACTION_NOTIFICATION_DISMISSED) {
            if (!PatrolPrefs.isEnabled(appCtx) || PatrolForegroundService.isStoppingExplicitly()) {
                return
            }
            PatrolForegroundService.repostNotificationIfEnabled(appCtx)
            if (!PatrolForegroundService.isRunning) {
                PatrolForegroundService.start(appCtx, PatrolForegroundService.ACTION_REVIVE)
            }
            return
        }

        if (!PatrolPrefs.isEnabled(appCtx)) {
            cancelAll(appCtx)
            return
        }

        if (action == ACTION_REFRESH_STATUS) {
            val pending = goAsync()
            Thread({
                try {
                    if (!PatrolForegroundService.isRunning) {
                        PatrolForegroundService.start(appCtx, PatrolForegroundService.ACTION_REFRESH)
                    }
                    if (!PatrolForegroundService.isCoreReady) {
                        PatrolForegroundService.ensureCoreLoadedSync(appCtx)
                    }
                    PatrolForegroundService.refreshStatusNowSync(appCtx)
                    PatrolTileService.requestRefresh(appCtx)
                } finally {
                    pending.finish()
                }
            }, "tieba-patrol-refresh").apply {
                isDaemon = true
                start()
            }
            return
        }

        // 无论本次启动是否受后台限制，都先续期系统持久化 Job 与下一个心跳闹钟
        PatrolWatchdogJobService.schedule(appCtx)
        scheduleHeartbeat(appCtx)

        val serviceAction = if (action == ACTION_HEARTBEAT) {
            PatrolForegroundService.ACTION_HEARTBEAT
        } else {
            PatrolForegroundService.ACTION_REVIVE
        }
        val started = PatrolForegroundService.start(appCtx, serviceAction)
        if (!started) {
            Log.w(TAG, "收到拉活广播 ($action) 但当前环境暂不允许启动前台服务，等待下次心跳或系统 Job 恢复")
        }
    }
}
