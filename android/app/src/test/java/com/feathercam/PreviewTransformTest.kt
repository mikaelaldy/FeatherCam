package com.feathercam

import kotlin.math.hypot
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class PreviewTransformTest {
    @Test
    fun mapsSensorAndDisplayOrientationToClockwiseOutputRotation() {
        for ((display, expected) in listOf(0 to 90, 90 to 0, 180 to 270, 270 to 180)) {
            assertEquals(expected, outputRotation(90, display, frontFacing = false))
            assertEquals(expected, outputRotation(270, display, frontFacing = true))
        }
        assertEquals(0, outputRotation(0, 0, frontFacing = false))
    }

    @Test
    fun portraitKeepsBothLensesUprightAndCropsWidth() {
        assertCrop(360, 720, 0, listOf(
            Point(-22.5f, 0f), Point(382.5f, 0f), Point(382.5f, 720f), Point(-22.5f, 720f),
        ))
    }

    @Test
    fun shorterPortraitViewfinderCropsHeight() {
        assertCrop(360, 600, 0, listOf(
            Point(0f, -20f), Point(360f, -20f), Point(360f, 620f), Point(0f, 620f),
        ))
    }

    @Test
    fun upsideDownPortraitCompensatesForHalfTurn() {
        assertCrop(360, 720, 180, listOf(
            Point(382.5f, 720f), Point(-22.5f, 720f), Point(-22.5f, 0f), Point(382.5f, 0f),
        ))
    }

    @Test
    fun landscapeAtRotation90CompensatesWithNegativeQuarterTurn() {
        assertCrop(720, 360, -90, listOf(
            Point(0f, 382.5f), Point(0f, -22.5f), Point(720f, -22.5f), Point(720f, 382.5f),
        ))
    }

    @Test
    fun landscapeAtRotation270CompensatesWithPositiveQuarterTurn() {
        assertCrop(720, 360, 90, listOf(
            Point(720f, -22.5f), Point(720f, 382.5f), Point(0f, 382.5f), Point(0f, -22.5f),
        ))
    }

    @Test
    fun naturalLandscapeSensorKeepsItsBufferDimensions() {
        val matrix = previewTransform(960, 540, 1920, 1080, 0, 0)
        assertEquals(Point(0f, 0f), matrix.map(0f, 0f))
        assertEquals(Point(960f, 540f), matrix.map(960f, 540f))
    }

    private fun assertCrop(viewWidth: Int, viewHeight: Int, displayDegrees: Int, expected: List<Point>) {
        val width = viewWidth.toFloat()
        val height = viewHeight.toFloat()
        for (sensorOrientation in listOf(270, 90)) {
            val matrix = previewTransform(viewWidth, viewHeight, 1920, 1080, sensorOrientation, displayDegrees)
            val corners = listOf(matrix.map(0f, 0f), matrix.map(width, 0f), matrix.map(width, height), matrix.map(0f, height))
            for ((actual, target) in corners.zip(expected)) {
                assertEquals(target.x, actual.x, TOLERANCE)
                assertEquals(target.y, actual.y, TOLERANCE)
            }

            val (topLeft, topRight, _, bottomLeft) = corners
            val widthScale = hypot(topRight.x - topLeft.x, topRight.y - topLeft.y) / 1080f
            val heightScale = hypot(bottomLeft.x - topLeft.x, bottomLeft.y - topLeft.y) / 1920f
            assertEquals(widthScale, heightScale, TOLERANCE)
            assertTrue(matrix[0] * matrix[4] - matrix[1] * matrix[3] > 0f)

            val left = corners.minOf { it.x }
            val right = corners.maxOf { it.x }
            val top = corners.minOf { it.y }
            val bottom = corners.maxOf { it.y }
            assertTrue(left <= TOLERANCE && right >= width - TOLERANCE)
            assertTrue(top <= TOLERANCE && bottom >= height - TOLERANCE)
            assertEquals(0f, left + right - width, TOLERANCE)
            assertEquals(0f, top + bottom - height, TOLERANCE)
            assertEquals(0f, minOf(right - left - width, bottom - top - height), TOLERANCE)
        }
    }

    private fun FloatArray.map(x: Float, y: Float): Point {
        val w = this[6] * x + this[7] * y + this[8]
        return Point(
            (this[0] * x + this[1] * y + this[2]) / w,
            (this[3] * x + this[4] * y + this[5]) / w,
        )
    }

    private data class Point(val x: Float, val y: Float)

    private companion object {
        const val TOLERANCE = 0.0001f
    }
}
