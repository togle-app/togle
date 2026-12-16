package app.togle.terminal

import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/**
 * Characters drawn as shapes. Box lines and blocks reach the edges of their cells: a font draws them at a size of its
 * own, which leaves gaps between the rows, so frames come apart and bars get stripes. The player symbols that coding
 * agents print are missing from the phone's fonts, or come as coloured pictures.
 */
internal class CellShapes {
  // No smoothing: the edges of two neighbours meet on the same pixel.
  private val fill = Paint().apply { isAntiAlias = false }
  private val smooth = Paint(Paint.ANTI_ALIAS_FLAG)
  private val curve = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE }
  private val path = Path()

  /** Draws [code] into its cell. False means this is no such character, and the font should draw it. */
  fun draw(canvas: Canvas, code: Int, x: Float, width: Float, top: Int, bottom: Int, color: Int): Boolean {
    if (code !in BOXES && code !in PLAYER && code != CORNER) return false
    val left = x.roundToInt()
    val right = (x + width).roundToInt()
    // From the width every cell shares, not from this cell's pixels: a long line keeps one thickness.
    val thin = max(1, (width / 8).roundToInt())
    fill.color = color
    return when {
      code in PLAYER -> player(canvas, code, x, width, top, bottom, color)
      code == CORNER -> corner(canvas, left, top, right, bottom, thin)
      code >= BLOCKS -> block(canvas, code, left, top, right, bottom)
      code in ARCS -> arc(canvas, code, left, top, right, bottom, thin, color)
      else -> lines(canvas, code, left, top, right, bottom, thin)
    }
  }

  private fun rect(canvas: Canvas, left: Int, top: Int, right: Int, bottom: Int) =
    canvas.drawRect(left.toFloat(), top.toFloat(), right.toFloat(), bottom.toFloat(), fill)

  /** U+23BF, the corner that ties a result to the step above it. */
  private fun corner(canvas: Canvas, left: Int, top: Int, right: Int, bottom: Int, thin: Int): Boolean {
    val middle = (left + right) / 2 - thin / 2
    val foot = top + (bottom - top) * 5 / 8
    rect(canvas, middle, top, middle + thin, foot)
    rect(canvas, middle, foot - thin, right, foot)
    return true
  }

  /** Play, pause, stop and record. They are as wide as a letter and stand in the middle of the row. */
  private fun player(canvas: Canvas, code: Int, x: Float, width: Float, top: Int, bottom: Int, color: Int): Boolean {
    val half = width * 0.42f
    val middle = x + width / 2
    val centre = (top + bottom) / 2f
    smooth.color = color
    path.reset()
    when (code) {
      0x23F4, 0x23F5 -> {
        val tip = if (code == 0x23F5) half else -half
        path.moveTo(middle - tip, centre - half * 1.15f)
        path.lineTo(middle + tip, centre)
        path.lineTo(middle - tip, centre + half * 1.15f)
      }
      0x23F6, 0x23F7 -> {
        val tip = if (code == 0x23F7) half else -half
        path.moveTo(middle - half * 1.15f, centre - tip)
        path.lineTo(middle, centre + tip)
        path.lineTo(middle + half * 1.15f, centre - tip)
      }
      0x23F8 -> {
        path.addRect(middle - half, centre - half * 1.1f, middle - half * 0.25f, centre + half * 1.1f, Path.Direction.CW)
        path.addRect(middle + half * 0.25f, centre - half * 1.1f, middle + half, centre + half * 1.1f, Path.Direction.CW)
      }
      0x23F9 -> path.addRect(middle - half, centre - half, middle + half, centre + half, Path.Direction.CW)
      else -> path.addCircle(middle, centre, half, Path.Direction.CW)
    }
    canvas.drawPath(path, smooth)
    return true
  }

  private fun lines(canvas: Canvas, code: Int, left: Int, top: Int, right: Int, bottom: Int, thin: Int): Boolean {
    val middle = (left + right) / 2
    val centre = (top + bottom) / 2
    DASHES[code]?.let { (parts, weight, upright) ->
      val thick = thin * weight
      val length = if (upright == 1) bottom - top else right - left
      for (part in 0 until parts) {
        val from = length * part / parts + length / parts / 5
        val to = length * (part + 1) / parts - length / parts / 5
        if (upright == 1) rect(canvas, middle - thick / 2, top + from, middle - thick / 2 + thick, top + to)
        else rect(canvas, left + from, centre - thick / 2, left + to, centre - thick / 2 + thick)
      }
      return true
    }
    val arms = arms(code) ?: return false
    val (toLeft, toTop, toRight, toBottom) = arms.map { (it - '0') * thin }
    // An arm reaches across the line it meets, so a corner is closed.
    val across = max(toTop, toBottom)
    val along = max(toLeft, toRight)
    val joinLeft = if (across > 0) middle - across / 2 else middle
    val joinRight = if (across > 0) joinLeft + across else middle
    val joinTop = if (along > 0) centre - along / 2 else centre
    val joinBottom = if (along > 0) joinTop + along else centre
    if (toLeft > 0) rect(canvas, left, centre - toLeft / 2, joinRight, centre - toLeft / 2 + toLeft)
    if (toRight > 0) rect(canvas, joinLeft, centre - toRight / 2, right, centre - toRight / 2 + toRight)
    if (toTop > 0) rect(canvas, middle - toTop / 2, top, middle - toTop / 2 + toTop, joinBottom)
    if (toBottom > 0) rect(canvas, middle - toBottom / 2, joinTop, middle - toBottom / 2 + toBottom, bottom)
    return true
  }

  private fun arc(
    canvas: Canvas, code: Int, left: Int, top: Int, right: Int, bottom: Int, thin: Int, color: Int
  ): Boolean {
    // The middle of the straight lines this one continues.
    val middle = (left + right) / 2 - thin / 2 + thin / 2f
    val centre = (top + bottom) / 2 - thin / 2 + thin / 2f
    val toRight = code == 0x256D || code == 0x2570
    val down = code == 0x256D || code == 0x256E
    val endX = (if (toRight) right else left).toFloat()
    val endY = (if (down) bottom else top).toFloat()
    val radius = min(kotlin.math.abs(endX - middle), kotlin.math.abs(endY - centre))
    path.reset()
    path.moveTo(endX, centre)
    path.lineTo(if (toRight) middle + radius else middle - radius, centre)
    path.quadTo(middle, centre, middle, if (down) centre + radius else centre - radius)
    path.lineTo(middle, endY)
    curve.color = color
    curve.strokeWidth = thin.toFloat()
    canvas.drawPath(path, curve)
    return true
  }

  private fun block(canvas: Canvas, code: Int, left: Int, top: Int, right: Int, bottom: Int): Boolean {
    val width = right - left
    val height = bottom - top
    val middle = left + (width / 2f).roundToInt()
    val centre = top + (height / 2f).roundToInt()
    when (code) {
      0x2580 -> rect(canvas, left, top, right, centre)
      in 0x2581..0x2588 -> rect(canvas, left, bottom - (height * (code - 0x2580) / 8f).roundToInt(), right, bottom)
      in 0x2589..0x258F -> rect(canvas, left, top, left + (width * (0x2590 - code) / 8f).roundToInt(), bottom)
      0x2590 -> rect(canvas, middle, top, right, bottom)
      in 0x2591..0x2593 -> {
        fill.alpha = fill.alpha * (code - 0x2590) / 4
        rect(canvas, left, top, right, bottom)
      }
      0x2594 -> rect(canvas, left, top, right, top + max(1, height / 8))
      0x2595 -> rect(canvas, right - max(1, width / 8), top, right, bottom)
      else -> {
        val quarters = QUARTERS[code - 0x2596]
        if (quarters and UPPER_LEFT != 0) rect(canvas, left, top, middle, centre)
        if (quarters and UPPER_RIGHT != 0) rect(canvas, middle, top, right, centre)
        if (quarters and LOWER_LEFT != 0) rect(canvas, left, centre, middle, bottom)
        if (quarters and LOWER_RIGHT != 0) rect(canvas, middle, centre, right, bottom)
      }
    }
    return true
  }

  private companion object {
    const val CORNER = 0x23BF
    val PLAYER = 0x23F4..0x23FA
    val BOXES = 0x2500..0x259F
    const val BLOCKS = 0x2580
    val ARCS = 0x256D..0x2570

    /** How many dashes, how heavy, and whether they stand. */
    val DASHES = mapOf(
      0x2504 to Triple(3, 1, 0), 0x2505 to Triple(3, 2, 0), 0x2506 to Triple(3, 1, 1), 0x2507 to Triple(3, 2, 1),
      0x2508 to Triple(4, 1, 0), 0x2509 to Triple(4, 2, 0), 0x250A to Triple(4, 1, 1), 0x250B to Triple(4, 2, 1),
      0x254C to Triple(2, 1, 0), 0x254D to Triple(2, 2, 0), 0x254E to Triple(2, 1, 1), 0x254F to Triple(2, 2, 1)
    )

    /** Each character's four arms, left, up, right and down: 0 for none, 1 for a thin line, 2 for a thick one. */
    const val STRAIGHT = "1010202001010202"
    const val CORNERS =
      "0011002100120022" + "1001200110022002" + "0110012002100220" + "1100210012002200" +
        "0111012102110112" + "0212022101220222" + "1101210112011102" + "1202220121022202" +
        "1011201110212021" + "1012201210222022" + "1110211011202120" + "1210221012202220" +
        "1111211111212121" + "1211111212122211" + "1221211211222221" + "2122221212222222"
    const val HALVES = "1000010000100001" + "2000020000200002" + "1020010220100201"

    fun arms(code: Int): String? {
      val (table, first) = when (code) {
        in 0x2500..0x2503 -> STRAIGHT to 0x2500
        in 0x250C..0x254B -> CORNERS to 0x250C
        in 0x2574..0x257F -> HALVES to 0x2574
        else -> return null
      }
      val at = (code - first) * 4
      return table.substring(at, at + 4)
    }

    const val UPPER_LEFT = 1
    const val UPPER_RIGHT = 2
    const val LOWER_LEFT = 4
    const val LOWER_RIGHT = 8

    /** U+2596 to U+259F: the quarters each one fills. */
    val QUARTERS = intArrayOf(4, 8, 1, 13, 9, 7, 11, 2, 6, 14)
  }
}
