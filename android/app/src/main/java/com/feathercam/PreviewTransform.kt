package com.feathercam

internal fun previewTransform(
    viewWidth: Int,
    viewHeight: Int,
    bufferWidth: Int,
    bufferHeight: Int,
    sensorOrientation: Int,
    displayDegrees: Int,
): FloatArray {
    // TextureView has already applied the sensor transform and stretched the upright buffer to the view.
    val sensorSideways = sensorOrientation % 180 != 0
    val naturalWidth = if (sensorSideways) bufferHeight.toFloat() else bufferWidth.toFloat()
    val naturalHeight = if (sensorSideways) bufferWidth.toFloat() else bufferHeight.toFloat()
    val fill = if (displayDegrees % 180 == 0) {
        maxOf(viewWidth / naturalWidth, viewHeight / naturalHeight)
    } else {
        maxOf(viewWidth / naturalHeight, viewHeight / naturalWidth)
    }
    val scaleX = naturalWidth * fill / viewWidth
    val scaleY = naturalHeight * fill / viewHeight

    // Undo the stretch, scale uniformly in buffer space, and rotate around the view's center.
    val cos = when (displayDegrees) {
        0 -> 1f
        180 -> -1f
        else -> 0f
    }
    val sin = when (displayDegrees) {
        90 -> 1f
        -90 -> -1f
        else -> 0f
    }
    val xx = cos * scaleX
    val xy = -sin * scaleY
    val yx = sin * scaleX
    val yy = cos * scaleY
    val cx = viewWidth / 2f
    val cy = viewHeight / 2f
    return floatArrayOf(
        xx, xy, cx - xx * cx - xy * cy,
        yx, yy, cy - yx * cx - yy * cy,
        0f, 0f, 1f,
    )
}

internal fun outputRotation(sensorDegrees: Int, displayDegrees: Int, frontFacing: Boolean): Int {
    // Camera2 describes front-facing sensor angles counterclockwise. Windows rotates clockwise.
    val sensorClockwise = if (frontFacing) -sensorDegrees else sensorDegrees
    return Math.floorMod(sensorClockwise - displayDegrees, 360)
}
