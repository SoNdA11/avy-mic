package com.avymic.app

import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress

/**
 * Sends protocol v1 soundboard control messages (packet type 4) to the desktop
 * receiver. Messages are sent as a single UDP datagram; the receiver resolves
 * them to the active peer and invokes the registered handler.
 */
class SoundboardClient(
    private val host: String,
    private val port: Int,
) {
    private val socket = DatagramSocket()
    private val address: InetAddress = InetAddress.getByName(host)

    fun sendPlay(padId: String) = send(padId, CONTROL_PLAY)

    fun sendStop(padId: String) = send(padId, CONTROL_STOP)

    fun sendStopAll() {
        val packet = controlMessage("", CONTROL_STOP_ALL)
        sendPacket(packet)
    }

    private fun send(padId: String, action: Int) = sendPacket(controlMessage(padId, action))

    private fun controlMessage(padId: String, action: Int): ByteArray {
        val id = padId.toByteArray(Charsets.US_ASCII)
        val bodyLen = minOf(id.size, 64)
        val out = ByteArray(4 + 1 + 1 + 2 + bodyLen + 1)
        out[0] = 'A'.code.toByte()
        out[1] = 'V'.code.toByte()
        out[2] = 'Y'.code.toByte()
        out[3] = 'M'.code.toByte()
        out[4] = AvyProtocol.VERSION
        out[5] = PACKET_CONTROL
        out[6] = ((bodyLen shr 8) and 0xFF).toByte()
        out[7] = (bodyLen and 0xFF).toByte()
        id.copyInto(out, 8, 8 + bodyLen)
        out[8 + bodyLen] = action.toByte()
        return out
    }

    private fun sendPacket(payload: ByteArray) {
        socket.send(DatagramPacket(payload, payload.size, address, port))
    }

    fun close() = socket.close()

    companion object {
        const val PACKET_CONTROL = 4
        const val CONTROL_PLAY = 1
        const val CONTROL_STOP = 2
        const val CONTROL_STOP_ALL = 3
    }
}
