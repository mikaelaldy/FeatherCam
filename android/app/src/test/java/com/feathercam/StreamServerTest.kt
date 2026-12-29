package com.feathercam

import org.junit.Assert.*
import org.junit.Test
import java.net.InetAddress
import java.net.Socket
import java.util.concurrent.atomic.AtomicReference

class StreamServerTest {
    @Test(timeout = 2000)
    fun peerPrioritizesHeartbeatAndRecoversFromCongestedVideo() {
        val peer = StreamServer.Peer(Socket())
        try {
            val config = frame(Protocol.CONFIG)
            val keyframe = frame(Protocol.IDR)
            val delta = frame(Protocol.DELTA)
            val heartbeat = frame(Protocol.HEARTBEAT)
            val control = frame(Protocol.CONTROL)
            peer.resetVideo(config)
            assertFalse(peer.offerVideo(delta))
            peer.offerVideo(keyframe)
            peer.offerVideo(delta)
            peer.offerVideo(delta)
            assertTrue(peer.offerVideo(delta))
            peer.offerVideo(delta)
            peer.offerVideo(keyframe)
            peer.offerPriority(control)
            peer.offerPriority(heartbeat)
            assertSame(heartbeat, peer.take())
            assertSame(control, peer.take())
            assertSame(config, peer.take())
            assertSame(keyframe, peer.take())
        } finally {
            peer.close()
        }
        assertNull(peer.take())
    }

    @Test(timeout = 5000)
    fun missingCapabilitiesAndBadControlLeaveListenerAndHeartbeatAlive() {
        val failure = AtomicReference<Exception>()
        val server = StreamServer(
            capabilities = { null },
            onConnectionChanged = {},
            onCommand = { client, _ ->
                client.offerPriority(Protocol.json(Protocol.status(true, "Camera ready")))
                client.pendingCommands.release()
                true
            },
            onError = { failure.set(it) },
        )
        try {
            val port = server.start(0)
            Socket(InetAddress.getLoopbackAddress(), port).use { client ->
                client.soTimeout = 2000
                val input = client.getInputStream()
                val output = client.getOutputStream()
                val ping = Protocol.Frame(Protocol.HEARTBEAT, 42, byteArrayOf())
                Protocol.write(output, ping)
                assertEquals(42L, Protocol.read(input)?.timestampMs)
                Protocol.write(output, frame(Protocol.CONTROL))
                assertFalse(org.json.JSONObject(String(Protocol.read(input)!!.payload)).getBoolean("ok"))
                Protocol.write(output, Protocol.json(org.json.JSONObject().put("op", "get_capabilities")))
                assertTrue(org.json.JSONObject(String(Protocol.read(input)!!.payload)).getBoolean("ok"))
            }
            Socket(InetAddress.getLoopbackAddress(), port).use { next ->
                next.soTimeout = 2000
                Protocol.write(next.getOutputStream(), Protocol.Frame(Protocol.HEARTBEAT, 99, byteArrayOf()))
                assertEquals(99L, Protocol.read(next.getInputStream())?.timestampMs)
            }
            assertNull(failure.get())
        } finally {
            server.close()
        }
    }

    @Test(timeout = 2000)
    fun audioKeepsOnlyTheLatestChunksAndSharesTheQueueWithVideo() {
        val peer = StreamServer.Peer(Socket())
        try {
            val config = frame(Protocol.CONFIG)
            val keyframe = frame(Protocol.IDR)
            peer.resetVideo(config)
            peer.offerVideo(keyframe)
            val audio = (0 until 6).map { Protocol.Frame(Protocol.AUDIO, it.toLong(), byteArrayOf(1)) }
            audio.forEach { peer.offerAudio(it) }
            assertSame(config, peer.take())
            for (expected in audio.drop(2)) assertSame(expected, peer.take())
            assertSame(keyframe, peer.take())
        } finally {
            peer.close()
        }
    }

    @Test(timeout = 2000)
    fun priorityOverflowClosesTheSocketAndReleasesTheWriter() {
        val socket = Socket()
        val peer = StreamServer.Peer(socket)
        repeat(33) { peer.offerPriority(frame(Protocol.CONTROL)) }
        assertTrue(socket.isClosed)
        assertNull(peer.take())
    }

    private fun frame(type: Int) = Protocol.Frame(type, 0, byteArrayOf(1))
}
