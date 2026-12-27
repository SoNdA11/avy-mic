package com.avymic.app

import android.app.Application
import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.edit
import androidx.lifecycle.AndroidViewModel

/**
 * Connection form. Address and codec are remembered between launches; the
 * token stays in memory.
 */
class ConnectionViewModel(application: Application) : AndroidViewModel(application) {
    private val preferences = application.getSharedPreferences("connection", 0)

    var host by mutableStateOf(preferences.getString("host", "").orEmpty())
    var port by mutableStateOf(preferences.getString("port", null) ?: "47800")
    var token by mutableStateOf("")
    var codec by mutableStateOf(
        if (preferences.getBoolean("pcm", false)) StreamCodec.PCM else StreamCodec.OPUS,
    )
    var message by mutableStateOf<String?>(null)

    /** Only fills the form: a link opened from elsewhere must not start capture. */
    fun applyLink(text: String) {
        val link = PairingLink.parse(text)
        if (link == null) {
            message = "This is not an avy-mic pairing code"
            return
        }
        host = link.host
        port = link.port
        token = link.token
        message = "Paired with ${link.host}. Tap Start to stream."
    }

    /** Returns null and explains the problem when the form is invalid. */
    fun submit(): StreamConfig? = try {
        StreamConfig.parse(host, port, token, codec).also {
            preferences.edit {
                putString("host", it.host)
                putString("port", it.port.toString())
                putBoolean("pcm", codec == StreamCodec.PCM)
            }
            message = null
        }
    } catch (error: AvyProtocolException) {
        message = error.message
        null
    }
}

class MainActivity : ComponentActivity() {
    private val connection by viewModels<ConnectionViewModel>()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        if (savedInstanceState == null) handleLink(intent)
        setContent { AvyMicApp(connection) }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        handleLink(intent)
    }

    private fun handleLink(intent: Intent) {
        if (intent.action != Intent.ACTION_VIEW) return
        intent.dataString?.let(connection::applyLink)
        // An attempt that never connects would hide the form with the new code.
        if (MicForegroundService.state.value.phase != StreamPhase.STREAMING) {
            MicForegroundService.stop(this)
        }
    }
}
