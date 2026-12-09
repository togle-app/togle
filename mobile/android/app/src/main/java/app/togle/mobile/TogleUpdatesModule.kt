package app.togle.mobile

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import android.util.Base64
import androidx.core.content.FileProvider
import com.facebook.react.ReactPackage
import com.facebook.react.bridge.Arguments
import com.facebook.react.bridge.NativeModule
import com.facebook.react.bridge.Promise
import com.facebook.react.bridge.ReactApplicationContext
import com.facebook.react.bridge.ReactContextBaseJavaModule
import com.facebook.react.bridge.ReactMethod
import com.facebook.react.modules.core.DeviceEventManagerModule
import com.facebook.react.uimanager.ViewManager
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.File
import java.net.URL
import java.security.KeyFactory
import java.security.Signature
import java.security.spec.X509EncodedKeySpec
import java.util.concurrent.Executors
import javax.net.ssl.HttpsURLConnection

class TogleUpdatesPackage : ReactPackage {
  override fun createNativeModules(context: ReactApplicationContext): List<NativeModule> = listOf(TogleUpdatesModule(context))
  override fun createViewManagers(context: ReactApplicationContext): List<ViewManager<*, *>> = emptyList()
}

/** Reads and installs an update only for the GitHub-distributed Android beta. */
@Suppress("DEPRECATION")
class TogleUpdatesModule(private val context: ReactApplicationContext) : ReactContextBaseJavaModule(context) {
  private val work = Executors.newSingleThreadExecutor()
  private val preferences = context.getSharedPreferences("togle-updates", 0)
  private val directory = File(context.cacheDir, "togle-updates")
  private val betaTag = Regex("v[0-9]+\\.[0-9]+\\.[0-9]+-beta\\.[0-9]+")
  private val installed = context.packageManager.getPackageInfo(context.packageName, PackageManager.GET_PERMISSIONS)
  private val current = installed.versionName.orEmpty()
  private val supported = context.packageName in setOf("app.togle.mobile", "app.togle.mobile.dev") &&
    betaTag.matches("v$current") &&
    installed.requestedPermissions?.contains(Manifest.permission.REQUEST_INSTALL_PACKAGES) == true
  private var offer: Offer? = null

  private data class Offer(val tag: String, val file: File, val size: Long, val digest: String) {
    val part = File(file.parentFile, "togle-$digest.part")
  }

  override fun getName() = "TogleUpdates"
  override fun getConstants() = mapOf("supported" to supported, "current" to current)

  @ReactMethod
  fun autoDownload(promise: Promise) = background(promise) {
    // The new app is running. Android has finished reading this installer.
    File(directory, "Togle-Android-$current.apk").delete()
    preferences.getBoolean("auto-download", false)
  }

  @ReactMethod
  fun setAutoDownload(on: Boolean, promise: Promise) {
    preferences.edit().putBoolean("auto-download", on).apply()
    promise.resolve(null)
  }

  private fun background(promise: Promise, action: () -> Any?) {
    if (!supported) {
      promise.reject("update-unavailable", "GitHub updates are available in Togle Beta.")
      return
    }
    work.execute {
      try { promise.resolve(action()) }
      catch (error: UpdateDownloadInterrupted) { promise.reject("update-interrupted", error.message) }
      catch (error: Exception) { promise.reject("update-failed", error.message ?: "Could not update Togle.") }
    }
  }

  private fun updateUrl(tag: String, name: String) = URL("https://github.com/togle-app/togle/releases/download/$tag/$name")

  private fun connect(start: URL, offset: Long? = null): HttpsURLConnection {
    var url = start
    repeat(5) {
      if (url.protocol != "https" || url.userInfo != null ||
        url.host !in setOf("github.com", "release-assets.githubusercontent.com", "objects.githubusercontent.com")) {
        error("The update download address is unavailable.")
      }
      val connection = url.openConnection() as HttpsURLConnection
      try {
        connection.connectTimeout = 15_000
        connection.readTimeout = 30_000
        connection.instanceFollowRedirects = false
        if (offset != null) {
          connection.setRequestProperty("Accept-Encoding", "identity")
          if (offset > 0) connection.setRequestProperty("Range", "bytes=$offset-")
        }
        val status = connection.responseCode
        if (status !in 300..399) return connection
        url = URL(url, connection.getHeaderField("Location") ?: error("The update download address is unavailable."))
      } catch (error: Exception) {
        connection.disconnect()
        throw error
      }
      connection.disconnect()
    }
    error("The update download address is unavailable.")
  }

