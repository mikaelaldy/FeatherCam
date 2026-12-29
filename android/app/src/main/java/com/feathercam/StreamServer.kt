package com.feathercam

import java.io.BufferedInputStream
import java.io.BufferedOutputStream
import java.io.IOException
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.concurrent.Semaphore
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.thread
import kotlin.concurrent.withLock

internal class StreamServer(
    private val capabilities: () -> Protocol.Frame?,
    private val onConnectionChanged: () -> Unit,
    private val onCommand: (Peer, Command) -> Boolean,
    private val onError: (IOException) -> Unit,
) {
    private val lock = Any()
    private var listener: ServerSocket? = null
    private var peer: Peer? = null
    private var config: Protocol.Frame? = null

    val connected: Boolean get() = synchronized(lock) { peer != null }

    fun start(port: Int = Protocol.PORT): Int {
        val server = ServerSocket()
        try {
            server.reuseAddress = true
            server.bind(InetSocketAddress(port))
            synchronized(lock) {
                check(listener == null) { "Server is already running" }
                listener = server
            }
        } catch (error: Exception) {
            server.close()
            throw error
        }
        val localPort = server.localPort
        thread(name = "FeatherCam accept", isDaemon = true) {
            try {
                while (!server.isClosed) accept(server, server.accept())
            } catch (error: IOException) {
                if (!server.isClosed) onError(error)
            }
        }
        return localPort
    }

    private fun accept(server: ServerSocket, socket: Socket) {
        try {
            socket.tcpNoDelay = true
            socket.sendBufferSize = 256 * 1024
            socket.keepAlive = true
            socket.soTimeout = 15_000
        } catch (error: IOException) {
            Diagnostics.record("Could not configure desktop socket", error)
            runCatching { socket.close() }
            return
        }
        val client = Peer(socket)
        val previous = synchronized(lock) {
            if (listener !== server) {
                client.close()
                return
            }
            val displaced = peer
            peer = client
            runCatching(capabilities).onFailure {
                Diagnostics.record("Could not prepare initial capabilities", it)
            }.getOrNull()?.let(client::offerPriority)
            client.resetVideo(config)
            displaced
        }
        previous?.close()
        Diagnostics.record(if (previous == null) "Desktop socket connected" else "Desktop socket replaced")
        onConnectionChanged()
        thread(name = "FeatherCam receive", isDaemon = true) { read(client) }
        thread(name = "FeatherCam send", isDaemon = true) { write(client) }
    }

    fun isCurrent(client: Peer): Boolean = synchronized(lock) { peer === client }

    fun send(frame: Protocol.Frame) {
        val client = synchronized(lock) { peer }
        client?.offerPriority(frame)
    }

    fun sendAudio(frame: Protocol.Frame) {
        val client = synchronized(lock) { peer }
        client?.offerAudio(frame)
    }

    fun publish(frame: Protocol.Frame): Boolean = synchronized(lock) {
        if (frame.type == Protocol.CONFIG) {
            config = frame
            peer?.resetVideo(frame)
            false
        } else {
            peer?.offerVideo(frame) ?: false
        }
    }

    fun resetVideo() = synchronized(lock) {
        config = null
        peer?.resetVideo(null)
    }

    fun resendConfig() = synchronized(lock) { peer?.resetVideo(config) }

    fun close() {
        synchronized(lock) {
            runCatching { listener?.close() }
            listener = null
            peer?.close()
            peer = null
            config = null
        }
    }

    private fun read(client: Peer) {
        runPeer(client) {
            val input = BufferedInputStream(client.socket.getInputStream())
            while (true) {
                val frame = Protocol.read(input) ?: throw IOException("Desktop closed the connection")
                when (frame.type) {
                    Protocol.HEARTBEAT -> client.offerPriority(Protocol.pong(frame))
                    Protocol.CONTROL -> {
                        val command = try {
                            Protocol.parseControl(frame)
                        } catch (error: Exception) {
                            Diagnostics.record("Invalid desktop control", error)
                            client.offerPriority(Protocol.json(Protocol.status(false, "Invalid control. ${error.message.orEmpty().take(300)}")))
                            continue
                        }
                        if (!client.pendingCommands.tryAcquire()) throw IOException("Too many queued controls")
                        val posted = try {
                            onCommand(client, command)
                        } catch (error: RuntimeException) {
                            client.pendingCommands.release()
                            Diagnostics.record("Could not dispatch desktop control", error)
                            client.offerPriority(Protocol.json(Protocol.status(false, "Could not apply phone control")))
                            continue
                        }
                        if (!posted) {
                            client.pendingCommands.release()
                            throw IOException("Camera service is stopping")
                        }
                    }
                    else -> throw IOException("Unexpected message type ${frame.type}")
                }
            }
        }
    }

    private fun write(client: Peer) {
        runPeer(client) {
            val output = BufferedOutputStream(client.socket.getOutputStream(), 64 * 1024)
            while (true) {
                val frame = client.take() ?: break
                Protocol.write(output, frame)
                output.flush()
            }
        }
    }

    private inline fun runPeer(client: Peer, action: () -> Unit) {
        try {
            action()
        } catch (error: Exception) {
            if (isCurrent(client)) Diagnostics.record("Desktop socket disconnected", error)
        } finally {
            client.close()
            val removed = synchronized(lock) {
                if (peer !== client) false else {
                    peer = null
                    true
                }
            }
            if (removed) onConnectionChanged()
        }
    }

    internal class Peer(val socket: Socket) {
        val pendingCommands = Semaphore(24)
        private val lock = ReentrantLock()
        private val available = lock.newCondition()
        private val heartbeats = ArrayDeque<Protocol.Frame>()
        private val controls = ArrayDeque<Protocol.Frame>()
        private val audio = ArrayDeque<Protocol.Frame>()
        private val video = ArrayDeque<Protocol.Frame>()
        private var priorityBytes = 0
        private var config: Protocol.Frame? = null
        private var waitingForIdr = true
        private var closed = false

        fun offerPriority(frame: Protocol.Frame) {
            val overflow = lock.withLock {
                if (closed) return
                if (heartbeats.size + controls.size >= 32 ||
                    priorityBytes + frame.payload.size > Protocol.MAX_PAYLOAD + 64 * 1024
                ) true else {
                    val queue = if (frame.type == Protocol.HEARTBEAT) heartbeats else controls
                    queue.addLast(frame)
                    priorityBytes += frame.payload.size
                    available.signal()
                    false
                }
            }
            if (overflow) {
                Diagnostics.record("Closing desktop socket. Control queue is full.")
                close()
            }
        }

        fun resetVideo(frame: Protocol.Frame?) = lock.withLock {
            if (closed) return@withLock
            video.clear()
            waitingForIdr = true
            config = frame
            available.signal()
        }

        // Keep at most 80 ms of audio queued. Older chunks are dropped so live
        // speech never lags behind a congested video socket.
        fun offerAudio(frame: Protocol.Frame) = lock.withLock {
            if (closed) return@withLock
            if (audio.size >= AUDIO_QUEUE_LIMIT) audio.removeFirst()
            audio.addLast(frame)
            available.signal()
        }

        // Once a delta is dropped, later deltas are undecodable until the next IDR.
        fun offerVideo(frame: Protocol.Frame): Boolean = lock.withLock {
            if (closed || (waitingForIdr && frame.type != Protocol.IDR)) return false
            val overflow = video.size >= 3
            if (overflow) {
                video.clear()
                waitingForIdr = true
                if (frame.type != Protocol.IDR) return true
            }
            waitingForIdr = false
            video.addLast(frame)
            available.signal()
            false
        }

        fun take(): Protocol.Frame? = lock.withLock {
            while (!closed) {
                val priority = heartbeats.removeFirstOrNull() ?: controls.removeFirstOrNull()
                if (priority != null) {
                    priorityBytes -= priority.payload.size
                    return priority
                }
                config?.let {
                    config = null
                    return it
                }
                audio.removeFirstOrNull()?.let { return it }
                video.removeFirstOrNull()?.let { return it }
                available.await()
            }
            null
        }

        fun close() {
            lock.withLock {
                if (closed) return
                closed = true
                heartbeats.clear()
                controls.clear()
                audio.clear()
                video.clear()
                config = null
                available.signalAll()
            }
            runCatching { socket.close() }
        }
    }

    private companion object {
        const val AUDIO_QUEUE_LIMIT = 4
    }
}
