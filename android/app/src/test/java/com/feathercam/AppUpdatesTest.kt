package com.feathercam

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AppUpdatesTest {
    @Test
    fun compares_versions_numerically() {
        assertTrue(AppUpdates.isNewer("v0.10.0", "0.9.9"))
        assertTrue(AppUpdates.isNewer("0.4.1", "0.4.0"))
        assertFalse(AppUpdates.isNewer("v0.4.0", "0.4.0"))
        assertFalse(AppUpdates.isNewer("v0.3.2", "0.4.0"))
        assertFalse(AppUpdates.isNewer("latest", "0.4.0"))
        assertFalse(AppUpdates.isNewer("v1.0.0-beta", "0.4.0"))
        assertFalse(AppUpdates.isNewer("v1.0", "0.4.0"))
        assertFalse(AppUpdates.isNewer("v1.0.0.1", "0.4.0"))
    }

    @Test
    fun only_reports_a_newer_release_tag() {
        assertEquals("v0.5.0", AppUpdates.availableTag("0.4.1", " v0.5.0 "))
        assertNull(AppUpdates.availableTag("0.4.1", "v0.4.1"))
        assertNull(AppUpdates.availableTag("0.4.1", "v0.4.0"))
        assertNull(AppUpdates.availableTag("0.4.1", "unknown"))
        assertNull(AppUpdates.parseVersion("v-1.0.0"))
        assertNull(AppUpdates.parseVersion("v1.+0.0"))
    }

    @Test
    fun release_page_points_at_the_tag() {
        assertEquals(
            "https://github.com/mikaelaldy/FeatherCam/releases/tag/v0.5.0",
            AppUpdates.releasePage("v0.5.0"),
        )
    }
}
