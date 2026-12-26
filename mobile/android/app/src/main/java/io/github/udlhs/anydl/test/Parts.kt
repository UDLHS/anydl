package io.github.udlhs.anydl.test

import android.graphics.Bitmap
import android.text.format.Formatter
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

@Composable
fun bytes(n: Long): String = Formatter.formatShortFileSize(LocalContext.current, n)

fun clock(seconds: Int) = if (seconds >= 3600) {
    "%d:%02d:%02d".format(seconds / 3600, seconds / 60 % 60, seconds % 60)
} else {
    "%d:%02d".format(seconds / 60, seconds % 60)
}

/** The strip: every piece of the file fills on its own. */
@Composable
fun Strip(job: Job, modifier: Modifier = Modifier) {
    val c = Look.colours
    // Nothing is known yet: eight empty pieces. Many pictures share forty.
    val pieces = job.strip.ifEmpty { List(8) { 0 } }.let { all ->
        if (all.size <= 40) all else List(40) { n -> all.subList(n * all.size / 40, (n + 1) * all.size / 40).average().toInt() }
    }
    val full = if (job.running) c.accent else c.warnFill
    val many = pieces.size > 20
    Row(
        modifier.fillMaxWidth().height(12.dp).clearAndSetSemantics {
            progressBarRangeInfo = ProgressBarRangeInfo(job.percent / 100f, 0f..1f)
        },
        horizontalArrangement = Arrangement.spacedBy(if (many) 2.dp else 3.dp),
    ) {
        for (piece in pieces) {
            val filled by animateFloatAsState(piece / 100f, tween(450, easing = LinearEasing), label = "piece")
            Spacer(
                Modifier.weight(1f).fillMaxHeight().clip(RoundedCornerShape(if (many) 2.dp else 4.dp)).background(c.sunk)
                    .drawBehind { drawRect(full, size = Size(size.width * filled, size.height)) },
            )
        }
    }
}

/** A picture if there is one, else a tile in the colour of the file type. */
@Composable
fun Tile(type: Type, picture: Bitmap?, length: Int, size: Dp, play: Boolean = false) {
    Box(
        Modifier.size(size).clip(RoundedCornerShape(size * .23f)).background(if (picture == null) Color(type.colour) else Look.colours.sunk),
        Alignment.Center,
    ) {
        if (picture == null) {
            Icon(Icons.of(type), null, Modifier.size(size / 2), Color.White)
        } else {
            Image(picture.asImageBitmap(), null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
        }
        if (play && picture != null) {
            Box(Modifier.size(26.dp).clip(CircleShape).background(Color(0x8C000000)), Alignment.Center) {
                Icon(Icons.play, null, Modifier.size(14.dp), Color.White)
            }
        }
        if (length > 0) {
            Text(
                clock(length), Modifier.align(Alignment.BottomEnd).padding(3.dp).clip(RoundedCornerShape(5.dp)).background(Color(0xAA000000)).padding(horizontal = 4.dp, vertical = 1.dp),
                Color.White, style = Look.small.copy(fontSize = 10.sp, lineHeight = 13.sp),
            )
        }
    }
}

@Composable
fun JobTile(job: Job, size: Dp, play: Boolean = false) {
    val picture by produceState(Pictures.readyOf(job.id), job.id, job.finished) {
        // The picture may still be arriving when the download starts.
        for (wait in listOf(0L, 1500L, 4000L)) {
            if (value != null) break
            kotlinx.coroutines.delay(wait)
            value = Pictures.of(job)
        }
    }
    Tile(job.type, picture, job.length, size, play && job.type == Type.Video)
}

@Composable
fun webPicture(link: String): Bitmap? {
    val picture by produceState(Pictures.ready(link), link) { if (value == null && link.isNotEmpty()) value = Pictures.fetch(link) }
    return picture
}

@Composable
fun IconButton(icon: ImageVector, name: String, modifier: Modifier = Modifier, colour: Color = Look.colours.muted, back: Color = Color.Transparent, press: () -> Unit) {
    Box(
        modifier.size(48.dp).clip(CircleShape).background(back).clickable(onClickLabel = name, role = Role.Button, onClick = press),
        Alignment.Center,
    ) { Icon(icon, name, Modifier.size(23.dp), colour) }
}

@Composable
fun BigButton(text: String, enabled: Boolean = true, press: () -> Unit) {
    val c = Look.colours
    Box(
        Modifier.fillMaxWidth().alpha(if (enabled) 1f else .45f).clip(CircleShape).background(c.accent)
            .clickable(enabled, role = Role.Button, onClick = press).defaultMinSize(minHeight = 56.dp).padding(horizontal = 20.dp, vertical = 8.dp),
        Alignment.Center,
    ) { Text(text, color = c.onAccent, style = Look.button, textAlign = TextAlign.Center) }
}

@Composable
fun QuietButton(text: String, colour: Color = Look.colours.accentInk, enabled: Boolean = true, press: () -> Unit) {
    Box(
        Modifier.fillMaxWidth().alpha(if (enabled) 1f else .45f).clip(CircleShape).clickable(enabled, role = Role.Button, onClick = press)
            .defaultMinSize(minHeight = 48.dp).padding(horizontal = 16.dp),
        Alignment.Center,
    ) { Text(text, color = colour, style = Look.strong) }
}

@Composable
fun Pill(text: String, modifier: Modifier = Modifier, height: Dp = 44.dp, press: () -> Unit) {
    val c = Look.colours
    Box(
        modifier.clip(CircleShape).background(c.accent).clickable(role = Role.Button, onClick = press).defaultMinSize(minHeight = height).padding(horizontal = 18.dp),
        Alignment.Center,
    ) { Text(text, color = c.onAccent, style = Look.strong, maxLines = 1) }
}

/** The round or square tick of a choice. */
@Composable
fun Tick(on: Boolean, square: Boolean = false, onPicture: Boolean = false) {
    val c = Look.colours
    val shape = if (square) RoundedCornerShape(7.dp) else CircleShape
    val back = if (on) c.accent else if (onPicture) Color(0x55000000) else Color.Transparent
    val edge = if (onPicture) Color.White else if (on) c.accent else c.muted
    Box(Modifier.size(22.dp).clip(shape).background(back).border(2.dp, edge, shape), Alignment.Center) {
        if (on) Icon(Icons.check, null, Modifier.size(14.dp), c.onAccent)
    }
}

@Composable
fun Line(text: String, modifier: Modifier = Modifier) = Text(text, modifier, style = Look.strong, maxLines = 1, overflow = TextOverflow.Ellipsis)

@Composable
fun Note(text: String, modifier: Modifier = Modifier, lines: Int = 1) =
    Text(text, modifier, Look.colours.muted, style = Look.small, maxLines = lines, overflow = TextOverflow.Ellipsis)

/** A grey, gently pulsing shape where something will appear. */
@Composable
fun Modifier.loading(): Modifier {
    val c = Look.colours
    val glow by rememberInfiniteTransition(label = "loading").animateFloat(1f, .45f, infiniteRepeatable(tween(700), RepeatMode.Reverse), label = "glow")
    return drawBehind { drawRect(c.sunk, alpha = glow) }
}
