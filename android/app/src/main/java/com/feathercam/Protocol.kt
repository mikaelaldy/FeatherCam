package com.feathercam

import org.json.JSONArray
import org.json.JSONObject
import org.json.JSONTokener
import java.io.EOFException
import java.io.InputStream
import java.io.OutputStream
import java.net.ProtocolException
import java.nio.ByteBuffer

internal object Protocol {
    const val PORT = 47470
    const val HEADER_SIZE = 9
    const val MAX_PAYLOAD = 4 * 1024 * 1024
    const val CONFIG = 0x01
    const val IDR = 0x02
    const val DELTA = 0x03
    const val CONTROL = 0x04
    const val HEARTBEAT = 0x05
    const val AUDIO = 0x06
    private const val UINT_MASK = 0xffff_ffffL

    data class Frame(val type: Int, val timestampMs: Long, val payload: ByteArray)

    fun read(input: InputStream): Frame? {
        val type = input.read()
        if (type == -1) return null
        val header = ByteBuffer.wrap(readExactly(input, HEADER_SIZE - 1))
        val size = header.int
        if (size !in 0..MAX_PAYLOAD) throw ProtocolException("Payload exceeds 4 MiB")
        val timestamp = header.int.toLong() and UINT_MASK
        return Frame(type, timestamp, readExactly(input, size))
    }

    fun write(output: OutputStream, frame: Frame) {
        require(frame.type in 0..255)
        require(frame.timestampMs in 0..UINT_MASK)
        require(frame.payload.size <= MAX_PAYLOAD) { "Payload exceeds 4 MiB" }
        val header = ByteBuffer.allocate(HEADER_SIZE)
            .put(frame.type.toByte())
            .putInt(frame.payload.size)
            .putInt(frame.timestampMs.toInt())
        output.write(header.array())
        output.write(frame.payload)
    }

    fun now() = (System.nanoTime() / 1_000_000L) and UINT_MASK

    fun pong(ping: Frame): Frame {
        require(ping.type == HEARTBEAT)
        return Frame(HEARTBEAT, ping.timestampMs, ping.payload)
    }

    fun json(message: JSONObject) = Frame(CONTROL, now(), message.toString().toByteArray(Charsets.UTF_8))

    fun status(ok: Boolean, message: String): JSONObject = JSONObject()
        .put("op", "status").put("ok", ok).put("message", message)

    fun microphoneStatus(enabled: Boolean, message: String? = null): JSONObject = JSONObject()
        .put("op", "microphone_status").put("enabled", enabled)
        .apply { if (message != null) put("message", message) }

    fun capabilities(
        cameras: List<CameraCapability>,
        cameraId: String,
        format: StreamFormat,
        batteryPct: Int,
        outputRotation: Int? = null,
        microphone: Boolean = true,
    ): JSONObject = JSONObject()
        .put("op", "capabilities")
        .put("cameras", JSONArray(cameras.map { camera ->
            JSONObject()
                .put("id", camera.id)
                .put("facing", camera.facing)
                .put("label", camera.label)
                .put("max_zoom", (camera.maxZoom.takeIf { it.isFinite() && it >= 1f } ?: 1f).toDouble())
                .put("has_torch", camera.hasTorch)
                .put("has_focus_lock", camera.hasFocusLock)
                .put("has_exposure_lock", camera.hasExposureLock)
                .put("exposure_range", JSONArray(listOf(camera.exposureRange?.lower ?: 0, camera.exposureRange?.upper ?: 0)))
                .put("supported_formats", camera.supportedFormats?.let { formats ->
                    JSONArray(formats.map { JSONArray(listOf(it.width, it.height, it.fps)) })
                })
        }))
        .put("active_camera_id", cameraId)
        .put("width", format.width)
        .put("height", format.height)
        .put("fps", format.fps)
        .put("bitrate_kbps", format.bitrateKbps)
        .put("battery_pct", batteryPct)
        .put("output_rotation", outputRotation)
        .put("microphone", microphone)

