package io.github.udlhs.anydl.test

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp

/** The colours of mobile/lab/index.html. */
class Colours(
    val accent: Color, val accentInk: Color, val onAccent: Color,
    val warn: Color, val err: Color, val errBack: Color,
    val back: Color, val card: Color, val sunk: Color, val line: Color,
    val text: Color, val muted: Color, val tint: Color,
) {
    val warnFill = Color(0xFFE39A1B)
}

private val Light = Colours(
    accent = Color(0xFF1F7AE0), accentInk = Color(0xFF0E5BB5), onAccent = Color.White,
    warn = Color(0xFF9A5B00), err = Color(0xFFC03030), errBack = Color(0xFFFDEAEA),
    back = Color(0xFFF1F4F8), card = Color.White, sunk = Color(0xFFE8EDF4), line = Color(0xFFDBE2EB),
    text = Color(0xFF111D2E), muted = Color(0xFF56647A), tint = Color(0xFFE3EFFD),
)
private val Dark = Colours(
    accent = Color(0xFF4B9BF5), accentInk = Color(0xFF8DC0FB), onAccent = Color(0xFF06172C),
    warn = Color(0xFFF0B454), err = Color(0xFFFF8F8F), errBack = Color(0xFF3A1C1E),
    back = Color(0xFF111418), card = Color(0xFF1B1F25), sunk = Color(0xFF262C34), line = Color(0xFF2D343E),
    text = Color(0xFFE9EDF3), muted = Color(0xFF9BA7B8), tint = Color(0xFF1A2F49),
)
private val Now = staticCompositionLocalOf { Light }

object Look {
    val colours @Composable get() = Now.current
    val card = RoundedCornerShape(20.dp)
    val control = RoundedCornerShape(14.dp)
    val sheet = RoundedCornerShape(topStart = 28.dp, topEnd = 28.dp)

    /** Digits of one width, so changing numbers don't shake. */
    private const val DIGITS = "tnum"
    val page = TextStyle(fontSize = 26.sp, fontWeight = FontWeight.Bold, letterSpacing = (-0.03).em, lineHeight = 30.sp)
    val title = TextStyle(fontSize = 18.sp, fontWeight = FontWeight.Bold, letterSpacing = (-0.015).em, lineHeight = 23.sp)
    val head = TextStyle(fontSize = 15.sp, fontWeight = FontWeight.Bold, lineHeight = 21.sp)
    val strong = TextStyle(fontSize = 15.sp, fontWeight = FontWeight.SemiBold, lineHeight = 21.sp)
    val body = TextStyle(fontSize = 15.sp, lineHeight = 22.sp, fontFeatureSettings = DIGITS)
    val small = TextStyle(fontSize = 13.sp, lineHeight = 18.sp, fontFeatureSettings = DIGITS)
    val button = TextStyle(fontSize = 16.sp, fontWeight = FontWeight.Bold, fontFeatureSettings = DIGITS)
    val speed = TextStyle(fontSize = 38.sp, fontWeight = FontWeight.Bold, letterSpacing = (-0.035).em, lineHeight = 40.sp, fontFeatureSettings = DIGITS)
}

@Composable
fun AnydlTheme(content: @Composable () -> Unit) {
    val dark = isSystemInDarkTheme()
    val c = if (dark) Dark else Light
    val scheme = (if (dark) darkColorScheme() else lightColorScheme()).copy(
        primary = c.accent, onPrimary = c.onAccent, surface = c.card, onSurface = c.text, background = c.back, onBackground = c.text,
    )
    MaterialTheme(colorScheme = scheme) {
        CompositionLocalProvider(Now provides c, LocalContentColor provides c.text, LocalTextStyle provides Look.body.copy(color = c.text), content = content)
    }
}

/** The demo's own icons: 24 by 24, drawn with a 2 wide line. */
object Icons {
    private fun icon(vararg lines: String, fill: String? = null, width: Float = 2f): ImageVector {
        val black = SolidColor(Color.Black)
        val icon = ImageVector.Builder(defaultWidth = 24.dp, defaultHeight = 24.dp, viewportWidth = 24f, viewportHeight = 24f)
        for (d in lines) {
            icon.addPath(
                PathParser().parsePathString(d).toNodes(), stroke = black, strokeLineWidth = width,
                strokeLineCap = StrokeCap.Round, strokeLineJoin = StrokeJoin.Round,
            )
        }
        if (fill != null) {
            icon.addPath(PathParser().parsePathString(fill).toNodes(), fill = black, stroke = black, strokeLineWidth = 2f, strokeLineJoin = StrokeJoin.Round)
        }
        return icon.build()
    }

    private fun circle(x: Float, y: Float, r: Float) = "M${x - r} ${y}a$r $r 0 1 0 ${2 * r} 0a$r $r 0 1 0 ${-2 * r} 0"

    val settings = icon("M4 7h7M17 7h3M4 17h3M13 17h7", circle(14f, 7f, 3f), circle(10f, 17f, 3f))
    val back = icon("M20 12H4M10.5 5.5L4 12l6.5 6.5")
    val more = icon("M12 5.2v.1M12 12v.1M12 18.7v.1", width = 3.2f)
    val pause = icon("M8.5 5.5v13M15.5 5.5v13", width = 3.2f)
    val play = icon(fill = "M8 5.5v13l10.5 -6.5z")
    val retry = icon("M20 12a8 8 0 1 1 -2.5 -5.8M20 3.5v4.2h-4.2")
    val check = icon("M5.5 12.5l4.2 4.2l8.8 -9.2", width = 3f)
    val open = icon("M13.5 4.5H19.5V10.500M19.500 4.500L11 13M17 13.500V19.500H4.500V7H10.500")
    val site = icon("M4 12h16M12 4c5 4.500 5 11.500 0 16M12 4c-5 4.500 -5 11.500 0 16", circle(12f, 12f, 8f))
    val share = icon("M12 15V3.5M7.8 7.4L12 3.2l4.2 4.2M5 12.5V20h14v-7.5")
    val delete = icon("M4.5 7h15M9.5 7V4h5v3M6.5 7l1 13h9l1 -13")
    val close = icon("M6 6l12 12M18 6L6 18")
    private val video = icon(fill = "M9 6.5v11l9 -5.5z")
    private val music = icon("M9.5 17.5V5.5l9 -1.7v12", circle(7f, 17.5f, 2.5f), circle(16f, 15.8f, 2.5f))
    private val zip = icon("M5 8.5L7 4h10l2 4.5V20H5zM5 8.5h14M12 12v4.5M9.8 14.5l2.2 2.2l2.2 -2.2")
    private val doc = icon("M7 8h10M7 12h10M7 16h6")
    private val app = icon("M5 5h5.5v5.5H5zM13.5 5H19v5.5h-5.500zM5 13.500h5.500V19H5zM16.250 13.500V19M13.500 16.250H19")
    private val torrent = icon("M6 4v8a6 6 0 0 0 12 0V4M6 8h3.5M14.5 8H18M9.5 4v8a2.5 2.5 0 0 0 5 0V4")
    private val image = icon("M4 17l5 -6l4 4.5l2.5 -2.5L20 17", circle(16f, 8f, 1.7f))
    val logo = icon("M12 4.500v9M8 9.900l4 4l4 -4M6 18.500h12", width = 2.4f)

    fun of(type: Type) = when (type) {
        Type.Video -> video
        Type.Music -> music
        Type.Picture -> image
        Type.Zip -> zip
        Type.Doc -> doc
        Type.App -> app
        Type.Torrent -> torrent
    }
}
