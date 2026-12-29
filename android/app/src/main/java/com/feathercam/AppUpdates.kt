package com.feathercam

import org.json.JSONObject
import java.net.HttpURLConnection
import java.net.URL

/**
 * Checks GitHub Releases for a newer Android build.
 * Matches the Windows updater: compare the latest release tag with the installed version.
 */
internal object AppUpdates {
    const val RELEASES = "https://github.com/mikaelaldy/FeatherCam/releases"
    private const val LATEST = "https://api.github.com/repos/mikaelaldy/FeatherCam/releases/latest"
    private const val TIMEOUT_MS = 12_000

    fun parseVersion(tag: String): List<Int>? {
        val trimmed = tag.trim().removePrefix("v")
        val parts = trimmed.split('.')
        if (parts.size != 3) return null
        val numbers = ArrayList<Int>(3)
        for (part in parts) {
            if (part.isEmpty() || part.any { !it.isDigit() }) return null
            numbers += part.toIntOrNull() ?: return null
        }
        return numbers
    }

    fun isNewer(latestTag: String, installedVersion: String): Boolean {
        val latest = parseVersion(latestTag) ?: return false
        val installed = parseVersion(installedVersion) ?: return false
        for (index in 0 until 3) {
            if (latest[index] != installed[index]) return latest[index] > installed[index]
        }
        return false
    }

    /** Returns the release tag only when it is newer than [installedVersion]. */
    fun availableTag(installedVersion: String, latestTag: String): String? =
        latestTag.trim().takeIf { isNewer(it, installedVersion) }

    fun releasePage(tag: String): String = "$RELEASES/tag/$tag"

    /** Blocking network request. Call from a background thread. */
    fun fetchLatestTag(): Result<String> = runCatching {
        val connection = (URL(LATEST).openConnection() as HttpURLConnection).apply {
            requestMethod = "GET"
            connectTimeout = TIMEOUT_MS
            readTimeout = TIMEOUT_MS
            setRequestProperty("Accept", "application/vnd.github+json")
            setRequestProperty("User-Agent", "FeatherCam")
        }
        try {
            val code = connection.responseCode
            if (code != HttpURLConnection.HTTP_OK) {
                throw IllegalStateException("GitHub returned HTTP $code")
            }
            val body = connection.inputStream.bufferedReader(Charsets.UTF_8).use { it.readText() }
            val tag = JSONObject(body).optString("tag_name").trim()
            require(parseVersion(tag) != null) { "GitHub returned an unrecognized release version." }
            tag
        } finally {
            connection.disconnect()
        }
    }
}