    fun parseControl(frame: Frame): Command {
        require(frame.type == CONTROL)
        val tokenizer = JSONTokener(Charsets.UTF_8.newDecoder().decode(ByteBuffer.wrap(frame.payload)).toString())
        val body = tokenizer.nextValue() as? JSONObject ?: throw IllegalArgumentException("Expected a JSON object")
        require(tokenizer.nextClean() == '\u0000') { "Unexpected data after the JSON object" }
        return when (val op = body.field<String>("op")) {
            "get_capabilities" -> Command.GetCapabilities
            "set_camera" -> Command.SetCamera(body.field("camera_id"))
            "set_format" -> Command.SetFormat(StreamFormat(
                body.integer("width"), body.integer("height"),
                body.integer("fps"), body.integer("bitrate_kbps"),
            ))
            "set_control" -> Command.SetControl(CameraControls(
                afLock = if (body.isNull("af_lock")) null else body.field("af_lock"),
                aeLock = if (body.isNull("ae_lock")) null else body.field("ae_lock"),
                evComp = if (body.isNull("ev_comp")) null else body.integer("ev_comp"),
                zoom = if (body.isNull("zoom")) null else body.field<Number>("zoom").toFloat()
                    .also { require(it.isFinite() && it > 0f) { "Invalid zoom" } },
                torch = if (body.isNull("torch")) null else body.field("torch"),
            ))
            "request_keyframe" -> Command.RequestKeyframe
            "set_blackout" -> Command.SetBlackout(body.field("enabled"))
            "set_microphone" -> Command.SetMicrophone(body.field("enabled"))
            else -> throw IllegalArgumentException("Unknown control operation: $op")
        }
    }

    private inline fun <reified T> JSONObject.field(key: String): T =
        opt(key) as? T ?: throw IllegalArgumentException("Invalid or missing $key")

    private fun JSONObject.integer(key: String): Int {
        val value = field<Number>(key)
        val integer = value.toInt()
        require(value.toDouble() == integer.toDouble()) { "Invalid $key" }
        return integer
    }

    private fun readExactly(input: InputStream, size: Int): ByteArray {
        val bytes = ByteArray(size)
        var offset = 0
        while (offset < size) {
            val count = input.read(bytes, offset, size - offset)
            if (count < 0) throw EOFException("Truncated FeatherCam frame")
            if (count == 0) {
                val byte = input.read()
                if (byte < 0) throw EOFException("Truncated FeatherCam frame")
                bytes[offset++] = byte.toByte()
            } else {
                offset += count
            }
        }
        return bytes
    }
}

internal sealed interface Command {
    data object GetCapabilities : Command
    data class SetCamera(val cameraId: String) : Command
    data class SetFormat(val format: StreamFormat) : Command
    data class SetControl(val controls: CameraControls) : Command
    data object RequestKeyframe : Command
    data class SetBlackout(val enabled: Boolean) : Command
    data class SetMicrophone(val enabled: Boolean) : Command
}

internal data class StreamFormat(val width: Int, val height: Int, val fps: Int, val bitrateKbps: Int) {
    init {
        require(width in 2..4096 && width % 2 == 0 && height in 2..4096 && height % 2 == 0) {
            "Invalid video dimensions"
        }
        require(fps in 1..60) { "FPS must be between 1 and 60" }
        require(bitrateKbps in 1..50_000) { "Invalid bitrate" }
    }
}

internal data class CameraControls(
    val afLock: Boolean? = null,
    val aeLock: Boolean? = null,
    val evComp: Int? = null,
    val zoom: Float? = null,
    val torch: Boolean? = null,
) {
    fun with(changes: CameraControls) = CameraControls(
        changes.afLock ?: afLock, changes.aeLock ?: aeLock, changes.evComp ?: evComp,
        changes.zoom ?: zoom, changes.torch ?: torch,
    )
}

internal data class CameraCapability(
    val id: String,
    val facing: String,
    val label: String,
    val maxZoom: Float,
    val hasTorch: Boolean,
    val hasFocusLock: Boolean = false,
    val hasExposureLock: Boolean = false,
    val exposureRange: android.util.Range<Int>? = null,
    val supportedFormats: List<StreamFormat>? = null,
)
