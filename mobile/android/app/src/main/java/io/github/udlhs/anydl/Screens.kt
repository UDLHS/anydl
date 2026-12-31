package io.github.udlhs.anydl

import android.text.format.DateUtils
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.util.Calendar

fun toggleName(job: Job) = when (job.state) {
    "active", "finding" -> "Pause"
    "waiting" -> "Use mobile data now"
    "failed" -> "Try again"
    else -> "Resume"
}

/** "Today, 09:12", "Yesterday" or a date. */
@Composable
fun ago(time: Long): String {
    val context = LocalContext.current
    val day = Calendar.getInstance().apply { set(Calendar.HOUR_OF_DAY, 0); set(Calendar.MINUTE, 0); set(Calendar.SECOND, 0); set(Calendar.MILLISECOND, 0) }
    val today = day.timeInMillis
    day.add(Calendar.DAY_OF_YEAR, -1)
    return when {
        time >= today -> "Today, " + DateUtils.formatDateTime(context, time, DateUtils.FORMAT_SHOW_TIME)
        time >= day.timeInMillis -> "Yesterday"
        else -> DateUtils.formatDateTime(context, time, DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_ABBREV_MONTH)
    }
}

private fun left(job: Job): String? {
    if (job.speed <= 0 || job.size <= job.done) return null
    val s = (job.size - job.done) / job.speed
    return when {
        s > 5400 -> "${(s + 1800) / 3600} h left"
        s > 90 -> "${(s + 30) / 60} min left"
        else -> "${s.coerceAtLeast(1)} s left"
    }
}

/** The line under the strip. */
@Composable
fun Numbers(job: Job) {
    val c = Look.colours
    if (job.state == "failed") return Text(job.error, color = c.err, style = Look.small)
    Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
        val photos = job.kind == "photos"
        val sizes = if (job.size > 0) "of ${bytes(job.size)}" else "of an unknown size"
        Text(
            buildAnnotatedString {
                if (photos) {
                    withStyle(SpanStyle(c.text, fontWeight = FontWeight.Bold)) { append("${job.strip.count { it == 100 }}") }
                    append(" of ${count(job.strip.size, "picture")}")
                } else if (job.size > 0) {
                    withStyle(SpanStyle(c.text, fontWeight = FontWeight.Bold)) { append("${job.percent}%") }
                    append(" $sizes")
                } else if (!job.queued) {
                    append(bytes(job.done))
                }
            },
            color = c.muted, style = Look.small,
        )
        when (job.state) {
            "waiting" -> Text("Waiting for Wi-Fi", color = c.warn, style = Look.small)
            "paused" -> Text("Paused", color = c.warn, style = Look.small)
            "merging" -> Note("Joining picture and sound")
            "finding" -> Note(if (job.id == Downloads.finding) "Finding it" else "Waiting for its turn")
            else -> Note(
                if (job.speed <= 0) job.stage.ifEmpty { "Starting" }
                else listOfNotNull("${bytes(job.speed)}/s", left(job)).joinToString(", "),
            )
        }
    }
}

@Composable
private fun Running(job: Job, open: () -> Unit) {
    val c = Look.colours
    val context = LocalContext.current
    Column(
        Modifier.padding(bottom = 12.dp).shadow(3.dp, Look.card, ambientColor = Color(0x331B3A66), spotColor = Color(0x331B3A66))
            .background(c.card, Look.card).border(1.dp, c.line, Look.card).padding(14.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Row(
                Modifier.weight(1f).clip(Look.control).clickable(onClickLabel = "Details", onClick = open),
                Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
            ) {
                JobTile(job, 56.dp)
                Column {
                    Line(job.name)
                    Note(if (job.kind == "torrent" && job.connections > 0) "Torrent, ${count(job.connections, "peer")}" else job.from)
                }
            }
            if (job.state != "merging") {
                val icon = when (job.state) {
                    "active", "finding" -> Icons.pause
                    "failed" -> Icons.retry
                    else -> Icons.play
                }
                IconButton(icon, "${toggleName(job)}: ${job.name}", Modifier.padding(start = 8.dp), c.accentInk, c.tint) { Downloads.toggle(context, job) }
            }
        }
        Strip(job, Modifier.padding(top = 14.dp, bottom = 9.dp))
        Numbers(job)
    }
}

@Composable
fun Head(text: String, side: String? = null) {
    Row(Modifier.fillMaxWidth().padding(start = 4.dp, end = 4.dp, top = 14.dp, bottom = 8.dp), Arrangement.SpaceBetween, Alignment.CenterVertically) {
        Text(text, Modifier.semantics { heading() }, style = Look.head)
        if (side != null) Note(side)
    }
}

