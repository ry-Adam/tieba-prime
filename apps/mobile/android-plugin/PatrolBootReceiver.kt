package com.tiebaprime.app

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.util.Log

/**
 * 监听系统开机、快速开机与应用覆盖更新广播。
 * 对标 Bettbox `BootReceiver.kt`，使用 `goAsync()` 在后台线程安全完成启动与双保险任务注册，
 * 避免广播超时被系统截断。
 */
class PatrolBootReceiver : BroadcastReceiver() {

    companion object {
        private const val TAG = "TiebaPatrolBoot"
        private const val ACTION_QUICKBOOT = "android.intent.action.QUICKBOOT_POWERON"
        private const val ACTION_HTC_QUICKBOOT = "com.htc.intent.action.QUICKBOOT_POWERON"
    }

    override fun onReceive(context: Context, intent: Intent?) {
        val action = intent?.action ?: return
        if (
            action != Intent.ACTION_BOOT_COMPLETED &&
            action != Intent.ACTION_MY_PACKAGE_REPLACED &&
            action != ACTION_QUICKBOOT &&
            action != ACTION_HTC_QUICKBOOT
        ) {
            return
        }

        val appCtx = context.applicationContext
        val pending = goAsync()
        Thread({
            try {
                if (!PatrolPrefs.isEnabled(appCtx) || !PatrolPrefs.isAutoStartOnBoot(appCtx)) {
                    PatrolReviveReceiver.cancelAll(appCtx)
                    PatrolWatchdogJobService.cancel(appCtx)
                    return@Thread
                }

                PatrolPrefs.ensureDataDir(appCtx)
                PatrolWatchdogJobService.schedule(appCtx)
                PatrolReviveReceiver.scheduleHeartbeat(appCtx)
                val started = PatrolForegroundService.start(appCtx, PatrolForegroundService.ACTION_START)
                if (!started) {
                    Log.w(TAG, "开机/更新广播 ($action) 触发但前台服务启动受限，已注册系统持久化 Job 与心跳闹钟尝试恢复")
                }
                PatrolTileService.requestRefresh(appCtx)
            } catch (err: Throwable) {
                Log.w(TAG, "处理开机/更新广播 ($action) 异常: ${err.message}", err)
            } finally {
                pending.finish()
            }
        }, "tieba-patrol-boot").apply {
            isDaemon = true
            start()
        }
    }
}
