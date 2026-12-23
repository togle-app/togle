package app.togle.terminal

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.graphics.Rect
import android.graphics.Typeface
import android.os.Build
import android.os.SystemClock
import android.provider.Settings
import android.text.InputType
import android.util.SparseIntArray
import android.view.ActionMode
import android.view.Choreographer
import android.view.GestureDetector
import android.view.HapticFeedbackConstants
import android.view.KeyCharacterMap
import android.view.KeyEvent
import android.view.Menu
import android.view.MenuItem
import android.view.MotionEvent
import android.view.ScaleGestureDetector
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import android.widget.Magnifier
import android.widget.OverScroller
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.ceil
import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/**
 * A terminal's grid on an Android canvas, adapted from expo-libghostty 0.8.1 (see the module's README).
 *
 * It owns one Ghostty session, see [GhosttyVt]. A program's output goes in through [write]. What the person types comes
 * out through [onInput]. Once per frame the rows that changed are read from the engine and painted onto a bitmap of the
 * whole grid. [onDraw] shows the bitmap, the cursor and the selection.
 *
 * The grid is the program's, not this view's. The app says how many columns it has and, when it knows, how many rows.
 * The text is sized so that the columns fill the width. When the rows do not fit, the end of what is written shows, and
 * the rest is a scroll away. So the keyboard can open without the program having to draw its screen anew.
 */
internal class TerminalView(context: Context) : View(context) {
  var onRequestInput: (() -> Unit)? = null
  var onInput: ((ByteArray) -> Unit)? = null
  var onWheel: ((ByteArray) -> Unit)? = null
  var onGrid: ((cols: Int, rows: Int) -> Unit)? = null
  var onTextSize: ((step: Int) -> Unit)? = null
  var onModifiersUsed: (() -> Unit)? = null
  var onUnsafePaste: (() -> Unit)? = null

  /** The grid the app asks for, taken over by [fitGrid]. No rows means as many as fit. */
  var wantedCols = INITIAL_COLS
  var wantedRows: Int? = null

  /** Ctrl and Alt held in the app's row of keys, as KeyEvent meta bits. The next key uses them up. */
  var modifiers = 0

  /** Only the app can enable input. A tap requests focus without sending a key. */
  var typing = false
    set(on) {
      if (field == on) return
      field = on
      isFocusable = on
      isFocusableInTouchMode = on
      if (on) {
        post { if (typing) showKeyboard() }
      } else {
        context.getSystemService(InputMethodManager::class.java)?.hideSoftInputFromWindow(windowToken, 0)
        clearFocus()
      }
      syncBlinkTimer()
      invalidate()
    }

  private var handle: Long = GhosttyVt.nativeCreate(INITIAL_COLS, INITIAL_ROWS, HISTORY_BYTES)

  // ── Text ──
  private val textPaint = newTextPaint(Typeface.MONOSPACE)
  private val boldPaint = newTextPaint(Typeface.create(Typeface.MONOSPACE, Typeface.BOLD))
  private val italicPaint = newTextPaint(Typeface.create(Typeface.MONOSPACE, Typeface.ITALIC))
  private val boldItalicPaint = newTextPaint(Typeface.create(Typeface.MONOSPACE, Typeface.BOLD_ITALIC))

  // The phone's fonts lack the icons of the Nerd Fonts, which many command-line tools print.
  private val symbolsPaint = try {
    newTextPaint(Typeface.createFromAsset(context.assets, SYMBOLS_FONT))
  } catch (e: RuntimeException) {
    null
  }
  private val shapes = CellShapes()
  private val fillPaint = Paint().apply { isAntiAlias = false }
  private val cursorPaint = Paint()
  private var cellWidth = 0f
  private var cellHeight = 1
  private var baseline = 0f
  private val underlineThickness = max(1f, resources.displayMetrics.density)
  private val glyphWidths = SparseIntArray()
  private val symbol = CharArray(2)

  // ── Grid ──
  private var cols = INITIAL_COLS
  private var rows = INITIAL_ROWS
  private var bitmap: Bitmap? = null
  private var bitmapCanvas: Canvas? = null
  private var snapshotBuf: ByteBuffer? = null
  private var rowChars = CharArray(0)
  private var cellFg = IntArray(0)
  private var cellBg = IntArray(0)
  private var cellTextOff = IntArray(0)
  private var cellTextLen = IntArray(0)
  private var cellFlags = IntArray(0)
  private var rowUsed = BooleanArray(0)
  private var rowSelStart = IntArray(0)
  private var rowSelEnd = IntArray(0)
  private var rowSelEndWide = BooleanArray(0)

  // ── The part of the grid that shows ──
  private var fittedWidth = 0
  private var tallest = 0
  private var firstRow = 0
  private var following = true

