package com.feathercam

import android.annotation.SuppressLint
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder

/**
 * Captures the phone microphone as raw PCM s16le mono at 48 kHz in 20 ms chunks.
 * Frames are handed to [onFrame] on the capture thread.
 */
internal class MicrophoneCapture(
    private val onFrame: (Protocol.Frame) -> Unit,
    private val onStopped: (Exception?) -> Unit,
) {
    private val lock = Any()
    private var record: AudioRecord? = null
    private var thread: Thread? = null
    @Volatile private var running = false

    val isRunning: Boolean get() = running

    /** Starts capture or throws with a user-readable message. */
    fun start() {
        synchronized(lock) {
            check(thread == null) { "The microphone is already on" }
            val minimum = AudioRecord.getMinBufferSize(
                SAMPLE_RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT,
            )
            check(minimum > 0) { "The phone microphone is unavailable" }
            @SuppressLint("MissingPermission")
            val input = AudioRecord(
                MediaRecorder.AudioSource.MIC,
                SAMPLE_RATE,
                AudioFormat.CHANNEL_IN_MONO,
                AudioFormat.ENCODING_PCM_16BIT,
                maxOf(minimum, FRAME_BYTES * 4),
            )
            if (input.state != AudioRecord.STATE_INITIALIZED) {
                input.release()
                throw IllegalStateException("Could not open the phone microphone")
            }
            running = true
            record = input
            thread = Thread({ capture(input) }, "FeatherCam microphone").apply {
                isDaemon = true
                start()
            }
        }
    }

    private fun capture(input: AudioRecord) {
        var failure: Exception? = null
        try {
            input.startRecording()
            if (input.recordingState != AudioRecord.RECORDSTATE_RECORDING) {
                throw IllegalStateException("The phone microphone did not start")
            }
            val buffer = ByteArray(FRAME_BYTES)
            while (running) {
                var offset = 0
                while (offset < buffer.size && running) {
                    val read = input.read(buffer, offset, buffer.size - offset)
                    if (read < 0) throw IllegalStateException("Microphone read failed ($read)")
                    if (read == 0) {
                        Thread.sleep(2)
                        continue
                    }
                    offset += read
                }
                if (offset == buffer.size && running) {
                    onFrame(Protocol.Frame(Protocol.AUDIO, Protocol.now(), buffer.copyOf()))
                }
            }
        } catch (error: Exception) {
            if (running) {
                failure = error
                Diagnostics.record("Phone microphone stopped", error)
            }
        } finally {
            running = false
            runCatching { input.stop() }
            input.release()
            synchronized(lock) {
                if (record === input) record = null
                thread = null
            }
            onStopped(failure)
        }
    }

    fun stop() {
        val current: Thread?
        synchronized(lock) {
            running = false
            record?.let { runCatching { it.stop() } }
            current = thread
        }
        if (current != null && current !== Thread.currentThread()) {
            runCatching { current.join(500) }
        }
    }

    private companion object {
        const val SAMPLE_RATE = 48_000
        const val CHUNK_MS = 20
        // 48 kHz mono s16le for 20 ms: 48 samples per ms, 2 bytes each.
        const val FRAME_BYTES = SAMPLE_RATE / 1000 * CHUNK_MS * 2
    }
}
