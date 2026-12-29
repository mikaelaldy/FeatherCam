package com.feathercam

import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.EOFException
import java.net.ProtocolException

class ProtocolTest {
    @Test fun headerIsNineBytesAndBigEndian() {
        val payload = byteArrayOf(0x00, 0x01, 0x65)
        val bytes = encode(Protocol.Frame(Protocol.IDR, 0x89ab_cdef, payload))
        assertEquals(9 + payload.size, bytes.size)
        assertArrayEquals(byteArrayOf(
            0x02, 0, 0, 0, 3, 0x89.toByte(), 0xab.toByte(), 0xcd.toByte(), 0xef.toByte(),
        ), bytes.copyOf(9))
        val input = ByteArrayInputStream(bytes)
        val frame = checkNotNull(Protocol.read(input))
        assertEquals(Protocol.IDR, frame.type)
        assertEquals(0x89ab_cdef, frame.timestampMs)
        assertArrayEquals(payload, frame.payload)
        assertNull(Protocol.read(input))
    }

    @Test fun fragmentedReadsAndTruncatedFrames() {
        val source = Protocol.Frame(Protocol.DELTA, 10, byteArrayOf(1, 2, 3, 4, 5))
        val bytes = encode(source)
        val input = object : ByteArrayInputStream(bytes) {
            override fun read(bytes: ByteArray, start: Int, count: Int): Int =
                super.read(bytes, start, minOf(count, 1))
        }
        val read = checkNotNull(Protocol.read(input))
        assertArrayEquals(source.payload, read.payload)
        assertThrows(EOFException::class.java) {
            Protocol.read(bytes.copyOf(5).inputStream())
        }
        assertThrows(EOFException::class.java) {
            Protocol.read(bytes.copyOf(bytes.size - 1).inputStream())
        }
    }

    @Test fun payloadLimitChecksBothDirections() {
        assertThrows(ProtocolException::class.java) {
            Protocol.read(byteArrayOf(3, 0, 0x40, 0, 1, 0, 0, 0, 0).inputStream())
        }
        assertThrows(ProtocolException::class.java) {
            Protocol.read(byteArrayOf(3, -1, -1, -1, -1, 0, 0, 0, 0).inputStream())
        }
        assertThrows(IllegalArgumentException::class.java) {
            encode(Protocol.Frame(Protocol.DELTA, 0, ByteArray(Protocol.MAX_PAYLOAD + 1)))
        }
        val max = Protocol.Frame(Protocol.DELTA, 0, ByteArray(Protocol.MAX_PAYLOAD))
        assertEquals(Protocol.MAX_PAYLOAD, Protocol.read(encode(max).inputStream())?.payload?.size)
    }

    @Test fun heartbeatPreservesTimestampAndPayload() {
        val ping = Protocol.Frame(Protocol.HEARTBEAT, 0xffff_ffffL, byteArrayOf(1, 52, -7))
        assertArrayEquals(encode(ping), encode(Protocol.pong(ping)))
        val emptyPing = ping.copy(payload = byteArrayOf())
        assertArrayEquals(encode(emptyPing), encode(Protocol.pong(emptyPing)))
    }

    @Test fun parsesDesktopControlsAndTreatsNullAsOmitted() {
        assertEquals(Command.GetCapabilities, parse("""{"op":"get_capabilities"}"""))
        assertEquals(Command.SetCamera("3"), parse("""{"op":"set_camera","camera_id":"3"}"""))
        assertEquals(Command.SetFormat(StreamFormat(1920, 1080, 30, 6000)), parse(
            """{"op":"set_format","width":1920,"height":1080,"fps":30,"bitrate_kbps":6000}""",
        ))
        assertEquals(Command.SetControl(CameraControls(afLock = true, evComp = -2, zoom = 1.5f, torch = false)),
            parse("""{"op":"set_control","af_lock":true,"ae_lock":null,"ev_comp":-2,"zoom":1.5,"torch":false}"""))
        assertEquals(Command.RequestKeyframe, parse("""{"op":"request_keyframe"}"""))
        assertEquals(Command.SetBlackout(false), parse("""{"op":"set_blackout","enabled":false}"""))
        assertEquals(Command.SetMicrophone(true), parse("""{"op":"set_microphone","enabled":true}"""))
        assertThrows(IllegalArgumentException::class.java) {
            parse("""{"op":"set_format","width":1920,"height":1080,"fps":30.5,"bitrate_kbps":6000}""")
        }
    }

    @Test fun serializesServerControlsAsUtf8() {
        val capabilities = Protocol.capabilities(
            listOf(CameraCapability("3", "back", "Téléphoto", 8f, true,
                supportedFormats = listOf(StreamFormat(1280, 720, 60, 5000)))),
            "3", StreamFormat(1280, 720, 60, 5000), 84,
        )
        val message = roundTripJson(capabilities)
        assertEquals("capabilities", message.getString("op"))
        assertEquals("3", message.getString("active_camera_id"))
        assertEquals(84, message.getInt("battery_pct"))
        assertEquals(5000, message.getInt("bitrate_kbps"))
        assertTrue(message.getBoolean("microphone"))
        assertEquals("Téléphoto", message.getJSONArray("cameras").getJSONObject(0).getString("label"))
        val mode = message.getJSONArray("cameras").getJSONObject(0)
            .getJSONArray("supported_formats").getJSONArray(0)
        assertEquals(listOf(1280, 720, 60), (0 until mode.length()).map { mode.getInt(it) })
        val status = roundTripJson(Protocol.status(false, "Torch unavailable"))
        assertEquals("status", status.getString("op"))
        assertFalse(status.getBoolean("ok"))
        assertEquals("Torch unavailable", status.getString("message"))
        val microphone = roundTripJson(Protocol.microphoneStatus(true))
        assertEquals("microphone_status", microphone.getString("op"))
        assertEquals(true, microphone.getBoolean("enabled"))
        assertFalse(microphone.has("message"))
        val stopped = roundTripJson(Protocol.microphoneStatus(false, "Allow microphone access"))
        assertEquals(false, stopped.getBoolean("enabled"))
        assertEquals("Allow microphone access", stopped.getString("message"))
    }

    private fun parse(json: String) = Protocol.parseControl(
        Protocol.Frame(Protocol.CONTROL, 0, json.toByteArray(Charsets.UTF_8)),
    )

    private fun encode(frame: Protocol.Frame) = ByteArrayOutputStream().apply {
        Protocol.write(this, frame)
    }.toByteArray()

    private fun roundTripJson(value: JSONObject): JSONObject {
        val frame = checkNotNull(Protocol.read(encode(Protocol.json(value)).inputStream()))
        assertEquals(Protocol.CONTROL, frame.type)
        return JSONObject(frame.payload.toString(Charsets.UTF_8))
    }
}
