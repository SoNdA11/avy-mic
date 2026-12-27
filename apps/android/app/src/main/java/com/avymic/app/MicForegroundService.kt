package com.avymic.app

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.net.wifi.WifiManager
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch

/** Keeps capture and streaming alive while the app is in the background. */
class MicForegroundService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private var wakeLock: PowerManager.WakeLock? = null
    private var wifiLocks = emptyList<WifiManager.WifiLock>()

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_MUTE -> streamer?.setMuted(!mutableState.value.muted)
            ACTION_START -> startStreaming()
            else -> stopSelf()
        }
        // The token exists only in memory, so a killed service cannot resume.
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        scope.cancel()
        streamer?.stop()
        streamer = null
        wifiLocks.forEach { it.release() }
        wakeLock?.release()
        super.onDestroy()
    }

    private fun startStreaming() {
        getSystemService(NotificationManager::class.java).createNotificationChannel(
            NotificationChannel(
                CHANNEL_ID,
                "Microphone streaming",
                NotificationManager.IMPORTANCE_LOW,
            ),
        )
        val type = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE
        } else {
            0
        }
        ServiceCompat.startForeground(
            this,
            NOTIFICATION_ID,
            notification(mutableState.value),
            type,
        )

        val config = pendingConfig
        pendingConfig = null
        if (streamer != null) return
        val granted = ContextCompat.checkSelfPermission(this, Manifest.permission.RECORD_AUDIO)
        if (config == null || granted != PackageManager.PERMISSION_GRANTED) {
            stopSelf()
            return
        }
        acquireLocks()
        streamer = MicStreamer(config, mutableState).also { it.start() }
        scope.launch {
            state.map { it.copy(level = 0f, lossPermille = 0, pads = emptyList()) }
                .distinctUntilChanged()
                .collect {
                    getSystemService(NotificationManager::class.java)
                        .notify(NOTIFICATION_ID, notification(it))
                }
        }
    }

    /** Wi-Fi power saving otherwise delays packets by hundreds of milliseconds. */
    private fun acquireLocks() {
        wakeLock = getSystemService(PowerManager::class.java)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "avy-mic:stream")
            .apply { acquire() }
        val wifi = applicationContext.getSystemService(WifiManager::class.java)
        @Suppress("DEPRECATION")
        val modes = buildList {
            // Low latency only applies while the screen is on.
            add(WifiManager.WIFI_MODE_FULL_HIGH_PERF)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                add(WifiManager.WIFI_MODE_FULL_LOW_LATENCY)
            }
        }
        wifiLocks = modes.map { mode ->
            wifi.createWifiLock(mode, "avy-mic:stream").apply { acquire() }
        }
    }

    private fun notification(state: StreamState): Notification {
        val open = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_IMMUTABLE,
        )
        return NotificationCompat.Builder(this, CHANNEL_ID)
            .setContentTitle("avy-mic")
            .setContentText(state.describe())
            .setSmallIcon(R.drawable.ic_mic)
            .setContentIntent(open)
            .setOngoing(true)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            .addAction(0, if (state.muted) "Unmute" else "Mute", action(ACTION_MUTE))
            .addAction(0, "Stop", action(ACTION_STOP))
            .build()
    }

    private fun action(name: String): PendingIntent = PendingIntent.getService(
        this,
        0,
        Intent(this, MicForegroundService::class.java).setAction(name),
        PendingIntent.FLAG_IMMUTABLE,
    )

    companion object {
        private const val CHANNEL_ID = "avy-mic-streaming"
        private const val NOTIFICATION_ID = 1
        private const val ACTION_START = "com.avymic.app.action.START"
        private const val ACTION_STOP = "com.avymic.app.action.STOP"
        private const val ACTION_MUTE = "com.avymic.app.action.MUTE"

        private val mutableState = MutableStateFlow(StreamState())
        val state: StateFlow<StreamState> = mutableState.asStateFlow()

        @Volatile
        private var streamer: MicStreamer? = null

        /** Handed over in memory so that the token never enters an Intent. */
        private var pendingConfig: StreamConfig? = null

        fun start(context: Context, config: StreamConfig) {
            pendingConfig = config
            ContextCompat.startForegroundService(
                context,
                Intent(context, MicForegroundService::class.java).setAction(ACTION_START),
            )
        }

        fun stop(context: Context) {
            context.stopService(Intent(context, MicForegroundService::class.java))
        }

        fun setMuted(muted: Boolean) {
            streamer?.setMuted(muted)
        }

        fun sendControl(action: Int, padId: String = ""): Boolean =
            streamer?.sendControl(action, padId) == true
    }
}

fun StreamState.describe(): String = when (phase) {
    StreamPhase.STOPPED -> "Stopped"
    StreamPhase.CONNECTING -> "Connecting…"
    StreamPhase.STREAMING -> if (muted) "Connected · muted" else "Streaming"
    StreamPhase.RECONNECTING -> "Reconnecting · ${error ?: "connection lost"}"
}