@Composable
fun DownloadsScreen(copied: Boolean, useCopied: () -> Unit, dropCopied: () -> Unit, paste: () -> Unit, find: (String) -> Unit, settings: () -> Unit) {
    val c = Look.colours
    var open by rememberSaveable { mutableStateOf<Long?>(null) }
    var only by rememberSaveable { mutableStateOf("All") }
    val jobs = Downloads.jobs
    val running = jobs.orEmpty().filter { it.state != "done" }
    val done = jobs.orEmpty().filter { it.state == "done" }.sortedByDescending { it.finished }
    val kinds = listOf("All") + done.map { it.type.title }.distinct()
    if (only !in kinds) only = "All"
    val shown = done.filter { only == "All" || it.type.title == only }

    // The list holds on to the row it shows, which would leave a new card out of sight above it.
    val list = rememberLazyListState()
    var before by remember { mutableIntStateOf(running.size) }
    LaunchedEffect(running.size, copied) {
        if (running.size > before || copied && list.firstVisibleItemIndex <= 1) list.animateScrollToItem(0)
        before = running.size
    }

    Box(Modifier.fillMaxSize().background(c.back)) {
        Column(Modifier.statusBarsPadding()) {
            Row(Modifier.padding(start = 20.dp, end = 8.dp, top = 8.dp, bottom = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                Text("Downloads", Modifier.weight(1f).semantics { heading() }, style = Look.page)
                IconButton(Icons.settings, "Settings", press = settings)
            }
            LazyColumn(Modifier.fillMaxSize(), list, contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 4.dp, bottom = 170.dp)) {
                item("update") { NewVersion() }
                if (copied) item("copied") { Copied(useCopied, dropCopied) }
                if (jobs != null && jobs.isEmpty()) item("empty") { Empty() }
                if (running.isNotEmpty()) {
                    item("running") {
                        val speed = running.sumOf { it.speed }
                        Head(if (running.any { it.busy }) "Downloading" else "Not finished", if (speed > 0) "${bytes(speed)}/s" else null)
                    }
                    items(running, { it.id }) { Running(it) { open = it.id } }
                }
                if (done.isNotEmpty()) {
                    item("finished") { Head("Finished") }
                    if (kinds.size > 2) item("kinds") { Kinds(kinds, only) { only = it } }
                    itemsIndexed(shown, { _, it -> it.id }) { i, job -> Finished(job, i, shown.size) { open = job.id } }
                }
            }
        }
        LinkBar(Modifier.align(Alignment.BottomCenter), paste, find)
        Message(Modifier.align(Alignment.BottomCenter))
    }
    val job = jobs?.find { it.id == open }
    if (job != null) JobSheet(job) { open = null }
}

/** A new version of anydl. */
@Composable
private fun NewVersion() {
    val c = Look.colours
    val context = LocalContext.current
    val new = AppUpdate.found
    var later by rememberSaveable(new?.version) { mutableStateOf(false) }
    if (new == null || later) return
    val going = AppUpdate.installing || AppUpdate.wanted
    Column(Modifier.padding(top = 4.dp, bottom = 6.dp).fillMaxWidth().background(c.tint, Look.card).padding(start = 14.dp, top = 10.dp, bottom = 12.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Line("anydl ${new.version} is here")
                Note(
                    when {
                        AppUpdate.installing -> "Installing. anydl closes, and a notification opens it again"
                        AppUpdate.percent >= 0 -> "Getting it, ${AppUpdate.percent}%"
                        AppUpdate.wanted -> "It installs when your downloads are finished"
                        AppUpdate.ready -> "Ready. Your downloads and settings stay"
                        else -> "${bytes(new.size)} to download"
                    },
                    lines = 2,
                )
            }
            IconButton(Icons.close, "Later") { later = true }
        }
        Row(Modifier.padding(top = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            if (!going) Pill("Update now") { AppUpdate.update(context) }
            Box(
                Modifier.clip(CircleShape).clickable(role = Role.Button) { AppUpdate.news(context) }.defaultMinSize(minHeight = 44.dp).padding(horizontal = if (going) 0.dp else 16.dp),
                Alignment.Center,
            ) { Text("What's new", color = c.accent, style = Look.strong) }
        }
    }
}

