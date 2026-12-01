package com.feathercam

import kotlin.math.abs

internal object LanQr {
    // An IPv4 address and port fit in the 32-byte payload of QR Version 2-L.
    const val SIZE = 25
    private const val DATA_BYTES = 34
    private const val PARITY_BYTES = 10

    fun encode(address: String): Array<BooleanArray> {
        val bytes = address.toByteArray(Charsets.UTF_8)
        require(bytes.size <= 32)
        val data = IntArray(DATA_BYTES)
        var nextBit = 0
        fun append(value: Int, count: Int) {
            for (shift in count - 1 downTo 0) {
                val bit = (value ushr shift) and 1
                data[nextBit / 8] = data[nextBit / 8] or (bit shl (7 - nextBit % 8))
                nextBit++
            }
        }
        append(4, 4)
        append(bytes.size, 8)
        for (byte in bytes) append(byte.toInt() and 255, 8)
        append(0, 4)
        var pad = 0xec
        while (nextBit < DATA_BYTES * 8) {
            append(pad, 8)
            pad = pad xor (0xec xor 0x11)
        }
        val codewords = data + errorCorrection(data)
        val modules = Array(SIZE) { BooleanArray(SIZE) }
        val fixed = Array(SIZE) { BooleanArray(SIZE) }
        fun put(x: Int, y: Int, black: Boolean) {
            if (x in 0 until SIZE && y in 0 until SIZE) {
                modules[y][x] = black
                fixed[y][x] = true
            }
        }

        for (i in 8 until SIZE - 8) {
            put(i, 6, i % 2 == 0)
            put(6, i, i % 2 == 0)
        }
        for ((cx, cy) in listOf(3 to 3, SIZE - 4 to 3, 3 to SIZE - 4)) {
            for (dy in -4..4) for (dx in -4..4) {
                val distance = maxOf(abs(dx), abs(dy))
                put(cx + dx, cy + dy, distance != 2 && distance != 4)
            }
        }
        for (dy in -2..2) for (dx in -2..2) {
            put(18 + dx, 18 + dy, maxOf(abs(dx), abs(dy)) != 1)
        }

        // BCH-protected format bits for correction level L and mask 0.
        fun formatBit(index: Int) = (0x77c4 ushr index) and 1 != 0
        for (i in 0..5) put(8, i, formatBit(i))
        put(8, 7, formatBit(6))
        put(8, 8, formatBit(7))
        put(7, 8, formatBit(8))
        for (i in 9..14) put(14 - i, 8, formatBit(i))
        for (i in 0..7) put(SIZE - 1 - i, 8, formatBit(i))
        for (i in 8..14) put(8, SIZE - 15 + i, formatBit(i))
        put(8, SIZE - 8, true)

        nextBit = 0
        var right = SIZE - 1
        while (right >= 1) {
            if (right == 6) right--
            val upward = (right + 1) and 2 == 0
            for (offset in 0 until SIZE) {
                val y = if (upward) SIZE - 1 - offset else offset
                for (x in right downTo right - 1) {
                    if (fixed[y][x]) continue
                    val bit = nextBit < codewords.size * 8 &&
                        (codewords[nextBit / 8] ushr (7 - nextBit % 8)) and 1 != 0
                    modules[y][x] = bit xor ((x + y) % 2 == 0)
                    nextBit++
                }
            }
            right -= 2
        }
        return modules
    }

    private fun errorCorrection(data: IntArray): IntArray {
        var generator = intArrayOf(1)
        var root = 1
        repeat(PARITY_BYTES) {
            val next = IntArray(generator.size + 1)
            for (i in generator.indices) {
                next[i] = next[i] xor generator[i]
                next[i + 1] = next[i + 1] xor multiply(generator[i], root)
            }
            generator = next
            root = multiply(root, 2)
        }
        val remainder = data + IntArray(PARITY_BYTES)
        for (i in data.indices) {
            val lead = remainder[i]
            for (j in generator.indices) {
                remainder[i + j] = remainder[i + j] xor multiply(lead, generator[j])
            }
        }
        return remainder.copyOfRange(DATA_BYTES, remainder.size)
    }

    private fun multiply(left: Int, right: Int): Int {
        var product = 0
        var factor = left
        for (shift in 0..7) {
            if ((right ushr shift) and 1 != 0) product = product xor factor
            factor = factor shl 1
            if (factor and 0x100 != 0) factor = factor xor 0x11d
        }
        return product
    }
}
