package com.feathercam

import org.junit.Assert.*
import org.junit.Test
import java.net.Socket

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

    private fun frame(type: Int) = Protocol.Frame(type, 0, byteArrayOf(1))
}
