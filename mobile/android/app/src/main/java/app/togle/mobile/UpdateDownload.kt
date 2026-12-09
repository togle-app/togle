package app.togle.mobile

import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.net.HttpURLConnection
import java.security.MessageDigest

internal class UpdateDownloadInterrupted(
  message: String = "The download was interrupted. Togle can resume it on the next attempt.",
  cause: Throwable? = null
) : IOException(message, cause)

internal object UpdateDownload {
  private val contentRange = Regex("bytes (\\d+)-(\\d+)/(\\d+)", RegexOption.IGNORE_CASE)

  fun matches(file: File, size: Long, digest: String): Boolean {
    if (!file.isFile || file.length() != size) return false
    val hash = MessageDigest.getInstance("SHA-256")
    file.inputStream().use { input ->
      val buffer = ByteArray(64 * 1024)
      while (true) {
        val count = input.read(buffer)
        if (count < 0) break
        hash.update(buffer, 0, count)
      }
    }
    return hash.digest().joinToString("") { "%02x".format(it.toInt() and 255) } == digest
  }

  fun save(part: File, size: Long, digest: String, open: (Long) -> HttpURLConnection, progress: (Long) -> Unit): Boolean {
    if (part.length() > size) FileOutputStream(part).close()
    val offset = part.length()
    progress(offset)
    if (offset < size && !transfer(part, offset, size, open, progress)) return false
    return matches(part, size, digest)
  }

  private fun responseEnd(connection: HttpURLConnection, start: Long, size: Long): Long? {
    if (connection.responseCode == 200) return size
    if (connection.responseCode != 206) return null
    val range = contentRange.matchEntire(connection.getHeaderField("Content-Range")?.trim().orEmpty()) ?: return null
    val last = range.groupValues[2].toLongOrNull() ?: return null
    return if (range.groupValues[1].toLongOrNull() == start && range.groupValues[3].toLongOrNull() == size &&
      last >= start && last < size) last + 1 else null
  }

  private fun transfer(part: File, offset: Long, size: Long, open: (Long) -> HttpURLConnection, progress: (Long) -> Unit): Boolean {
    fun connect(start: Long) = try { open(start) } catch (error: IOException) { throw UpdateDownloadInterrupted(cause = error) }
    var start = offset
    var connection = connect(start)
    try {
      if (start > 0 && (connection.responseCode == 416 || (connection.responseCode == 206 && responseEnd(connection, start, size) == null))) {
        connection.disconnect()
        start = 0
        connection = connect(start)
      }
      val status = connection.responseCode
      if (status == 408 || status == 429 || status >= 500) throw UpdateDownloadInterrupted("The download answered $status.")
      if (status !in 200..299) error("The download answered $status.")
      val end = responseEnd(connection, start, size) ?: return false
      if (status == 200) start = 0
      var received = start
      var lastProgress = Long.MIN_VALUE
      val input = try { connection.inputStream } catch (error: IOException) { throw UpdateDownloadInterrupted(cause = error) }
      input.use { stream ->
        FileOutputStream(part, start > 0).use { output ->
          if (start != offset) progress(0)
          val buffer = ByteArray(64 * 1024)
          while (true) {
            val count = try { stream.read(buffer) } catch (error: IOException) { throw UpdateDownloadInterrupted(cause = error) }
            if (count < 0) break
            if (count == 0) continue
            if (count.toLong() > end - received) return false
            output.write(buffer, 0, count)
            received += count
            val now = System.nanoTime()
            if (received == size || lastProgress == Long.MIN_VALUE || now - lastProgress >= 200_000_000) {
              progress(received)
              lastProgress = now
            }
          }
        }
      }
      if (received != size) throw UpdateDownloadInterrupted()
      return true
    } finally { connection.disconnect() }
  }
}
