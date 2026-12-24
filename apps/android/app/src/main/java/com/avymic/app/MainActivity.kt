package com.avymic.app

import android.Manifest
import android.content.pm.PackageManager
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent {
            MaterialTheme {
                AvyMicApp()
            }
        }
    }
}

@Composable
private fun AvyMicApp() {
    val context = LocalContext.current
    var host by remember { mutableStateOf("10.0.2.2") }
    var port by remember { mutableStateOf("47800") }
    var token by remember { mutableStateOf("") }
    var status by remember { mutableStateOf("Idle") }
    var startRequested by remember { mutableStateOf(false) }
    val activeStreamer = remember { mutableStateOf<MicStreamer?>(null) }

    val permissionLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestPermission(),
    ) { granted ->
        if (granted) {
            startRequested = true
        } else {
            status = "Microphone permission denied"
        }
    }

    LaunchedEffect(startRequested) {
        if (!startRequested) return@LaunchedEffect
        startRequested = false
        val parsedPort = port.toIntOrNull()
        if (host.isBlank()) {
            status = "Enter the desktop host address"
            return@LaunchedEffect
        }
        if (parsedPort == null || parsedPort !in 1..65535) {
            status = "Enter a valid UDP port (1-65535)"
            return@LaunchedEffect
        }
        try {
            val streamer = MicStreamer(host.trim(), parsedPort, token) { message ->
                status = message
            }
            streamer.start()
            activeStreamer.value = streamer
            status = "Starting..."
        } catch (error: Exception) {
            status = "Error: ${error.message ?: error.javaClass.simpleName}"
        }
    }

    DisposableEffect(Unit) {
        onDispose {
            activeStreamer.value?.stop()
        }
    }

    Surface(modifier = Modifier.fillMaxSize()) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(24.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text("avy-mic", style = MaterialTheme.typography.headlineMedium)
            Text(
                "Android microphone → desktop · protocol v1 · 48 kHz mono PCM16 · 10 ms blocks",
                style = MaterialTheme.typography.bodySmall,
            )
            OutlinedTextField(
                value = host,
                onValueChange = { host = it },
                label = { Text("Desktop host") },
                singleLine = true,
                enabled = activeStreamer.value == null,
                modifier = Modifier.fillMaxWidth(),
            )
            OutlinedTextField(
                value = port,
                onValueChange = { port = it },
                label = { Text("UDP port") },
                singleLine = true,
                enabled = activeStreamer.value == null,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                modifier = Modifier.fillMaxWidth(),
            )
            OutlinedTextField(
                value = token,
                onValueChange = { token = it },
                label = { Text("Session token (64 hex characters)") },
                singleLine = true,
                enabled = activeStreamer.value == null,
                visualTransformation = PasswordVisualTransformation(),
                modifier = Modifier.fillMaxWidth(),
            )
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Button(
                    onClick = {
                        val permission = ContextCompat.checkSelfPermission(
                            context,
                            Manifest.permission.RECORD_AUDIO,
                        )
                        if (permission == PackageManager.PERMISSION_GRANTED) {
                            startRequested = true
                        } else {
                            status = "Requesting microphone permission..."
                            permissionLauncher.launch(Manifest.permission.RECORD_AUDIO)
                        }
                    },
                    enabled = activeStreamer.value == null,
                ) {
                    Text("Start")
                }
                OutlinedButton(
                    onClick = {
                        activeStreamer.value?.stop()
                        activeStreamer.value = null
                        status = "Stopping..."
                    },
                    enabled = activeStreamer.value != null,
                ) {
                    Text("Stop")
                }
            }
            Text(status, style = MaterialTheme.typography.bodyMedium)
            Text(
                "Capture runs only in the foreground. The token and derived keys stay in memory and are not saved; enter a new token for each session.",
                style = MaterialTheme.typography.bodySmall,
            )
        }
    }
}