  // ── Selection ──
  private var selectionMode = false
  private var actionMode: ActionMode? = null
  private var draggingHandle = HANDLE_NONE
  private var dragAnchorCol = 0
  private var dragAnchorRow = 0
  private var dragBiasRows = 0
  private var lastPressCol = 0
  private var lastPressRow = 0
  private val handlePaint = Paint(Paint.ANTI_ALIAS_FLAG)
  private val handleRadius = HANDLE_RADIUS_DP * resources.displayMetrics.density
  private val magnifier =
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) Magnifier.Builder(this).build() else null

  // ── Colours ──
  private var defaultBg = 0xFF000000.toInt()
  private var defaultFg = 0xFFFFFFFF.toInt()
  private var selectionBg: Int? = null

  // ── Cursor ──
  private var cursorColor = 0
  private var cursorX = -1
  private var cursorY = -1
  private var cursorStyle = CURSOR_STYLE_BLOCK
  private var cursorVisible = false
  private var cursorBlinks = false
  private var blinkPhaseOn = true
  private var blinkScheduled = false
  private val blinkRunnable = object : Runnable {
    override fun run() {
      if (!blinkScheduled) return
      blinkPhaseOn = !blinkPhaseOn
      invalidate()
      postDelayed(this, BLINK_INTERVAL_MS)
    }
  }

  private var framePending = false
  private val frameCallback = Choreographer.FrameCallback {
    framePending = false
    renderFrame()
  }

  // ── Scrolling ──
  private val scroller = OverScroller(context)
  private var scrollAccum = 0f
  private var wheelAccum = 0f
  private var wheelGesture = false
  private var flingLastY = 0
  private var scrollbarTotal = 0L
  private var scrollbarOffset = 0L
  private var scrollbarLen = 0L
  private var lastScrollActivityAt = 0L
  private val scrollbarPaint = Paint(Paint.ANTI_ALIAS_FLAG)
  private val jumpChipPaint = Paint(Paint.ANTI_ALIAS_FLAG)
  private val jumpChipArrow = Path()
  private val flingRunnable = object : Runnable {
    override fun run() {
      if (handle == 0L || !scroller.computeScrollOffset()) return
      val y = scroller.currY
      scrollBy((y - flingLastY).toFloat())
      flingLastY = y
      postOnAnimation(this)
    }
  }

  private val gestureDetector = GestureDetector(
    context,
    object : GestureDetector.SimpleOnGestureListener() {
      override fun onDown(e: MotionEvent): Boolean {
        scrollAccum = 0f
        wheelAccum = 0f
        wheelGesture = !selectionMode && GhosttyVt.nativeWantsWheel(handle)
        return true
      }

      override fun onSingleTapUp(e: MotionEvent): Boolean {
        if (awayFromEnd()) {
          val (cx, cy) = jumpChipCenter()
          if (hypot(e.x - cx, e.y - cy) <= JUMP_CHIP_RADIUS_DP * 1.5f * resources.displayMetrics.density) {
            jumpToEnd()
            return true
          }
        }
        if (selectionMode || actionMode != null) {
          clearSelection()
          return true
        }
        if (typing) showKeyboard() else onRequestInput?.invoke()
        return true
      }

      override fun onLongPress(e: MotionEvent) {
        if (handle == 0L || scaleDetector.isInProgress) return
        lastPressCol = colAt(e.x)
        lastPressRow = rowAt(e.y)
        performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
        selectionMode = GhosttyVt.nativeSelectWord(handle, lastPressCol, lastPressRow)
        scheduleFrame()
        if (selectionMode) {
          // Keep dragging without lifting: extend from the pressed cell.
          draggingHandle = HANDLE_END
          dragAnchorCol = lastPressCol
          dragAnchorRow = lastPressRow
          dragBiasRows = 0
        } else {
          // Even without a word under the finger, offer Paste and Select all.
          startTerminalActionMode()
        }
      }

      override fun onScroll(e1: MotionEvent?, e2: MotionEvent, distanceX: Float, distanceY: Float): Boolean {
        if (handle == 0L || scaleDetector.isInProgress) return false
        if (e1 == null || abs(e2.y - e1.y) >= abs(e2.x - e1.x)) {
          scrollBy(distanceY, if (wheelGesture) e1 ?: e2 else null)
        }
        return true
      }

      override fun onFling(e1: MotionEvent?, e2: MotionEvent, velocityX: Float, velocityY: Float): Boolean {
        // A fling must not keep sending input after the finger lifts or a program exits.
        if (handle == 0L || scaleDetector.isInProgress || wheelGesture || abs(velocityX) > abs(velocityY)) return false
        // Finger up (negative velocity) scrolls content down: invert.
        flingLastY = 0
        scroller.fling(0, 0, 0, -velocityY.toInt(), 0, 0, Int.MIN_VALUE, Int.MAX_VALUE)
        postOnAnimation(flingRunnable)
        return true
      }
    }
  )

  // A pinch asks the app for larger or smaller text, one step at a time. The app answers with another grid.
  private var pinch = 1f
  private val scaleDetector = ScaleGestureDetector(
    context,
    object : ScaleGestureDetector.SimpleOnScaleGestureListener() {
      override fun onScaleBegin(detector: ScaleGestureDetector): Boolean {
        pinch = 1f
        return true
      }

      override fun onScale(detector: ScaleGestureDetector): Boolean {
        pinch *= detector.scaleFactor
        if (pinch >= PINCH_STEP || pinch <= 1 / PINCH_STEP) {
          onTextSize?.invoke(if (pinch > 1) 1 else -1)
          pinch = 1f
        }
        return true
      }
    }
  )

  init {
    isFocusable = false
    isFocusableInTouchMode = false
  }

  private fun newTextPaint(typeface: Typeface) =
    Paint(Paint.ANTI_ALIAS_FLAG or Paint.SUBPIXEL_TEXT_FLAG or Paint.LINEAR_TEXT_FLAG).apply { this.typeface = typeface }

  /** Colours in Ghostty's own syntax, such as "#0f1217". They go to the terminal itself, so a program that asks is told the truth. */
  fun setTheme(
    foreground: String?, background: String?, cursor: String?, selection: String?, palette: List<String>?, contrast: Float
  ) {
    if (handle == 0L) return
    selectionBg = selection?.let { GhosttyVt.nativeParseColor(it) }?.takeIf { it != 0 }
    minimumContrast = contrast
    readableColors.clear()
    // The handles and the button to the end look like the page.
    val dark = background?.let { GhosttyVt.nativeParseColor(it) }?.takeIf { it != 0 }?.let { brightness(it) < 128 } ?: true
    handleColor = if (dark) HANDLE_COLOR else HANDLE_COLOR_LIGHT
    jumpChipBackground = if (dark) JUMP_CHIP_BACKGROUND else JUMP_CHIP_BACKGROUND_LIGHT
    jumpChipArrowColor = if (dark) JUMP_CHIP_ARROW_COLOR else JUMP_CHIP_ARROW_COLOR_LIGHT
    GhosttyVt.nativeSetTheme(handle, foreground, background, cursor, palette?.let { list -> Array<String?>(list.size) { list[it] } })
    scheduleFrame()
  }

  // The least contrast a letter keeps with its background, and the colors already worked out for it.
  private var minimumContrast = 1f
  private val readableColors = HashMap<Long, Int>()
  private var handleColor = HANDLE_COLOR
  private var jumpChipBackground = JUMP_CHIP_BACKGROUND
  private var jumpChipArrowColor = JUMP_CHIP_ARROW_COLOR

  private fun brightness(color: Int) =
    0.299 * ((color shr 16) and 0xFF) + 0.587 * ((color shr 8) and 0xFF) + 0.114 * (color and 0xFF)

  private fun readable(foreground: Int, background: Int): Int {
    if (minimumContrast <= 1f) return foreground
    val pair = (foreground.toLong() shl 32) or (background.toLong() and 0xFFFFFFFFL)
    // A program that paints with many colors of its own does not make the list grow without end.
    if (readableColors.size >= 4096 && pair !in readableColors) readableColors.clear()
    return readableColors.getOrPut(pair) { GhosttyVt.nativeReadable(foreground, background, minimumContrast) }
  }

  // ── Output and input ──

  /** A program's output. Its questions to the terminal are answered where it runs, so the engine's answers stay here. */
  fun write(data: ByteArray) {
    if (handle == 0L) return
    GhosttyVt.nativeWrite(handle, data)
    holdBlinkSolid()
    scheduleFrame()
  }

  /** A whole screen in place of what is here. */
  fun show(screen: ByteArray) {
    if (selectionMode || actionMode != null) clearSelection()
    write(AFRESH + screen)
    jumpToEnd()
  }

  fun destroy() {
    if (framePending) {
      Choreographer.getInstance().removeFrameCallback(frameCallback)
      framePending = false
    }
    blinkScheduled = false
    removeCallbacks(blinkRunnable)
    scroller.abortAnimation()
    removeCallbacks(flingRunnable)
    actionMode?.finish()
    if (handle != 0L) {
      GhosttyVt.nativeFree(handle)
      handle = 0
    }
  }

  private fun showKeyboard() {
    if (!isAttachedToWindow) return
    requestFocus()
    val keyboard = context.getSystemService(InputMethodManager::class.java) ?: return
    keyboard.restartInput(this)
    keyboard.showSoftInput(this, 0)
  }

  private fun sendBytes(bytes: ByteArray) {
    if (!typing || handle == 0L || bytes.isEmpty()) return
    if (selectionMode) clearSelection()
    if (awayFromEnd()) jumpToEnd()
    holdBlinkSolid()
    onInput?.invoke(bytes)
  }

  private fun takeModifiers(): Int {
    val held = modifiers
    if (held != 0) {
      modifiers = 0
      onModifiersUsed?.invoke()
    }
    return held
  }

  /** Text from the keyboard or from the app's row of keys. With Ctrl or Alt held, one character is a key press. */
  fun type(text: CharSequence) {
    if (!typing || handle == 0L || text.isEmpty()) return
    if (modifiers != 0 && text.length == 1) {
      val keyCode = keyCodeOf(text[0])
      if (keyCode != KeyEvent.KEYCODE_UNKNOWN) {
        GhosttyVt.nativeEncodeKey(handle, keyCode, PRESS, takeModifiers(), text[0].lowercaseChar().code, null)
          ?.let { sendBytes(it) }
        return
      }
    }
    sendBytes(text.toString().toByteArray(Charsets.UTF_8))
  }

  /** A key without a character of its own, or a chord such as Ctrl+C, from the app's row of keys. */
  fun press(keyCode: Int, meta: Int, character: Int) {
    if (!typing || handle == 0L) return
    GhosttyVt.nativeEncodeKey(handle, keyCode, PRESS, meta or takeModifiers(), character, null)?.let { sendBytes(it) }
  }

  /** Copied text that may run as commands. It waits for the person's yes. */
  private var unsafePaste: ByteArray? = null

  /** Pastes what was copied. When it may run as commands, the app asks the person and calls again with a yes. */
  fun paste(confirmed: Boolean) {
    if (!typing || handle == 0L) return
    val copied = if (confirmed) unsafePaste else copiedText()
    unsafePaste = null
    if (copied == null) return
    if (!confirmed && !GhosttyVt.nativeIsPasteSafe(handle, copied)) {
      unsafePaste = copied
      onUnsafePaste?.invoke()
      return
    }
    val encoded = GhosttyVt.nativeEncodePaste(handle, copied) ?: return
    if (selectionMode) clearSelection() else actionMode?.finish()
    sendBytes(encoded)
  }

  private fun copiedText(): ByteArray? {
    val clip = context.getSystemService(ClipboardManager::class.java)?.primaryClip?.takeIf { it.itemCount > 0 }
    val text = clip?.getItemAt(0)?.coerceToText(context)?.toString()
    return if (text.isNullOrEmpty()) null else text.toByteArray(Charsets.UTF_8)
  }

  // ── Layout ──

  override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
    super.onSizeChanged(w, h, oldw, oldh)
    fitGrid()
  }

  /** Takes over the grid the app asks for and sizes the text to it. */
  fun fitGrid() {
    if (width <= 0 || height <= 0 || handle == 0L) return
    // The keyboard makes the view shorter for a while. The grid keeps the rows it had.
    tallest = if (width == fittedWidth) max(tallest, height) else height
    fittedWidth = width
    val newCols = wantedCols.coerceIn(MIN_CELLS, MAX_CELLS)
    val rescaled = sizeText(width.toFloat() / newCols)
    val newRows = (wantedRows ?: (tallest / cellHeight)).coerceIn(MIN_CELLS, MAX_CELLS)
    val changed = newCols != cols || newRows != rows || bitmap == null
    if (changed || rescaled) {
      cols = newCols
      rows = newRows
      if (selectionMode || actionMode != null) clearSelection()
      GhosttyVt.nativeResize(handle, cols, rows, cellWidth.roundToInt(), cellHeight)
      allocateGridBuffers()
      if (changed) onGrid?.invoke(cols, rows)
    }
    scheduleFrame()
  }

  /** Sizes the text so that a character is as wide as a cell. Says whether that changed anything. */
  private fun sizeText(width: Float): Boolean {
    if (width == cellWidth) return false
    cellWidth = width
    textPaint.textSize = 100f
    val size = 100f * width / textPaint.measureText("M")
    for (paint in arrayOf(textPaint, boldPaint, italicPaint, boldItalicPaint, symbolsPaint)) paint?.textSize = size
    val metrics = textPaint.fontMetrics
    cellHeight = max(1, ceil(metrics.descent - metrics.ascent).toInt())
    baseline = -metrics.ascent
    glyphWidths.clear()
    return true
  }

  private fun allocateGridBuffers() {
    bitmap = Bitmap.createBitmap(max(1, width), rows * cellHeight, Bitmap.Config.ARGB_8888).also {
      bitmapCanvas = Canvas(it).apply { drawColor(defaultBg) }
    }
    val capacity = HEADER_BYTES +
      rows * (ROW_HEADER_BYTES + cols * CELL_RECORD_BYTES + cols * MAX_CELL_TEXT_UNITS * 2 + 4)
    snapshotBuf = ByteBuffer.allocateDirect(capacity).order(ByteOrder.LITTLE_ENDIAN)
    rowChars = CharArray(cols * MAX_CELL_TEXT_UNITS)
    cellFg = IntArray(cols)
    cellBg = IntArray(cols)
    cellTextOff = IntArray(cols)
    cellTextLen = IntArray(cols)
    cellFlags = IntArray(cols)
    rowUsed = BooleanArray(rows)
    rowSelStart = IntArray(rows) { -1 }
    rowSelEnd = IntArray(rows) { -1 }
    rowSelEndWide = BooleanArray(rows)
  }

  private fun roomRows() = max(1, height / cellHeight)

  private fun colAt(x: Float) = (x / cellWidth).toInt().coerceIn(0, cols - 1)

  private fun rowAt(y: Float) = (y / cellHeight).toInt().plus(firstRow).coerceIn(0, rows - 1)

  // ── Scrolling ──

  /** The first row to show so that the end of what is written shows, and the cursor always does. */
  private fun endRow(): Int {
    val lastWritten = max(rowUsed.indexOfLast { it }, cursorY)
    val first = lastWritten + 1 - roomRows()
    return (if (cursorY >= 0) min(first, cursorY) else first).coerceIn(0, max(0, rows - roomRows()))
  }

  /** How many rows of the history lie below what shows. */
  private fun rowsBehind(): Int {
    GhosttyVt.nativeScrollbar(handle)?.let { (total, offset, length) ->
      scrollbarTotal = total
      scrollbarOffset = offset
      scrollbarLen = length
    }
    return (scrollbarTotal - scrollbarOffset - scrollbarLen).toInt()
  }

  private fun awayFromEnd() = !following && (scrollbarOffset + scrollbarLen < scrollbarTotal || firstRow < endRow())

  private fun jumpToEnd() {
    if (handle == 0L) return
    scroller.abortAnimation()
    GhosttyVt.nativeScrollToBottom(handle)
    following = true
    scheduleFrame()
  }

  private fun scrollBy(distance: Float, touch: MotionEvent? = null) {
    scrollAccum += distance
    val step = (scrollAccum / cellHeight).toInt()
    if (step == 0) return
    scrollAccum -= step * cellHeight
    // Pan any rows hidden by the keyboard first. An alternate screen has no
    // local history. The program that requested mouse input scrolls it instead.
    if (touch != null && !selectionMode && GhosttyVt.nativeWantsWheel(handle)) {
      val within = step.coerceIn(-firstRow, max(0, endRow() - firstRow))
      firstRow += within
      following = firstRow >= endRow()
      if (within != 0) {
        lastScrollActivityAt = SystemClock.uptimeMillis()
        scheduleFrame()
      }
      wheelAccum += (step - within) * cellHeight
      val notch = max(cellHeight.toFloat(), 22f * resources.displayMetrics.density)
      val count = (wheelAccum / notch).toInt()
      if (count != 0) {
        wheelAccum -= count * notch
        wheel(touch, count)
      }
      return
    }
    // Up: the rows of the grid that did not fit, then the history. Down: the other way round.
    if (step < 0) {
      val within = max(step, -firstRow)
      firstRow += within
      if (step < within) GhosttyVt.nativeScroll(handle, step - within)
    } else {
      val history = min(step, rowsBehind())
      if (history > 0) GhosttyVt.nativeScroll(handle, history)
      firstRow = min(max(firstRow, endRow()), firstRow + step - history)
    }
    following = rowsBehind() == 0 && firstRow >= endRow()
    lastScrollActivityAt = SystemClock.uptimeMillis()
    scheduleFrame()
  }

  private fun wheel(event: MotionEvent, count: Int) {
    val bytes = GhosttyVt.nativeWheel(handle, count < 0, colAt(event.x), rowAt(event.y)) ?: return
    // The wire carries UTF-8. A legacy binary mouse code must never turn into typed replacement characters.
    if (!String(bytes, Charsets.UTF_8).toByteArray(Charsets.UTF_8).contentEquals(bytes)) return
    val length = bytes.size * min(8, abs(count))
    onWheel?.invoke(ByteArray(length) { bytes[it % bytes.size] })
  }

  // A trackpad or the emulator's mouse wheel may arrive without a touch stream.
  override fun onGenericMotionEvent(event: MotionEvent): Boolean {
    if (event.actionMasked != MotionEvent.ACTION_SCROLL || handle == 0L) return super.onGenericMotionEvent(event)
    val amount = -event.getAxisValue(MotionEvent.AXIS_VSCROLL)
    if (amount == 0f) return super.onGenericMotionEvent(event)
    scroller.abortAnimation()
    if (!selectionMode && GhosttyVt.nativeWantsWheel(handle)) {
      wheel(event, if (amount > 0) max(1, amount.roundToInt()) else min(-1, amount.roundToInt()))
    } else scrollBy(amount * cellHeight * 3)
    return true
  }

  // ── Painting ──

  private fun scheduleFrame() {
    if (framePending) return
    framePending = true
    Choreographer.getInstance().postFrameCallback(frameCallback)
  }

  private fun renderFrame() {
    val buf = snapshotBuf ?: return
    val canvas = bitmapCanvas ?: return
    if (handle == 0L) return

    val rowCount = GhosttyVt.nativeSnapshot(handle, buf)
    if (rowCount < 0) return
    rowsBehind()

    buf.position(0)
    buf.int // version
    val dirtyKind = buf.int
    val snapCols = buf.int
    buf.int // rows
    defaultBg = buf.int
    defaultFg = buf.int
    cursorX = buf.int
    cursorY = buf.int
    cursorStyle = buf.int
    cursorVisible = buf.int != 0
    buf.int // row count (== rowCount)
    cursorBlinks = buf.int != 0
    cursorColor = buf.int
    syncBlinkTimer()

    if (dirtyKind == DIRTY_FULL) canvas.drawColor(defaultBg)
    repeat(rowCount) { drawRowRecord(buf, canvas, snapCols) }
    if (following) firstRow = endRow()
    syncSelectionUi()
    invalidate()
  }

  private fun drawRowRecord(buf: ByteBuffer, canvas: Canvas, snapCols: Int) {
    val rowIndex = buf.int
    val selStart = buf.int
    val selEnd = buf.int
    val textUnits = buf.int
    if (rowIndex < rowSelStart.size) {
      rowSelStart[rowIndex] = selStart
      rowSelEnd[rowIndex] = selEnd
      rowSelEndWide[rowIndex] = false
    }
    val cellsPos = buf.position()
    val textPos = cellsPos + snapCols * CELL_RECORD_BYTES

    buf.position(textPos)
    if (textUnits > rowChars.size) rowChars = CharArray(textUnits)
    for (i in 0 until textUnits) rowChars[i] = buf.char
    val nextRecord = textPos + textUnits * 2 + if (textUnits % 2 != 0) 2 else 0

    buf.position(cellsPos)
    var used = false
    val colCount = minOf(snapCols, cellFg.size)
    for (col in 0 until snapCols) {
      val fg = buf.int
      val bg = buf.int
      val textOff = buf.short.toInt() and 0xFFFF
      val textLen = buf.short.toInt() and 0xFFFF
      val flags = buf.short.toInt() and 0xFFFF
      buf.short // pad
      if (col >= colCount) continue
      if (col == selEnd && flags and FLAG_WIDE != 0 && rowIndex < rowSelEndWide.size) {
        rowSelEndWide[rowIndex] = true
      }
      val selected = selStart >= 0 && col >= selStart && col <= selEnd
      var effFg = if (flags and FLAG_FG_DEFAULT != 0) defaultFg else fg
      var effBg = if (flags and FLAG_BG_NONE != 0) defaultBg else bg
      if (flags and FLAG_INVERSE != 0) {
        val tmp = effFg
        effFg = effBg
        effBg = tmp
      }
      if (selected) {
        val themed = selectionBg
        if (themed != null) {
          effBg = themed
        } else {
          val tmp = effFg
          effFg = effBg
          effBg = tmp
        }
      }
      if (textLen > 0 && rowChars[textOff] != ' ' || effBg != defaultBg) used = true
      cellFg[col] = readable(effFg, effBg)
      cellBg[col] = effBg
      cellTextOff[col] = textOff
      cellTextLen[col] = textLen
      cellFlags[col] = flags
    }
    buf.position(nextRecord)
    if (rowIndex < rowUsed.size) rowUsed[rowIndex] = used

    val top = rowIndex * cellHeight
    val bottom = top + cellHeight

    // Background pass: row clear, then per-cell backgrounds.
    fillPaint.color = defaultBg
    canvas.drawRect(0f, top.toFloat(), canvas.width.toFloat(), bottom.toFloat(), fillPaint)
    var first = 0
    while (first < colCount) {
      // Neighbours of one colour are one rectangle. A wide character's second cell has the colour of its first.
      var last = first
      while (last + 1 < colCount && (cellBg[last + 1] == cellBg[first] || cellFlags[last + 1] and FLAG_SPACER != 0)) last++
      if (cellBg[first] != defaultBg) {
        fillPaint.color = cellBg[first]
        val left = (first * cellWidth).roundToInt().toFloat()
        val right = ((last + 1) * cellWidth).roundToInt().toFloat()
        canvas.drawRect(left, top.toFloat(), right, bottom.toFloat(), fillPaint)
      }
      first = last + 1
    }

    // Text pass.
    for (col in 0 until colCount) {
      val flags = cellFlags[col]
      if (cellTextLen[col] == 0 || flags and FLAG_SPACER != 0 || flags and FLAG_INVISIBLE != 0) continue
      val code = Character.codePointAt(rowChars, cellTextOff[col])
      val style = when {
        symbolsPaint != null && (code in PUA_BMP_FIRST..PUA_BMP_LAST || code >= PUA_SUPPLEMENTARY_FIRST) -> 4
        else -> flags and (FLAG_BOLD or FLAG_ITALIC)
      }
      val paint = when (style) {
        4 -> symbolsPaint ?: textPaint
        FLAG_BOLD or FLAG_ITALIC -> boldItalicPaint
        FLAG_BOLD -> boldPaint
        FLAG_ITALIC -> italicPaint
        else -> textPaint
      }
      paint.color = cellFg[col]
      if (flags and FLAG_FAINT != 0) paint.alpha = FAINT_ALPHA
      val x = col * cellWidth
      val room = roomOf(col)
      if (!shapes.draw(canvas, code, x, room, top, bottom, paint.color)) {
        // A symbol before a space may take some of it. Most symbols are drawn for wider cells than a terminal's.
        val spare = if (col + 1 < colCount && isBlank(col + 1)) SYMBOL_OVERHANG * cellWidth else 0f
        drawGlyph(canvas, col, code, style, x, room, spare, top, paint)
      }
      if (flags and FLAG_UNDERLINE != 0) canvas.drawRect(x, bottom - underlineThickness, x + room, bottom.toFloat(), paint)
      if (flags and FLAG_STRIKETHROUGH != 0) {
        val middle = top + cellHeight / 2f
        canvas.drawRect(x, middle - underlineThickness / 2, x + room, middle + underlineThickness / 2, paint)
      }
      paint.alpha = 255
    }
  }

  private fun roomOf(col: Int) = if (cellFlags[col] and FLAG_WIDE != 0) cellWidth * 2 else cellWidth

  private fun isBlank(col: Int) =
    cellFlags[col] and FLAG_SPACER == 0 && (cellTextLen[col] == 0 || rowChars[cellTextOff[col]] == ' ')

  private fun drawGlyph(
    canvas: Canvas, col: Int, code: Int, style: Int, x: Float, room: Float, spare: Float, top: Int, paint: Paint
  ) {
    var chars = rowChars
    var start = cellTextOff[col]
    var length = cellTextLen[col]
    if (code < SYMBOLS_FIRST) {
      canvas.drawText(chars, start, length, x, top + baseline, paint)
      return
    }
    // A symbol comes from one of the phone's other fonts. In a single cell it is a character, not a coloured picture.
    if (length == 1 && room == cellWidth) {
      symbol[0] = rowChars[start]
      symbol[1] = TEXT_PRESENTATION
      chars = symbol
      start = 0
      length = 2
    }
    val key = code shl 3 or style
    var width = glyphWidths.get(key, -1)
    if (width < 0) {
      width = paint.measureText(chars, start, length).roundToInt()
      glyphWidths.put(key, width)
    }
    if (width <= room + 1) {
      canvas.drawText(chars, start, length, x + max(0f, (room - width) / 2), top + baseline, paint)
      return
    }
    // Wider than its cell: it takes the spare room, and shrinks if that is not enough.
    val scale = min(1f, (room + spare) / width)
    canvas.save()
    canvas.scale(scale, scale, x, top + cellHeight / 2f)
    canvas.drawText(chars, start, length, x, top + baseline, paint)
    canvas.restore()
  }

  override fun onDraw(canvas: Canvas) {
    canvas.drawColor(defaultBg)
    canvas.save()
    canvas.translate(0f, -(firstRow * cellHeight).toFloat())
    bitmap?.let { canvas.drawBitmap(it, 0f, 0f, null) }
    drawCursor(canvas)
    drawSelectionHandles(canvas)
    canvas.restore()
    drawScrollIndicator(canvas)
    drawJumpToEndChip(canvas)
  }

  private fun drawScrollIndicator(canvas: Canvas) {
    val total = scrollbarTotal - scrollbarLen + rows
    if (total <= roomRows()) return
    val elapsed = SystemClock.uptimeMillis() - lastScrollActivityAt
    if (elapsed > SCROLLBAR_FADE_END_MS) return
    val density = resources.displayMetrics.density
    val thick = 3 * density
    val right = width - 2 * density
    val top = height.toFloat() * (scrollbarOffset + firstRow) / total
    val length = max(16 * density, height.toFloat() * roomRows() / total)
    scrollbarPaint.color = SCROLLBAR_COLOR
    scrollbarPaint.alpha = if (elapsed <= SCROLLBAR_FADE_START_MS) {
      255
    } else {
      (255 * (SCROLLBAR_FADE_END_MS - elapsed) / (SCROLLBAR_FADE_END_MS - SCROLLBAR_FADE_START_MS)).toInt()
    }
    canvas.drawRoundRect(
      right - thick, top, right, (top + length).coerceAtMost(height.toFloat()), thick / 2, thick / 2, scrollbarPaint
    )
    invalidate()
  }

  private fun jumpChipCenter(): Pair<Float, Float> {
    val density = resources.displayMetrics.density
    return Pair(width - 32 * density, height - 32 * density)
  }

  private fun drawJumpToEndChip(canvas: Canvas) {
    if (!awayFromEnd()) return
    val density = resources.displayMetrics.density
    val (cx, cy) = jumpChipCenter()
    val radius = JUMP_CHIP_RADIUS_DP * density
    jumpChipPaint.style = Paint.Style.FILL
    jumpChipPaint.color = jumpChipBackground
    canvas.drawCircle(cx, cy, radius, jumpChipPaint)
    // Downward chevron.
    val span = radius * 0.45f
    jumpChipArrow.reset()
    jumpChipArrow.moveTo(cx - span, cy - span * 0.5f)
    jumpChipArrow.lineTo(cx, cy + span * 0.5f)
    jumpChipArrow.lineTo(cx + span, cy - span * 0.5f)
    jumpChipPaint.style = Paint.Style.STROKE
    jumpChipPaint.strokeWidth = 2 * density
    jumpChipPaint.color = jumpChipArrowColor
    canvas.drawPath(jumpChipArrow, jumpChipPaint)
  }

  // ── Cursor ──

  private fun drawCursor(canvas: Canvas) {
    if (!cursorVisible || cursorX < 0 || cursorY < 0) return
    if (blinkScheduled && !blinkPhaseOn) return
    val x = cursorX * cellWidth
    val top = (cursorY * cellHeight).toFloat()
    val bottom = top + cellHeight
    cursorPaint.color = if (cursorColor != 0) cursorColor else defaultFg
    cursorPaint.style = Paint.Style.FILL
    when {
      // An outline while keys do not go here, the way a terminal shows its cursor when another window has the keyboard.
      !typing || cursorStyle == CURSOR_STYLE_BLOCK_HOLLOW -> {
        cursorPaint.style = Paint.Style.STROKE
        cursorPaint.strokeWidth = underlineThickness
        val inset = underlineThickness / 2
        canvas.drawRect(x + inset, top + inset, x + cellWidth - inset, bottom - inset, cursorPaint)
      }
      cursorStyle == CURSOR_STYLE_BAR -> canvas.drawRect(x, top, x + underlineThickness * 2, bottom, cursorPaint)
      cursorStyle == CURSOR_STYLE_UNDERLINE ->
        canvas.drawRect(x, bottom - underlineThickness * 2, x + cellWidth, bottom, cursorPaint)
      else -> {
        cursorPaint.alpha = 170
        canvas.drawRect(x, top, x + cellWidth, bottom, cursorPaint)
        cursorPaint.alpha = 255
      }
    }
  }

  private fun wantsBlink(): Boolean {
    return typing && cursorBlinks && cursorVisible && isAttachedToWindow && hasWindowFocus() &&
      Settings.Global.getFloat(context.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) != 0f
  }

  private fun syncBlinkTimer() {
    val wants = wantsBlink()
    if (wants && !blinkScheduled) {
      blinkScheduled = true
      postDelayed(blinkRunnable, BLINK_INTERVAL_MS)
    } else if (!wants && blinkScheduled) {
      blinkScheduled = false
      removeCallbacks(blinkRunnable)
      if (!blinkPhaseOn) {
        blinkPhaseOn = true
        invalidate()
      }
    }
  }

  /** Shows a solid cursor and starts the blink over, after any input or output. */
  private fun holdBlinkSolid() {
    if (!blinkPhaseOn) {
      blinkPhaseOn = true
      invalidate()
    }
    if (blinkScheduled) {
      removeCallbacks(blinkRunnable)
      postDelayed(blinkRunnable, BLINK_INTERVAL_MS)
    }
  }

  override fun onWindowFocusChanged(hasWindowFocus: Boolean) {
    super.onWindowFocusChanged(hasWindowFocus)
    syncBlinkTimer()
  }

  override fun onAttachedToWindow() {
    super.onAttachedToWindow()
    syncBlinkTimer()
  }

  override fun onDetachedFromWindow() {
    super.onDetachedFromWindow()
    syncBlinkTimer()
  }

  // ── Selection ──

  /** Top-left and bottom-right cells of the selection that shows, or null. */
  private fun selectionBounds(): IntArray? {
    val top = rowSelStart.indexOfFirst { it >= 0 }
    if (top < 0) return null
    val bottom = rowSelStart.indexOfLast { it >= 0 }
    return intArrayOf(top, rowSelStart[top], bottom, rowSelEnd[bottom])
  }

  /** Extra columns the end handle shifts right when the last cell is wide. */
  private fun selEndExtraCols(row: Int): Int = if (row < rowSelEndWide.size && rowSelEndWide[row]) 1 else 0

  private fun syncSelectionUi() {
    if (!selectionMode) return
    if (selectionBounds() == null) {
      // Scrolled out of sight, or collapsed: drop the whole selection, so what shows and what is selected agree.
      clearSelection()
    } else {
      actionMode?.invalidateContentRect()
    }
  }

  private fun clearSelection() {
    if (handle != 0L) GhosttyVt.nativeClearSelection(handle)
    selectionMode = false
    draggingHandle = HANDLE_NONE
    actionMode?.finish()
    scheduleFrame()
  }

  private fun selectAllContent() {
    if (handle == 0L) return
    if (GhosttyVt.nativeSelectAll(handle)) {
      selectionMode = true
      scheduleFrame()
      actionMode?.invalidate()
    }
  }

  private fun copySelection() {
    if (handle == 0L) return
    val bytes = GhosttyVt.nativeSelectionText(handle) ?: return
    context.getSystemService(ClipboardManager::class.java)
      ?.setPrimaryClip(ClipData.newPlainText("terminal", String(bytes, Charsets.UTF_8)))
    clearSelection()
  }

  private fun startTerminalActionMode() {
    val current = actionMode
    if (current != null) {
      current.invalidate()
      current.invalidateContentRect()
      return
    }
    actionMode = startActionMode(
      object : ActionMode.Callback2() {
        override fun onCreateActionMode(mode: ActionMode, menu: Menu): Boolean {
          menu.add(Menu.NONE, MENU_COPY, 0, android.R.string.copy)
          menu.add(Menu.NONE, MENU_PASTE, 1, android.R.string.paste)
          menu.add(Menu.NONE, MENU_SELECT_ALL, 2, android.R.string.selectAll)
          return true
        }

        override fun onPrepareActionMode(mode: ActionMode, menu: Menu): Boolean {
          menu.findItem(MENU_COPY)?.isVisible = selectionMode
          menu.findItem(MENU_PASTE)?.isVisible = typing
          return true
        }

        override fun onActionItemClicked(mode: ActionMode, item: MenuItem): Boolean {
          when (item.itemId) {
            MENU_COPY -> copySelection()
            MENU_PASTE -> paste(confirmed = false)
            MENU_SELECT_ALL -> selectAllContent()
            else -> return false
          }
          return true
        }

        override fun onDestroyActionMode(mode: ActionMode) {
          actionMode = null
        }

        override fun onGetContentRect(mode: ActionMode, view: View, outRect: Rect) {
          outRect.set(selectionContentRect())
          outRect.offset(0, -firstRow * cellHeight)
        }
      },
      ActionMode.TYPE_FLOATING
    )
  }

  private fun selectionContentRect(): Rect {
    val bounds = selectionBounds() ?: return Rect(
      (lastPressCol * cellWidth).toInt(),
      lastPressRow * cellHeight,
      ((lastPressCol + 1) * cellWidth).toInt(),
      (lastPressRow + 1) * cellHeight
    )
    val (top, topCol, bottom, bottomCol) = bounds
    val singleRow = top == bottom
    return Rect(
      if (singleRow) (topCol * cellWidth).toInt() else 0,
      top * cellHeight,
      if (singleRow) ((bottomCol + 1 + selEndExtraCols(bottom)) * cellWidth).toInt() else width,
      (bottom + 1) * cellHeight
    )
  }

  /** Which handle is under the touch. It also sets the cell the drag starts from. */
  private fun hitTestHandle(x: Float, y: Float): Int {
    val bounds = selectionBounds() ?: return HANDLE_NONE
    val (top, topCol, bottom, bottomCol) = bounds
    val slop = HANDLE_HIT_SLOP_DP * resources.displayMetrics.density
    val toStart = hypot(x - topCol * cellWidth, y - ((top + 1) * cellHeight + handleRadius))
    val toEnd = hypot(
      x - (bottomCol + 1 + selEndExtraCols(bottom)) * cellWidth, y - ((bottom + 1) * cellHeight + handleRadius)
    )
    return when {
      toEnd <= slop && toEnd <= toStart -> {
        dragAnchorCol = topCol
        dragAnchorRow = top
        dragBiasRows = 1
        HANDLE_END
      }
      toStart <= slop -> {
        dragAnchorCol = bottomCol
        dragAnchorRow = bottom
        dragBiasRows = 1
        HANDLE_START
      }
      else -> HANDLE_NONE
    }
  }

  private fun dragSelection(x: Float, y: Float) {
    if (handle == 0L) return
    val row = (rowAt(y) - dragBiasRows).coerceIn(0, rows - 1)
    GhosttyVt.nativeSetSelection(handle, dragAnchorCol, dragAnchorRow, colAt(x), row)
    magnifier?.show(x, y)
    scheduleFrame()
  }

  private fun drawSelectionHandles(canvas: Canvas) {
    if (!selectionMode) return
    val bounds = selectionBounds() ?: return
    val (top, topCol, bottom, bottomCol) = bounds
    handlePaint.color = handleColor
    drawSelectionHandle(canvas, topCol * cellWidth, ((top + 1) * cellHeight).toFloat())
    drawSelectionHandle(
      canvas, (bottomCol + 1 + selEndExtraCols(bottom)) * cellWidth, ((bottom + 1) * cellHeight).toFloat()
    )
  }

  private fun drawSelectionHandle(canvas: Canvas, x: Float, y: Float) {
    val stem = max(2f, resources.displayMetrics.density * 2)
    canvas.drawRect(x - stem / 2, y - cellHeight / 3f, x + stem / 2, y + handleRadius, handlePaint)
    canvas.drawCircle(x, y + handleRadius, handleRadius, handlePaint)
  }

  // ── Touch and keys ──

  override fun onTouchEvent(event: MotionEvent): Boolean {
    if (event.pointerCount > 1 || event.actionMasked == MotionEvent.ACTION_CANCEL) wheelGesture = false
    if (event.actionMasked == MotionEvent.ACTION_DOWN) {
      scroller.abortAnimation()
      parent?.requestDisallowInterceptTouchEvent(true)
    }
    scaleDetector.onTouchEvent(event)
    if (scaleDetector.isInProgress) {
      if (draggingHandle != HANDLE_NONE) {
        draggingHandle = HANDLE_NONE
        magnifier?.dismiss()
      }
      // Keep the other detector's stream whole. Its callbacks check isInProgress.
      gestureDetector.onTouchEvent(event)
      return true
    }
    if (selectionMode) {
      when (event.actionMasked) {
        MotionEvent.ACTION_DOWN -> {
          draggingHandle = hitTestHandle(event.x, event.y + firstRow * cellHeight)
          if (draggingHandle != HANDLE_NONE) {
            // Hide the toolbar while dragging. It comes back on release.
            actionMode?.finish()
            return true
          }
        }
        MotionEvent.ACTION_MOVE -> if (draggingHandle != HANDLE_NONE) {
          dragSelection(event.x, event.y)
          return true
        }
        MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> if (draggingHandle != HANDLE_NONE) {
          draggingHandle = HANDLE_NONE
          magnifier?.dismiss()
          startTerminalActionMode()
          return true
        }
      }
    }
    return gestureDetector.onTouchEvent(event) || super.onTouchEvent(event)
  }

  override fun onCheckIsTextEditor(): Boolean = typing

  override fun onCreateInputConnection(outAttrs: EditorInfo): InputConnection? {
    if (!typing) return null
    // A visible password with no suggestions: the keyboard sends each letter at once and corrects nothing, and
    // languages that compose their characters still can.
    outAttrs.inputType = InputType.TYPE_CLASS_TEXT or
      InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD or
      InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
    outAttrs.imeOptions = EditorInfo.IME_ACTION_NONE or
      EditorInfo.IME_FLAG_NO_FULLSCREEN or
      EditorInfo.IME_FLAG_NO_EXTRACT_UI
    return TerminalInputConnection()
  }

  override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean = handleKeyEvent(event) || super.onKeyDown(keyCode, event)

  override fun onKeyUp(keyCode: Int, event: KeyEvent): Boolean = handleKeyEvent(event) || super.onKeyUp(keyCode, event)

  private fun handleKeyEvent(event: KeyEvent): Boolean {
    if (!typing || handle == 0L) return false
    @Suppress("DEPRECATION")
    if (event.action == KeyEvent.ACTION_MULTIPLE && event.characters != null) {
      type(event.characters)
      return true
    }
    val action = when (event.action) {
      KeyEvent.ACTION_DOWN -> if (event.repeatCount > 0) REPEAT else PRESS
      KeyEvent.ACTION_UP -> RELEASE
      else -> return false
    }
    // Back closes the keyboard and the page. It is never a key of the terminal.
    if (event.keyCode == KeyEvent.KEYCODE_BACK) return false
    val metaState = event.metaState or if (action == PRESS && !KeyEvent.isModifierKey(event.keyCode)) takeModifiers() else 0
    val unicode = event.getUnicodeChar(metaState and (KeyEvent.META_CTRL_MASK or KeyEvent.META_META_MASK).inv())
    val utf8 = if (unicode != 0 && unicode and KeyCharacterMap.COMBINING_ACCENT == 0) {
      String(Character.toChars(unicode)).toByteArray(Charsets.UTF_8)
    } else {
      null
    }
    val bytes = GhosttyVt.nativeEncodeKey(handle, event.keyCode, action, metaState, event.getUnicodeChar(0), utf8)
    if (bytes == null || bytes.isEmpty()) return false
    sendBytes(bytes)
    return true
  }

  private inner class TerminalInputConnection : BaseInputConnection(this@TerminalView, false) {
    override fun commitText(text: CharSequence, newCursorPosition: Int): Boolean {
      type(text)
      return super.commitText("", newCursorPosition)
    }

    override fun deleteSurroundingText(beforeLength: Int, afterLength: Int): Boolean {
      repeat(beforeLength) { pressAndRelease(KeyEvent.KEYCODE_DEL) }
      return true
    }

    override fun performEditorAction(actionCode: Int): Boolean {
      pressAndRelease(KeyEvent.KEYCODE_ENTER)
      return true
    }

    private fun pressAndRelease(keyCode: Int) {
      sendKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, keyCode))
      sendKeyEvent(KeyEvent(KeyEvent.ACTION_UP, keyCode))
    }

    override fun sendKeyEvent(event: KeyEvent): Boolean = handleKeyEvent(event) || super.sendKeyEvent(event)
  }

  companion object {
    /** The key a character sits on, for a chord such as Ctrl+C. */
    fun keyCodeOf(character: Char): Int = when (val lower = character.lowercaseChar()) {
      in 'a'..'z' -> KeyEvent.KEYCODE_A + (lower - 'a')
      in '0'..'9' -> KeyEvent.KEYCODE_0 + (lower - '0')
      ' ' -> KeyEvent.KEYCODE_SPACE
      '[' -> KeyEvent.KEYCODE_LEFT_BRACKET
      ']' -> KeyEvent.KEYCODE_RIGHT_BRACKET
      '-' -> KeyEvent.KEYCODE_MINUS
      '=' -> KeyEvent.KEYCODE_EQUALS
      '\\' -> KeyEvent.KEYCODE_BACKSLASH
      '/' -> KeyEvent.KEYCODE_SLASH
      '.' -> KeyEvent.KEYCODE_PERIOD
      ',' -> KeyEvent.KEYCODE_COMMA
      ';' -> KeyEvent.KEYCODE_SEMICOLON
      '\'' -> KeyEvent.KEYCODE_APOSTROPHE
      '`' -> KeyEvent.KEYCODE_GRAVE
      else -> KeyEvent.KEYCODE_UNKNOWN
    }

    private const val INITIAL_COLS = 80
    private const val INITIAL_ROWS = 24
    private const val MIN_CELLS = 2
    private const val MAX_CELLS = 500
    // The engine counts its history in bytes, although its header says lines. This is over 5,000 lines of 200 columns.
    private const val HISTORY_BYTES = 10_000_000L
    private const val BLINK_INTERVAL_MS = 600L

    // A full reset, then the view's own colours for text, background and cursor. A reset alone keeps those a program set.
    private val AFRESH = "\u001bc\u001b]110\u0007\u001b]111\u0007\u001b]112\u0007".toByteArray()

    private const val PINCH_STEP = 1.2f
    private const val FAINT_ALPHA = 160
    private const val SYMBOLS_FONT = "SymbolsNerdFontMono-Regular.ttf"

    private const val RELEASE = 0
    private const val PRESS = 1
    private const val REPEAT = 2

    // The phone's terminal font has the characters below this one. From here on they may come from another font.
    private const val SYMBOLS_FIRST = 0x2010
    private const val SYMBOL_OVERHANG = 0.4f
    private const val TEXT_PRESENTATION = '︎'

    // Where the Nerd Fonts keep their icons: Unicode's private-use areas.
    private const val PUA_BMP_FIRST = 0xE000
    private const val PUA_BMP_LAST = 0xF8FF
    private const val PUA_SUPPLEMENTARY_FIRST = 0xF0000

    private const val HANDLE_NONE = 0
    private const val HANDLE_START = 1
    private const val HANDLE_END = 2
    private const val HANDLE_RADIUS_DP = 8f
    private const val HANDLE_HIT_SLOP_DP = 24f
    private const val HANDLE_COLOR = 0xFF98A5FF.toInt()
    private const val HANDLE_COLOR_LIGHT = 0xFF4350CF.toInt()

    private const val MENU_COPY = 1
    private const val MENU_PASTE = 2
    private const val MENU_SELECT_ALL = 3

    private const val SCROLLBAR_FADE_START_MS = 800L
    private const val SCROLLBAR_FADE_END_MS = 1400L
    private const val SCROLLBAR_COLOR = 0xB3AAAAAA.toInt()
    private const val JUMP_CHIP_RADIUS_DP = 18f
    private const val JUMP_CHIP_BACKGROUND = 0xE61E2330.toInt()
    private const val JUMP_CHIP_ARROW_COLOR = 0xFFE9ECF5.toInt()
    private const val JUMP_CHIP_BACKGROUND_LIGHT = 0xEBFFFFFF.toInt()
    private const val JUMP_CHIP_ARROW_COLOR_LIGHT = 0xFF161A24.toInt()

    // The layout of a snapshot, see ghostty_jni.cpp.
    private const val HEADER_BYTES = 52
    private const val ROW_HEADER_BYTES = 16
    private const val CELL_RECORD_BYTES = 16
    private const val MAX_CELL_TEXT_UNITS = 32
    private const val DIRTY_FULL = 2

    private const val CURSOR_STYLE_BAR = 0
    private const val CURSOR_STYLE_BLOCK = 1
    private const val CURSOR_STYLE_UNDERLINE = 2
    private const val CURSOR_STYLE_BLOCK_HOLLOW = 3

    private const val FLAG_BOLD = 1 shl 0
    private const val FLAG_ITALIC = 1 shl 1
    private const val FLAG_FAINT = 1 shl 2
    private const val FLAG_UNDERLINE = 1 shl 3
    private const val FLAG_STRIKETHROUGH = 1 shl 4
    private const val FLAG_INVERSE = 1 shl 5
    private const val FLAG_INVISIBLE = 1 shl 6
    private const val FLAG_WIDE = 1 shl 7
    private const val FLAG_SPACER = 1 shl 8
    private const val FLAG_FG_DEFAULT = 1 shl 9
    private const val FLAG_BG_NONE = 1 shl 10
  }
}
