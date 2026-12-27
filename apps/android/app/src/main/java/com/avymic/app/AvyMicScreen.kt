package com.avymic.app

import android.Manifest
import android.content.pm.PackageManager
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import com.journeyapps.barcodescanner.ScanContract
import com.journeyapps.barcodescanner.ScanOptions
import kotlin.math.log10

@Composable
fun AvyMicApp(connection: ConnectionViewModel) {
    val stream by MicForegroundService.state.collectAsState()
    MaterialTheme(if (isSystemInDarkTheme()) darkColorScheme() else lightColorScheme()) {
        Surface(Modifier.fillMaxSize()) {
            Column(
                Modifier
                    .safeDrawingPadding()
                    .verticalScroll(rememberScrollState())
                    .padding(20.dp),
                verticalArrangement = Arrangement.spacedBy(16.dp),
            ) {
                Text("avy-mic", style = MaterialTheme.typography.headlineMedium)
                if (stream.isRunning) {
                    StreamPanel(stream)
                    SoundboardPanel(stream)
                } else {
                    ConnectionPanel(connection)
                }
            }
        }
    }
}

@Composable
private fun ConnectionPanel(connection: ConnectionViewModel) {
    val context = LocalContext.current
    val permissions = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions(),
    ) { results ->
        // Without the notification permission streaming still works.
        if (results[Manifest.permission.RECORD_AUDIO] == false) {
            connection.message = "avy-mic needs the microphone permission"
        } else {
            connection.submit()?.let { MicForegroundService.start(context, it) }
        }
    }
    val scanner = rememberLauncherForActivityResult(ScanContract()) { result ->
        result.contents?.let(connection::applyLink)
    }

    FilledTonalButton(
        onClick = {
            scanner.launch(
                ScanOptions()
                    .setDesiredBarcodeFormats(ScanOptions.QR_CODE)
                    .setPrompt("Scan the code shown by avy-mic on the desktop")
                    .setBeepEnabled(false)
                    .setOrientationLocked(false),
            )
        },
        modifier = Modifier.fillMaxWidth(),
    ) { Text("Scan pairing code") }
    OutlinedTextField(
        value = connection.host,
        onValueChange = { connection.host = it },
        label = { Text("Desktop address") },
        singleLine = true,
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
        modifier = Modifier.fillMaxWidth(),
    )
    OutlinedTextField(
        value = connection.port,
        onValueChange = { connection.port = it },
        label = { Text("UDP port") },
        singleLine = true,
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
        modifier = Modifier.fillMaxWidth(),
    )
    OutlinedTextField(
        value = connection.token,
        onValueChange = { connection.token = it },
        label = { Text("Session token") },
        supportingText = { Text("64 hexadecimal characters; never saved") },
        singleLine = true,
        visualTransformation = PasswordVisualTransformation(),
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
        modifier = Modifier.fillMaxWidth(),
    )
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        FilterChip(
            selected = connection.codec == StreamCodec.OPUS,
            onClick = { connection.codec = StreamCodec.OPUS },
            label = { Text("Opus") },
        )
        FilterChip(
            selected = connection.codec == StreamCodec.PCM,
            onClick = { connection.codec = StreamCodec.PCM },
            label = { Text("Uncompressed") },
        )
    }
    connection.message?.let { Text(it, style = MaterialTheme.typography.bodyMedium) }
    Button(
        onClick = {
            if (connection.submit() == null) return@Button
            val wanted = buildList {
                add(Manifest.permission.RECORD_AUDIO)
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                    add(Manifest.permission.POST_NOTIFICATIONS)
                }
            }
            val missing = wanted.filter {
                ContextCompat.checkSelfPermission(context, it) != PackageManager.PERMISSION_GRANTED
            }
            permissions.launch(missing.toTypedArray())
        },
        modifier = Modifier.fillMaxWidth(),
    ) { Text("Start") }
}

@Composable
private fun StreamPanel(stream: StreamState) {
    val context = LocalContext.current
    Card(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Text(stream.describe(), style = MaterialTheme.typography.titleMedium)
            LinearProgressIndicator(
                progress = { meterPosition(stream.level) },
                modifier = Modifier.fillMaxWidth(),
            )
            if (stream.phase == StreamPhase.STREAMING) {
                Text(
                    "Packet loss ${stream.lossPermille / 10}.${stream.lossPermille % 10} %",
                    style = MaterialTheme.typography.bodySmall,
                )
            }
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                FilledTonalButton(onClick = { MicForegroundService.setMuted(!stream.muted) }) {
                    Text(if (stream.muted) "Unmute" else "Mute")
                }
                OutlinedButton(onClick = { MicForegroundService.stop(context) }) { Text("Stop") }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun SoundboardPanel(stream: StreamState) {
    if (stream.pads.isEmpty()) return
    Text("Soundboard", style = MaterialTheme.typography.titleMedium)
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        stream.pads.forEach { pad ->
            FilledTonalButton(
                onClick = { MicForegroundService.sendControl(AvyProtocol.CONTROL_PLAY, pad.id) },
            ) { Text(pad.label) }
        }
        OutlinedButton(
            onClick = { MicForegroundService.sendControl(AvyProtocol.CONTROL_STOP_ALL) },
        ) { Text("Stop all") }
    }
}

/** Maps a linear peak to a meter covering −60..0 dBFS. */
private fun meterPosition(level: Float): Float =
    if (level <= 0f) 0f else (1f + 20f * log10(level) / 60f).coerceIn(0f, 1f)
