package com.avymic.app

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.Arrangement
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
import androidx.core.app.ActivityCompat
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
    val serviceRunning by remember { mutableStateOf(false) }
    var soundboardClient by remember { mutableStateOf<SoundboardClient?>(null) }
    var remoteStatus by remember { mutableStateOf("Idle") }

    val permissionLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestPermission(),
    ) { granted ->
        if (granted) {
            startRequested = true
        } else {
            status = "Microphone permission denied"
        }
    }

    fun launchSoundboardClient() {
        if (host.isBlank()) {
            remoteStatus = "Enter the desktop host address"
            return
        }
        val parsedPort = port.toIntOrNull()
        if (parsedPort == null || parsedPort !in 1..65535) {
            remoteStatus = "Enter a valid UDP port (1-65535)"
            return
        }
        try {
            soundboardClient?.close()
            soundboardClient = SoundboardClient(host.trim(), parsedPort)
            remoteStatus = "Soundboard ready"
        } catch (error: Exception) {
            remoteStatus = "Error: ${error.message ?: error.javaClass.simpleName}"
        }
    }

    val audioPermissionLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestPermission(),
    ) { granted ->
        if (granted) {
            startRequested = true
        } else {
            status = "Microphone permission denied"
        }
    }

    val notificationPermissionLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestPermission(),
    ) { granted ->
        if (granted) {
            startRequested = true
        } else {
            status = "Notification permission denied"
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
        val micPermission = ContextCompat.checkSelfPermission(
            context,
            Manifest.permission.RECORD_AUDIO,
        )
        val notificationPermission = ContextCompat.checkSelfPermission(
            context,
            Manifest.permission.POST_NOTIFICATIONS,
        )
        if (micPermission != PackageManager.PERMISSION_GRANTED) {
            status = "Requesting microphone permission..."
            audioPermissionLauncher.launch(Manifest.permission.RECORD_AUDIO)
            return@LaunchedEffect
        }
        if (notificationPermission != PackageManager.PERMISSION_GRANTED) {
            status = "Requesting notification permission..."
            notificationPermissionLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
            return@LaunchedEffect
        }
        try {
            MicForegroundService.start(context, host.trim(), parsedPort, token)
            status = "Starting streaming service..."
        } catch (error: Exception) {
            status = "Error: ${error.message ?: error.javaClass.simpleName}"
        }
    }

    DisposableEffect(Unit) {
        onDispose {
            MicForegroundService.stop(context)
            soundboardClient?.close()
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
                enabled = !serviceRunning,
                modifier = Modifier.fillMaxWidth(),
            )
            OutlinedTextField(
                value = port,
                onValueChange = { port = it },
                label = { Text("UDP port") },
                singleLine = true,
                enabled = !serviceRunning,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                modifier = Modifier.fillMaxWidth(),
            )
            OutlinedTextField(
                value = token,
                onValueChange = { token = it },
                label = { Text("Session token (64 hex characters)") },
                singleLine = true,
                enabled = !serviceRunning,
                visualTransformation = PasswordVisualTransformation(),
                modifier = Modifier.fillMaxWidth(),
            )
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Button(
                    onClick = {
                        startRequested = true
                    },
                    enabled = !serviceRunning,
                ) {
                    Text("Start")
                }
                OutlinedButton(
                    onClick = {
                        MicForegroundService.stop(context)
                        status = "Stopping..."
                    },
                    enabled = serviceRunning,
                ) {
                    Text("Stop")
                }
            }
            Text(status, style = MaterialTheme.typography.bodyMedium)
            Text("Soundboard (remote control)", style = MaterialTheme.typography.titleSmall)
            OutlinedButton(
                onClick = { launchSoundboardClient() },
            ) {
                Text("Init soundboard")
            }
            OutlinedTextField(
                value = "pad1",
                onValueChange = {},
                label = { Text("Pad id") },
                singleLine = true,
                enabled = false,
                modifier = Modifier.fillMaxWidth(),
            )
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Button(
                    onClick = { soundboardClient?.sendPlay("pad1"); remoteStatus = "Sent play pad1" },
                    enabled = soundboardClient != null,
                ) {
                    Text("Play pad1")
                }
                OutlinedButton(
                    onClick = { soundboardClient?.sendStop("pad1"); remoteStatus = "Sent stop pad1" },
                    enabled = soundboardClient != null,
                ) {
                    Text("Stop pad1")
                }
                OutlinedButton(
                    onClick = { soundboardClient?.sendStopAll(); remoteStatus = "Sent stop all" },
                    enabled = soundboardClient != null,
                ) {
                    Text("Stop all")
                }
            }
            Text(remoteStatus, style = MaterialTheme.typography.bodySmall)
            Text(
                "Capture runs in a foreground service while streaming. The token and derived keys stay in memory and are not saved; enter a new token for each session.",
                style = MaterialTheme.typography.bodySmall,
            )
        }
    }
}
EOF