package app.togle.terminal

import android.content.Context
import android.util.Base64
import android.view.KeyEvent
import expo.modules.kotlin.AppContext
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition
import expo.modules.kotlin.records.Field
import expo.modules.kotlin.records.Record
import expo.modules.kotlin.viewevent.EventDispatcher
import expo.modules.kotlin.views.ExpoView
import java.util.zip.Inflater

/**
 * A terminal on the phone: Ghostty's engine behind an Android view. The view shows what the app writes to it and tells
 * the app what the person types. Where the output comes from and where the keys go is the app's business.
 */
class TerminalModule : Module() {
  private val assets get() = appContext.reactContext?.assets

  override fun definition() = ModuleDefinition {
    Name("TogleTerminal")

    // The app must not open the view where the engine does not run.
    Constant("available") { GhosttyVt.available }
    Constant("tapToType") { true }

    // Recorded terminals to try the view with. Only development builds carry any.
    Constant("recordings") { assets?.list(RECORDINGS)?.map { it.removeSuffix(".json") }.orEmpty() }

    AsyncFunction("recording") { name: String ->
      assets?.open("$RECORDINGS/$name.json")?.bufferedReader()?.use { it.readText() }
    }

    View(TerminalHost::class) {
      Events("onRequestInput", "onInput", "onGrid", "onTextSize", "onModifiersUsed", "onUnsafePaste")

      Prop("cols") { view: TerminalHost, cols: Int -> view.terminal.wantedCols = cols }
      Prop("rows") { view: TerminalHost, rows: Int? -> view.terminal.wantedRows = rows }
      Prop("typing") { view: TerminalHost, typing: Boolean -> view.terminal.typing = typing }
      Prop("modifiers") { view: TerminalHost, held: List<String> -> view.terminal.modifiers = metaOf(held) }
      Prop("theme") { view: TerminalHost, theme: TerminalTheme ->
        view.terminal.setTheme(
          theme.foreground, theme.background, theme.cursor, theme.selection, theme.palette, theme.contrast?.toFloat() ?: 1f
        )
      }
      OnViewDidUpdateProps { view: TerminalHost -> view.terminal.fitGrid() }

      AsyncFunction("write") { view: TerminalHost, text: String -> view.terminal.write(text.toByteArray(Charsets.UTF_8)) }
      AsyncFunction("show") { view: TerminalHost, screen: String, compressed: Boolean ->
        view.terminal.show(if (compressed) inflate(screen) else screen.toByteArray(Charsets.UTF_8))
      }
      AsyncFunction("type") { view: TerminalHost, text: String -> view.terminal.type(text) }
      AsyncFunction("press") { view: TerminalHost, key: String, held: List<String> ->
        val character = key.singleOrNull()
        val keyCode = if (character != null) TerminalView.keyCodeOf(character) else KEYS[key]
        if (keyCode != null) view.terminal.press(keyCode, metaOf(held), character?.code ?: 0)
      }
      AsyncFunction("paste") { view: TerminalHost, confirmed: Boolean -> view.terminal.paste(confirmed) }

      OnViewDestroys { view: TerminalHost -> view.terminal.destroy() }
    }
  }

  /** A whole screen as a computer sends it: base64 of a raw deflate stream. */
  private fun inflate(packed: String): ByteArray {
    val inflater = Inflater(true)
    try {
      // Java asks for one more byte after a raw stream.
      inflater.setInput(Base64.decode(packed, Base64.DEFAULT) + 0)
      val screen = ByteArray(SCREEN_BYTES + 1)
      val length = inflater.inflate(screen)
      require(inflater.finished() && length <= SCREEN_BYTES) { "This is not a terminal screen." }
      return screen.copyOf(length)
    } finally {
      inflater.end()
    }
  }

  private fun metaOf(held: List<String>): Int = held.fold(0) { bits, name ->
    bits or when (name) {
      "ctrl" -> KeyEvent.META_CTRL_ON or KeyEvent.META_CTRL_LEFT_ON
      "alt" -> KeyEvent.META_ALT_ON or KeyEvent.META_ALT_LEFT_ON
      "shift" -> KeyEvent.META_SHIFT_ON or KeyEvent.META_SHIFT_LEFT_ON
      else -> 0
    }
  }

  private companion object {
    const val RECORDINGS = "terminal"

    // No screen that a computer sends is larger (TERMINAL_SCREEN_BYTES in src/shared/remote-terminal.ts).
    const val SCREEN_BYTES = 384 * 1024

    val KEYS = mapOf(
      "escape" to KeyEvent.KEYCODE_ESCAPE,
      "tab" to KeyEvent.KEYCODE_TAB,
      "enter" to KeyEvent.KEYCODE_ENTER,
      "backspace" to KeyEvent.KEYCODE_DEL,
      "up" to KeyEvent.KEYCODE_DPAD_UP,
      "down" to KeyEvent.KEYCODE_DPAD_DOWN,
      "left" to KeyEvent.KEYCODE_DPAD_LEFT,
      "right" to KeyEvent.KEYCODE_DPAD_RIGHT,
      "home" to KeyEvent.KEYCODE_MOVE_HOME,
      "end" to KeyEvent.KEYCODE_MOVE_END,
      "pageUp" to KeyEvent.KEYCODE_PAGE_UP,
      "pageDown" to KeyEvent.KEYCODE_PAGE_DOWN
    )
  }
}

/** The colours a terminal starts with, in Ghostty's own syntax. */
class TerminalTheme : Record {
  @Field val foreground: String? = null
  @Field val background: String? = null
  @Field val cursor: String? = null
  @Field val selection: String? = null
  /** The first of the 256 colors a program can name. */
  @Field val palette: List<String>? = null
  /** The least contrast each letter keeps with its background. */
  @Field val contrast: Double? = null
}

/** The view the app places on its page. */
class TerminalHost(context: Context, appContext: AppContext) : ExpoView(context, appContext) {
  private val onInput by EventDispatcher<Map<String, Any>>()
  private val onGrid by EventDispatcher<Map<String, Int>>()
  private val onTextSize by EventDispatcher<Map<String, Int>>()
  private val onRequestInput by EventDispatcher()
  private val onModifiersUsed by EventDispatcher()
  private val onUnsafePaste by EventDispatcher()

  internal val terminal = TerminalView(context).also { view ->
    view.onInput = { bytes ->
      // A key can be more than text: base64 keeps every byte on its way to the computer.
      onInput(mapOf("data" to Base64.encodeToString(bytes, Base64.NO_WRAP), "text" to String(bytes, Charsets.UTF_8)))
    }
    view.onWheel = { bytes ->
      onInput(mapOf("data" to Base64.encodeToString(bytes, Base64.NO_WRAP), "text" to String(bytes, Charsets.UTF_8), "wheel" to true))
    }
    view.onGrid = { cols, rows -> onGrid(mapOf("cols" to cols, "rows" to rows)) }
    view.onTextSize = { step -> onTextSize(mapOf("step" to step)) }
    view.onRequestInput = { onRequestInput(emptyMap()) }
    view.onModifiersUsed = { onModifiersUsed(emptyMap()) }
    view.onUnsafePaste = { onUnsafePaste(emptyMap()) }
  }

  init {
    addView(terminal, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
  }
}