@Composable
private fun Copied(use: () -> Unit, drop: () -> Unit) {
    val c = Look.colours
    Row(
        Modifier.padding(top = 4.dp, bottom = 6.dp).fillMaxWidth().background(c.tint, Look.card).padding(start = 14.dp, top = 10.dp, bottom = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text("Download the link you copied?", Modifier.weight(1f).padding(end = 8.dp), style = Look.strong)
        Pill("Download", press = use)
        IconButton(Icons.close, "Dismiss", press = drop)
    }
}

@Composable
private fun Empty() {
    Column(Modifier.fillMaxWidth().padding(top = 54.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        Box(
            Modifier.size(76.dp).clip(RoundedCornerShape(18.dp)).background(Brush.verticalGradient(listOf(Color(0xFF3B8DF0), Color(0xFF1A66CC)))),
            Alignment.Center,
        ) { Icon(Icons.logo, null, Modifier.size(52.dp), Color.White) }
        Text("Save anything from a link", Modifier.padding(top = 20.dp, bottom = 8.dp), style = Look.title.copy(fontSize = 21.sp))
        Text(
            "In TikTok, YouTube or your browser, tap Share and pick anydl. Or paste a link below.",
            Modifier.width(290.dp), Look.colours.muted, textAlign = TextAlign.Center,
        )
    }
}

@Composable
private fun Kinds(kinds: List<String>, now: String, pick: (String) -> Unit) {
    val c = Look.colours
    Row(Modifier.horizontalScroll(rememberScrollState()).padding(bottom = 12.dp), Arrangement.spacedBy(8.dp)) {
        for (kind in kinds) {
            val on = kind == now
            Box(
                Modifier.clip(CircleShape).background(if (on) c.text else c.card).border(1.dp, if (on) c.text else c.line, CircleShape)
                    .selectable(on, role = Role.Tab) { pick(kind) }.height(44.dp).padding(horizontal = 16.dp),
                Alignment.Center,
            ) { Text(kind, color = if (on) c.back else c.text, style = Look.body.copy(fontSize = 14.sp)) }
        }
    }
}

@Composable
private fun Finished(job: Job, i: Int, count: Int, open: () -> Unit) {
    val c = Look.colours
    val context = LocalContext.current
    Column(Modifier.clip(edge(i, count)).background(c.card)) {
        Row(
            Modifier.fillMaxWidth().clickable(onClickLabel = "Open") { Files.tap(context, job) }.padding(start = 12.dp, end = 4.dp, top = 10.dp, bottom = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            JobTile(job, 56.dp, play = true)
            Column(Modifier.weight(1f).padding(horizontal = 12.dp)) {
                Line(job.name)
                Note("${bytes(job.size)}, ${ago(job.finished)}")
            }
            IconButton(Icons.more, "More: ${job.name}", press = open)
        }
        if (i < count - 1) HorizontalDivider(Modifier.padding(start = 80.dp), color = c.line)
    }
}

@Composable
private fun LinkBar(modifier: Modifier, paste: () -> Unit, find: (String) -> Unit) {
    val c = Look.colours
    val focus = LocalFocusManager.current
    var text by rememberSaveable { mutableStateOf("") }
    val go = {
        focus.clearFocus()
        if (text.isBlank()) paste() else find(text)
        text = ""
    }
    Box(
        modifier.fillMaxWidth().background(Brush.verticalGradient(0f to Color.Transparent, .34f to c.back, 1f to c.back))
            .windowInsetsPadding(WindowInsets.navigationBars.union(WindowInsets.ime)).padding(start = 14.dp, end = 14.dp, top = 40.dp, bottom = 14.dp),
    ) {
        Row(
            Modifier.fillMaxWidth().shadow(4.dp, CircleShape, ambientColor = Color(0x331B3A66), spotColor = Color(0x331B3A66)).background(c.card, CircleShape)
                .border(1.dp, c.line, CircleShape).height(60.dp).padding(start = 20.dp, end = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            BasicTextField(
                text, { text = it }, Modifier.weight(1f).semantics { contentDescription = "Link" },
                textStyle = Look.body.copy(color = c.text, fontSize = 16.sp), singleLine = true, cursorBrush = SolidColor(c.accent),
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, imeAction = ImeAction.Go),
                keyboardActions = KeyboardActions(onGo = { go() }),
            ) { field ->
                Box(contentAlignment = Alignment.CenterStart) {
                    if (text.isEmpty()) Text("Paste a link or magnet", color = c.muted, style = Look.body.copy(fontSize = 16.sp), maxLines = 1)
                    field()
                }
            }
            Pill(if (text.isBlank()) "Paste" else "Find", Modifier.padding(start = 8.dp), 48.dp) { go() }
        }
    }
}

/** A short message above the link bar, sometimes with Undo. */
@Composable
fun Message(modifier: Modifier, above: Int = 90) {
    val now = Downloads.message
    var last by remember { mutableStateOf(now) }
    if (now != null) last = now
    AnimatedVisibility(
        now != null, modifier.windowInsetsPadding(WindowInsets.navigationBars.union(WindowInsets.ime)).padding(start = 14.dp, end = 14.dp, bottom = above.dp),
        enter = fadeIn() + slideInVertically { it / 2 }, exit = fadeOut() + slideOutVertically { it / 2 },
    ) {
        Row(
            Modifier.fillMaxWidth().shadow(8.dp, RoundedCornerShape(16.dp)).background(Color(0xFF243247), RoundedCornerShape(16.dp))
                .defaultMinSize(minHeight = 54.dp).padding(start = 18.dp, end = 6.dp).semantics { liveRegion = LiveRegionMode.Polite },
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(last?.text.orEmpty(), Modifier.weight(1f).padding(vertical = 8.dp), Color.White, maxLines = 2)
            last?.action?.let { name ->
                Box(
                    Modifier.clip(CircleShape).clickable(role = Role.Button) { last?.act?.invoke(); Downloads.hush() }.height(44.dp).padding(horizontal = 14.dp),
                    Alignment.Center,
                ) { Text(name, color = Color(0xFF8DC0FB), style = Look.strong) }
            }
        }
    }
}
