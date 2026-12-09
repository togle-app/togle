package app.togle.mobile

import java.io.ByteArrayInputStream
import java.io.IOException
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class UpdateDownloadTest {
  @get:Rule val folder = TemporaryFolder()

  private val apk = "a signed Android update".toByteArray()
  private val size = apk.size.toLong()
  private val digest = MessageDigest.getInstance("SHA-256").digest(apk).joinToString("") { "%02x".format(it.toInt() and 255) }
  private val prefix = apk.copyOfRange(0, 8)

  private class Reply(private val code: Int, private val stream: InputStream, private val range: String? = null) :
    HttpURLConnection(URL("https://example.test/update.apk")) {
    override fun getResponseCode() = code
    override fun getHeaderField(name: String?) = if (name == "Content-Range") range else null
    override fun getInputStream() = stream
    override fun connect() {}
    override fun disconnect() {}
    override fun usingProxy() = false
  }

  @Test
  fun resumesAfterAnInterruptedResponse() {
    val part = folder.newFile("update.part")
    val interrupted = object : InputStream() {
      private val bytes = ByteArrayInputStream(prefix)
      override fun read(): Int = bytes.read().also { if (it < 0) throw IOException("Connection lost") }
      override fun read(buffer: ByteArray, offset: Int, length: Int): Int =
        bytes.read(buffer, offset, length).also { if (it < 0) throw IOException("Connection lost") }
    }
    assertThrows(UpdateDownloadInterrupted::class.java) {
      UpdateDownload.save(part, size, digest, { offset ->
        assertEquals(0L, offset)
        Reply(200, interrupted)
      }, {})
    }
    assertArrayEquals(prefix, part.readBytes())

    val progress = mutableListOf<Long>()
    assertTrue(UpdateDownload.save(part, size, digest, { offset ->
      assertEquals(8L, offset)
      Reply(206, ByteArrayInputStream(apk.copyOfRange(8, apk.size)), "bytes 8-${apk.lastIndex}/$size")
    }, progress::add))
    assertEquals(listOf(8L, size), progress)
    assertArrayEquals(apk, part.readBytes())
  }

  @Test
  fun startsFreshWhenTheServerIgnoresTheRange() {
    val part = folder.newFile("update.part").apply { writeBytes(prefix) }
    assertTrue(UpdateDownload.save(part, size, digest, { offset ->
      assertEquals(8L, offset)
      Reply(200, ByteArrayInputStream(apk))
    }, {}))
    assertArrayEquals(apk, part.readBytes())
  }

  @Test
  fun restartsWithoutAppendingAnIncorrectRange() {
    val part = folder.newFile("update.part").apply { writeBytes(prefix) }
    val offsets = mutableListOf<Long>()
    assertTrue(UpdateDownload.save(part, size, digest, { offset ->
      offsets += offset
      if (offset > 0) Reply(206, ByteArrayInputStream(apk), "bytes 0-${apk.lastIndex}/$size")
      else Reply(200, ByteArrayInputStream(apk))
    }, {}))
    assertEquals(listOf(8L, 0L), offsets)
    assertArrayEquals(apk, part.readBytes())
  }

  @Test
  fun rejectsAResumedFileWithACorruptPrefix() {
    val part = folder.newFile("update.part").apply { writeBytes(ByteArray(8)) }
    assertFalse(UpdateDownload.save(part, size, digest, { offset ->
      assertEquals(8L, offset)
      Reply(206, ByteArrayInputStream(apk.copyOfRange(8, apk.size)), "bytes 8-${apk.lastIndex}/$size")
    }, {}))
  }
}
