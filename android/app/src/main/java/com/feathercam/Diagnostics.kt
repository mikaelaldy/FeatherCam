package com.feathercam

import java.time.Instant

internal object Diagnostics {
    private const val CAPACITY = 120
    private val events = ArrayDeque<String>()

    @Synchronized
    fun record(message: String, error: Throwable? = null) {
        if (events.size == CAPACITY) events.removeFirst()
        val detail = error?.let { " (${it.javaClass.simpleName}: ${it.message.orEmpty()})" }.orEmpty()
        events.addLast("${Instant.now()}  ${(message + detail).take(1024)}")
    }

    @Synchronized
    fun recent(): List<String> = events.toList()
}
