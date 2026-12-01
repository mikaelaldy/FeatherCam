package com.feathercam

import org.junit.Assert.assertEquals
import org.junit.Test
import java.security.MessageDigest

class LanQrTest {
    @Test fun matchesVersion2LowCorrectionByteModeReference() {
        // Reference matrix from Python qrcode in byte mode, with mask 0 and no border.
        val matrix = LanQr.encode("192.168.1.10:47470")
        val bytes = matrix.flatMap { row -> row.map { if (it) 1.toByte() else 0.toByte() } }.toByteArray()
        val digest = MessageDigest.getInstance("SHA-256").digest(bytes)
        val hex = digest.joinToString("") { "%02x".format(it) }
        assertEquals("fb3b1bd450ee6378306e0019f42b544b1d7d0ea36cef374614331574cd7043d3", hex)
    }
}
