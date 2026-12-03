package com.feathercam

import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaCodecList
import android.media.MediaFormat
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.SystemClock
import android.view.Surface
import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer

internal class VideoEncoder(
    private val handler: Handler,
    private val onFrame: (Protocol.Frame) -> Unit,
    private val onFrameDropped: () -> Unit,
    private val onError: (Exception) -> Unit,
) {
    private var codec: MediaCodec? = null
    private var input: Surface? = null
    private var config: ByteArray? = null
    private var sps: ByteArray? = null
    private var pps: ByteArray? = null
    private var nalLengthSize: Int? = null
    private var lastDropReport = -1_000L
    var backend: String? = null
        private set

    fun start(format: StreamFormat): Surface {
        val mime = MediaFormat.MIMETYPE_VIDEO_AVC
        val allEncoders = MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos.filter { info ->
            if (!info.isEncoder || mime !in info.supportedTypes) return@filter false
            val capabilities = runCatching { info.getCapabilitiesForType(mime) }.getOrNull() ?: return@filter false
            val hasSurface = capabilities.colorFormats.contains(
                MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface,
            )
            if (!hasSurface) return@filter false
            val videoCaps = capabilities.videoCapabilities ?: return@filter true
            videoCaps.areSizeAndRateSupported(format.width, format.height, format.fps.toDouble()) ||
                videoCaps.isSizeSupported(format.width, format.height)
        }.sortedByDescending { it.isHardware() }

        for (candidate in allEncoders) {
            val capabilities = runCatching { candidate.getCapabilitiesForType(mime) }.getOrNull() ?: continue
            var failure: Exception? = null
            for (settings in candidateFormats(mime, format, capabilities)) {
                try {
                    return open(candidate.name, settings)
                } catch (error: Exception) {
                    failure = error
                }
            }
            Diagnostics.record("H.264 encoder rejected the requested format (${candidate.name})", failure)
        }

        // Last-resort fallback using Android's default AVC encoder with minimal required keys.
        try {
            return openDefault(mime, baseFormat(mime, format))
        } catch (error: Exception) {
            throw IllegalStateException(
                "No H.264 encoder supports ${format.width}×${format.height} at ${format.fps} fps" +
                    (error.message?.let { ": $it" } ?: ""),
                error,
            )
        }
    }

    private fun baseFormat(mime: String, format: StreamFormat): MediaFormat =
        MediaFormat.createVideoFormat(mime, format.width, format.height).apply {
            setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface)
            setInteger(MediaFormat.KEY_BIT_RATE, format.bitrateKbps * 1_000)
            setInteger(MediaFormat.KEY_FRAME_RATE, format.fps)
            setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 1)
        }

    private fun candidateFormats(
        mime: String,
        format: StreamFormat,
        capabilities: MediaCodecInfo.CodecCapabilities,
    ): List<MediaFormat> {
        val supportsCbr = capabilities.encoderCapabilities?.isBitrateModeSupported(
            MediaCodecInfo.EncoderCapabilities.BITRATE_MODE_CBR,
        ) == true
        val baselineLevel = capabilities.profileLevels
            .filter {
                it.profile == MediaCodecInfo.CodecProfileLevel.AVCProfileBaseline ||
                    (Build.VERSION.SDK_INT >= 27 &&
                        it.profile == MediaCodecInfo.CodecProfileLevel.AVCProfileConstrainedBaseline)
            }
            .maxByOrNull { it.level }

        fun build(
            withLowLatency: Boolean,
            withProfile: Boolean,
            withCbr: Boolean,
            withZeroBFrames: Boolean,
        ): MediaFormat = baseFormat(mime, format).apply {
            if (withCbr && supportsCbr) {
                setInteger(MediaFormat.KEY_BITRATE_MODE, MediaCodecInfo.EncoderCapabilities.BITRATE_MODE_CBR)
            }
            if (withProfile && baselineLevel != null) {
                setInteger(MediaFormat.KEY_PROFILE, baselineLevel.profile)
                setInteger(MediaFormat.KEY_LEVEL, baselineLevel.level)
            }
            if (withZeroBFrames && Build.VERSION.SDK_INT >= 29) {
                setInteger(MediaFormat.KEY_MAX_B_FRAMES, 0)
            }
            if (withLowLatency) {
                setInteger(MediaFormat.KEY_LATENCY, 1)
                if (Build.VERSION.SDK_INT >= 30) {
                    setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
                }
            }
        }

        return listOf(
            build(withLowLatency = true, withProfile = true, withCbr = true, withZeroBFrames = true),
            build(withLowLatency = false, withProfile = true, withCbr = true, withZeroBFrames = true),
            build(withLowLatency = false, withProfile = false, withCbr = true, withZeroBFrames = true),
            build(withLowLatency = false, withProfile = false, withCbr = false, withZeroBFrames = true),
            build(withLowLatency = false, withProfile = false, withCbr = false, withZeroBFrames = false),
        )
    }

    private fun open(name: String, settings: MediaFormat): Surface =
        configureAndStart(MediaCodec.createByCodecName(name), settings)

    private fun openDefault(mime: String, settings: MediaFormat): Surface =
        configureAndStart(MediaCodec.createEncoderByType(mime), settings)

    private fun configureAndStart(instance: MediaCodec, settings: MediaFormat): Surface {
        codec = instance
        try {
            instance.setCallback(callback, handler)
            instance.configure(settings, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
            val surface = instance.createInputSurface()
            input = surface
            instance.start()
            backend = runCatching { instance.name }.getOrNull()
            Diagnostics.record("H.264 encoder started (${backend ?: "Android AVC"})")
            return surface
        } catch (error: Exception) {
            close()
            throw error
        }
    }

    fun requestSyncFrame() {
        checkNotNull(codec) { "Encoder is not ready" }.setParameters(Bundle().apply {
            putInt(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0)
        })
    }

    fun close() {
        val instance = codec
        codec = null
        backend = null
        runCatching { instance?.stop() }
        runCatching { instance?.release() }
        runCatching { input?.release() }
        input = null
        config = null
        sps = null
        pps = null
        nalLengthSize = null
        lastDropReport = -1_000L
    }

    private val callback = object : MediaCodec.Callback() {
        override fun onInputBufferAvailable(codec: MediaCodec, index: Int) = Unit

        override fun onOutputFormatChanged(codec: MediaCodec, format: MediaFormat) {
            if (codec !== this@VideoEncoder.codec) return
            try {
                val sets = ByteArrayOutputStream()
                for (key in listOf("csd-0", "csd-1")) {
                    format.getByteBuffer(key)?.let { sets.write(parameterSets(it.copyRemaining())) }
                }
                updateConfig(sets.toByteArray())
            } catch (error: Exception) {
                reportDrop(error)
            }
        }

        override fun onOutputBufferAvailable(codec: MediaCodec, index: Int, info: MediaCodec.BufferInfo) {
            if (codec !== this@VideoEncoder.codec) return
            try {
                if (info.size == 0) return
                require(info.size in 1..Protocol.MAX_PAYLOAD) { "Encoded frame exceeds the protocol limit" }
                val buffer = codec.getOutputBuffer(index) ?: return
                buffer.position(info.offset)
                buffer.limit(info.offset + info.size)
                val bytes = buffer.copyRemaining()
                if (info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG != 0) {
                    updateConfig(parameterSets(bytes))
                } else {
                    val type = if (info.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME != 0) {
                        Protocol.IDR
                    } else {
                        Protocol.DELTA
                    }
                    val payload = annexB(bytes, nalLengthSize)
                    require(payload.size <= Protocol.MAX_PAYLOAD) { "Encoded frame exceeds the protocol limit" }
                    if (type == Protocol.IDR) updateConfig(payload)
                    onFrame(Protocol.Frame(type, Protocol.now(), payload))
                }
            } catch (error: Exception) {
                if (error is MediaCodec.CodecException && !error.isTransient) {
                    handler.post { if (codec === this@VideoEncoder.codec) onError(error) }
                } else {
                    reportDrop(error)
                }
            } finally {
                runCatching { codec.releaseOutputBuffer(index, false) }
            }
        }

        override fun onError(codec: MediaCodec, error: MediaCodec.CodecException) {
            if (codec === this@VideoEncoder.codec) onError(error)
        }
    }

    private fun reportDrop(error: Exception) {
        val now = SystemClock.elapsedRealtime()
        if (now - lastDropReport >= 1_000L) {
            lastDropReport = now
            Diagnostics.record("Dropped invalid or unavailable H.264 output", error)
        }
        onFrameDropped()
    }

    private fun updateConfig(bytes: ByteArray) {
        val sequences = ByteArrayOutputStream()
        val pictures = ByteArrayOutputStream()
        var start = findStartCode(bytes, 0)
        while (start >= 0) {
            val nal = start + if (bytes[start + 2] == 1.toByte()) 3 else 4
            val next = findStartCode(bytes, nal)
            if (nal < bytes.size) {
                val output = when (bytes[nal].toInt() and 31) {
                    7 -> sequences
                    8 -> pictures
                    else -> null
                }
                output?.write(START_CODE)
                output?.write(bytes, nal, (if (next < 0) bytes.size else next) - nal)
            }
            start = next
        }
        if (sequences.size() == 0 && pictures.size() == 0) return
        if (sequences.size() > 0) sps = sequences.toByteArray()
        if (pictures.size() > 0) pps = pictures.toByteArray()
        val sequence = sps ?: return
        val picture = pps ?: return
        if (sequence.size + picture.size > Protocol.MAX_PAYLOAD) return
        val payload = sequence + picture
        if (config?.contentEquals(payload) == true) return
        config = payload
        onFrame(Protocol.Frame(Protocol.CONFIG, Protocol.now(), payload))
    }

    private fun findStartCode(bytes: ByteArray, offset: Int): Int {
        for (i in offset until bytes.size - 2) {
            if (bytes[i] != 0.toByte() || bytes[i + 1] != 0.toByte()) continue
            if (bytes[i + 2] == 1.toByte() ||
                (i + 3 < bytes.size && bytes[i + 2] == 0.toByte() && bytes[i + 3] == 1.toByte())
            ) return i
        }
        return -1
    }

    private fun parameterSets(bytes: ByteArray): ByteArray {
        if (bytes.size < 7 || bytes[0] != 1.toByte() || bytes[4].toInt() and 0xfc != 0xfc) {
            return annexB(bytes)
        }
        val buffer = ByteBuffer.wrap(bytes)
        nalLengthSize = (bytes[4].toInt() and 3) + 1
        buffer.position(5)
        val out = ByteArrayOutputStream()
        repeat(buffer.get().toInt() and 31) { copyParameterSet(buffer, out) }
        repeat(buffer.get().toInt() and 255) { copyParameterSet(buffer, out) }
        return out.toByteArray()
    }

    private fun copyParameterSet(input: ByteBuffer, output: ByteArrayOutputStream) {
        val length = input.short.toInt() and 0xffff
        require(length in 1..input.remaining()) { "Invalid H.264 parameter set" }
        output.write(START_CODE)
        output.write(ByteArray(length).also { input.get(it) })
    }

    private fun ByteBuffer.copyRemaining() = ByteArray(remaining()).also { get(it) }

    private fun MediaCodecInfo.isHardware(): Boolean =
        if (Build.VERSION.SDK_INT >= 29) isHardwareAccelerated
        else !name.startsWith("OMX.google.", ignoreCase = true) &&
            !name.startsWith("c2.android.", ignoreCase = true) &&
            !name.startsWith("c2.google.", ignoreCase = true) &&
            !name.startsWith("OMX.ffmpeg.", ignoreCase = true) &&
            ".sw." !in name.lowercase()

    private companion object {
        val START_CODE = byteArrayOf(0, 0, 0, 1)

        fun annexB(bytes: ByteArray, knownLengthSize: Int? = null): ByteArray {
            if (bytes.isEmpty()) return bytes
            if (knownLengthSize != null) lengthPrefixed(bytes, knownLengthSize)?.let { return it }
            if (bytes.size >= 4 && bytes[0] == 0.toByte() && bytes[1] == 0.toByte() &&
                bytes[2] == 0.toByte() && bytes[3] == 1.toByte()
            ) return bytes
            lengthPrefixed(bytes, 4)?.let { return it }
            if (bytes.size >= 3 && bytes[0] == 0.toByte() && bytes[1] == 0.toByte() &&
                bytes[2] == 1.toByte()
            ) return bytes
            return START_CODE + bytes
        }

        fun lengthPrefixed(bytes: ByteArray, lengthSize: Int): ByteArray? {
            val output = ByteArrayOutputStream(bytes.size)
            var offset = 0
            while (offset < bytes.size) {
                if (bytes.size - offset < lengthSize) return null
                var length = 0
                repeat(lengthSize) { length = (length shl 8) or (bytes[offset++].toInt() and 255) }
                if (length !in 1..(bytes.size - offset)) return null
                val header = bytes[offset].toInt()
                if (header and 128 != 0 || (header and 31) !in 1..23) return null
                output.write(START_CODE)
                output.write(bytes, offset, length)
                offset += length
            }
            return output.toByteArray()
        }
    }
}