  private fun readSmall(url: URL, limit: Int): ByteArray {
    val connection = connect(url)
    try {
      val status = connection.responseCode
      if (status != 200) error("The update download answered $status.")
      return connection.inputStream.use { input ->
        val contents = ByteArrayOutputStream()
        val bytes = ByteArray(4096)
        while (true) {
          val read = input.read(bytes)
          if (read < 0) break
          if (contents.size() + read > limit) error("The release details are too large.")
          contents.write(bytes, 0, read)
        }
        contents.toByteArray()
      }
    } finally { connection.disconnect() }
  }

  @ReactMethod
  fun verifyRelease(tag: String, publicKey: String, promise: Promise) = background(promise) {
    if (!betaTag.matches(tag)) error("That version is not a Togle Beta release.")
    val manifest = readSmall(updateUrl(tag, "togle-update.json"), 65_536)
    val proof = readSmall(updateUrl(tag, "togle-update.json.sig"), 1024)
    val bytes = Base64.decode(publicKey.replace("-----BEGIN PUBLIC KEY-----", "").replace("-----END PUBLIC KEY-----", ""), Base64.DEFAULT)
    val key = KeyFactory.getInstance("RSA").generatePublic(X509EncodedKeySpec(bytes))
    val verifier = Signature.getInstance("SHA256withRSA").apply { initVerify(key); update(manifest) }
    if (!verifier.verify(proof)) error("Togle could not verify the release signature.")
    val release = JSONObject(manifest.toString(Charsets.UTF_8))
    val name = "Togle-Android-${tag.drop(1)}.apk"
    val asset = release.optJSONObject("assets")?.optJSONObject(name)
    val size = asset?.optLong("size", 0) ?: 0
    val digest = asset?.optString("sha256").orEmpty()
    if (release.optInt("schema") != 1 || release.optString("tag") != tag || size <= 0 || !Regex("[a-f0-9]{64}").matches(digest)) {
      error("The signed release details do not match the Android update.")
    }
    val next = Offer(tag, File(directory, name), size, digest)
    offer = next
    directory.listFiles()?.filter { it != next.file && it != next.part && (it.name.endsWith(".apk") || it.name.endsWith(".part")) }
      ?.forEach { it.delete() }
    if (UpdateDownload.matches(next.file, next.size, next.digest)) "ready" else "available"
  }

  private fun progress(offer: Offer, received: Long) {
    if (!context.hasActiveReactInstance()) return
    val value = Arguments.createMap().apply {
      putString("tag", offer.tag)
      putDouble("received", received.toDouble())
      putDouble("total", offer.size.toDouble())
    }
    context.getJSModule(DeviceEventManagerModule.RCTDeviceEventEmitter::class.java).emit("TogleUpdateProgress", value)
  }

  @ReactMethod
  fun download(tag: String, promise: Promise) = background(promise) {
    val expected = offer?.takeIf { it.tag == tag } ?: error("Check for this update again.")
    if (!directory.isDirectory && !directory.mkdirs()) error("Could not open the update folder.")
    val url = updateUrl(tag, expected.file.name)
    val verified = UpdateDownload.save(expected.part, expected.size, expected.digest, { offset -> connect(url, offset) }) {
      received -> progress(expected, received)
    }
    if (!verified) {
      expected.part.delete()
      error("The download does not match the signed release.")
    }
    if (!expected.part.renameTo(expected.file)) error("Could not save the verified update.")
    null
  }

  @ReactMethod
  fun install(tag: String, promise: Promise) = background(promise) {
    val expected = offer?.takeIf { it.tag == tag } ?: error("Check for this update again.")
    if (!UpdateDownload.matches(expected.file, expected.size, expected.digest)) {
      expected.file.delete()
      error("Download the update again.")
    }
    val incoming = context.packageManager.getPackageArchiveInfo(expected.file.absolutePath, 0)
      ?: error("The downloaded file is not an Android app.")
    if (incoming.packageName != context.packageName || incoming.versionName != tag.drop(1) ||
      (if (Build.VERSION.SDK_INT >= 28) incoming.longVersionCode <= installed.longVersionCode else incoming.versionCode <= installed.versionCode)) {
      error("The downloaded APK is not an update for this installation.")
    }
    if (Build.VERSION.SDK_INT >= 26 && !context.packageManager.canRequestPackageInstalls()) {
      context.startActivity(Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${context.packageName}"))
        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
      "permission"
    } else {
      val uri = FileProvider.getUriForFile(context, "${context.packageName}.updates", expected.file)
      context.startActivity(Intent(Intent.ACTION_VIEW).setDataAndType(uri, "application/vnd.android.package-archive")
        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_GRANT_READ_URI_PERMISSION))
      "prompt"
    }
  }
}
