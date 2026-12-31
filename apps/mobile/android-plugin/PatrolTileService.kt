package com.tiebaprime.app

import android.app.PendingIntent
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.os.Build
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService
import androidx.annotation.RequiresApi

/**
 * Android 下拉状态栏快捷磁贴（对标 Bettbox `BettboxTileService.kt`）：
 * - `TileService` 拥有官方后台拉起前台服务豁免权限，可一键启停后台巡检保活
 * - `PatrolForegroundService` 启停与核心状态变更时自动调用 `requestRefresh` 同步磁贴状态
 */
@RequiresApi(Build.VERSION_CODES.N)
class PatrolTileService : TileService() {

    companion object {
        private const val TILE_LABEL = "贴吧后台巡检"
        private const val REQ_TILE_OPEN_APP = 3201

        fun requestRefresh(context: Context) {
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.N) return
            val appCtx = context.applicationContext
            runCatching {
                requestListeningState(
                    appCtx,
                    ComponentName(appCtx, PatrolTileService::class.java)
                )
            }
        }
    }

    override fun onStartListening() {
        super.onStartListening()
        syncTile()
    }

    override fun onClick() {
        super.onClick()
        if (PatrolPrefs.isEnabled(this)) {
            PatrolForegroundService.stop(this)
            syncTile(activeOverride = false, subtitleOverride = "已停止")
            return
        }

        if (
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            !PatrolPrefs.hasPostNotificationsPermission(this)
        ) {
            openAppForPermission()
            syncTile(activeOverride = false, subtitleOverride = "需通知权限")
            return
        }

        PatrolPrefs.ensureDataDir(this)
        PatrolPrefs.setEnabled(this, true)
        PatrolWatchdogJobService.schedule(this)
        PatrolReviveReceiver.scheduleHeartbeat(this)
        val started = PatrolForegroundService.start(this, PatrolForegroundService.ACTION_START)
        if (!started) {
            PatrolPrefs.setEnabled(this, false)
            PatrolReviveReceiver.cancelAll(this)
            PatrolWatchdogJobService.cancel(this)
            syncTile(activeOverride = false, subtitleOverride = "启动受限")
            return
        }
        syncTile(activeOverride = true, subtitleOverride = "运行中")
    }

    private fun openAppForPermission() {
        val launchIntent = (packageManager.getLaunchIntentForPackage(packageName)
            ?: Intent(this, MainActivity::class.java)).apply {
            flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            val pendingIntent = PendingIntent.getActivity(
                this,
                REQ_TILE_OPEN_APP,
                launchIntent,
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
            )
            runCatching { startActivityAndCollapse(pendingIntent) }
        } else {
            @Suppress("DEPRECATION")
            runCatching { startActivityAndCollapse(launchIntent) }
        }
    }

    private fun syncTile(activeOverride: Boolean? = null, subtitleOverride: String? = null) {
        val tile = qsTile ?: return
        val running = PatrolForegroundService.isRunning
        val enabled = PatrolPrefs.isEnabled(this)
        val isActive = activeOverride ?: (running || enabled)
        val subtitle = subtitleOverride ?: when {
            running -> "运行中"
            enabled -> "启动中"
            else -> "已停止"
        }
        tile.label = TILE_LABEL
        tile.state = if (isActive) Tile.STATE_ACTIVE else Tile.STATE_INACTIVE
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            tile.subtitle = subtitle
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            tile.stateDescription = subtitle
        }
        tile.updateTile()
    }
}
