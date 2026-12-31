package com.tiebaprime.app

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.util.Log
import java.util.concurrent.atomic.AtomicBoolean

/**
 * 系统级持久化双保险看门狗（原生 `JobScheduler`，零第三方依赖）：
 * - `setPersisted(true)` 由 `system_server` 持久化托管，跨进程强杀与设备重启不丢失
 * - 若前台服务未运行则尝试拉活；即便 Android 12+ 后台限制拦截 FGS，也会先在后台线程调用
 *   `ensureCoreLoadedSync()` 唤醒 Rust 巡检/循封引擎
 */
class PatrolWatchdogJobService : JobService() {

    companion object {
        private const val TAG = "TiebaPatrolWatchdog"
        const val JOB_ID = 4101
        const val PERIODIC_INTERVAL_MS = 15 * 60_000L

        fun schedule(context: Context) {
            val appCtx = context.applicationContext
            if (!PatrolPrefs.isEnabled(appCtx)) {
                cancel(appCtx)
                return
            }
            val scheduler = appCtx.getSystemService(Context.JOB_SCHEDULER_SERVICE) as? JobScheduler
                ?: return
            val existing = runCatching { scheduler.getPendingJob(JOB_ID) }.getOrNull()
            if (existing != null && existing.isPersisted && existing.intervalMillis == PERIODIC_INTERVAL_MS) {
                return
            }
            val component = ComponentName(appCtx, PatrolWatchdogJobService::class.java)
            val jobInfo = JobInfo.Builder(JOB_ID, component)
                .setPeriodic(PERIODIC_INTERVAL_MS)
                .setPersisted(true)
                .build()
            runCatching {
                val result = scheduler.schedule(jobInfo)
                if (result != JobScheduler.RESULT_SUCCESS) {
                    Log.w(TAG, "注册系统持久化保活 Job 失败 (result=$result)")
                }
            }.onFailure { err ->
                Log.w(TAG, "调度系统持久化保活 Job 异常: ${err.message}")
            }
        }

        fun cancel(context: Context) {
            val appCtx = context.applicationContext
            val scheduler = appCtx.getSystemService(Context.JOB_SCHEDULER_SERVICE) as? JobScheduler
                ?: return
            runCatching {
                scheduler.cancel(JOB_ID)
            }.onFailure { err ->
                Log.w(TAG, "取消系统持久化保活 Job 异常: ${err.message}")
            }
        }
    }

    private val jobCancelled = AtomicBoolean(false)

    override fun onStartJob(params: JobParameters?): Boolean {
        jobCancelled.set(false)
        if (!PatrolPrefs.isEnabled(this)) {
            cancel(this)
            PatrolReviveReceiver.cancelAll(this)
            return false
        }

        PatrolReviveReceiver.scheduleHeartbeat(this)
        if (PatrolForegroundService.isRunning && PatrolForegroundService.isCoreReady) {
            return false
        }

        val started = PatrolForegroundService.start(this, PatrolForegroundService.ACTION_REVIVE)
        if (started && PatrolForegroundService.isCoreReady) {
            return false
        }

        val appCtx = applicationContext
        Thread({
            try {
                if (!jobCancelled.get()) {
                    val ok = PatrolForegroundService.ensureCoreLoadedSync(appCtx)
                    if (!started && !ok) {
                        Log.w(TAG, "看门狗 Job 尝试拉起前台服务与本地核心均失败，等待下次周期")
                    } else if (!started && ok) {
                        Log.i(TAG, "后台 FGS 策略受限，已通过持久化 Job 先行唤醒本地巡检核心")
                    }
                    if (!jobCancelled.get()) {
                        PatrolForegroundService.updateNotificationIfRunning(appCtx)
                        PatrolTileService.requestRefresh(appCtx)
                    }
                }
            } catch (err: Throwable) {
                Log.w(TAG, "看门狗 Job 执行异常: ${err.message}", err)
            } finally {
                jobFinished(params, false)
            }
        }, "tieba-patrol-watchdog").apply {
            isDaemon = true
            start()
        }
        return true
    }

    override fun onStopJob(params: JobParameters?): Boolean {
        jobCancelled.set(true)
        return PatrolPrefs.isEnabled(this)
    }
}
