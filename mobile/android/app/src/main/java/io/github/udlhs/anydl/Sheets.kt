package io.github.udlhs.anydl

import android.webkit.WebView
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Slides up from the bottom. Content gets `leave`, which slides it away first. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun Sheet(gone: () -> Unit, content: @Composable ColumnScope.(leave: (then: () -> Unit) -> Unit) -> Unit) {
    val c = Look.colours
    val state = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val scope = rememberCoroutineScope()
    ModalBottomSheet(
        onDismissRequest = gone, modifier = Modifier.statusBarsPadding().padding(top = 20.dp), sheetState = state, shape = Look.sheet, containerColor = c.card, contentColor = c.text,
        scrimColor = Color(0x800B1525), tonalElevation = 0.dp,
        dragHandle = { Box(Modifier.padding(top = 10.dp, bottom = 12.dp).size(36.dp, 4.dp).clip(CircleShape).background(c.line)) },
    ) {
        content { then ->
            scope.launch { state.hide() }.invokeOnCompletion {
                gone()
                then()
            }
        }
    }
}

/**
 * Looks up a link, lets the user choose, and starts the download. If nothing
 * is known about its page, the page is opened to see what it plays: out of
 * sight, or in [open], the browser the user already has it in.
 */
@Composable
fun FindSheet(link: String, gone: () -> Unit, open: Pair<WebView, Played>? = null, started: (waits: Boolean) -> Unit) {
    val context = LocalContext.current
    var tries by remember(link) { mutableIntStateOf(0) }
    var found by remember(link, tries) { mutableStateOf<Result<Found>?>(null) }
    var page by remember(link, tries) { mutableStateOf<String?>(null) }
    LaunchedEffect(link, tries) {
        val first = withContext(Dispatchers.IO) { runCatching { Engine.find(link) } }
        val trouble = first.exceptionOrNull() as? Engine.Trouble
        when {
            trouble?.play != true || trouble.link == null -> found = first
            open == null -> page = trouble.link
            else -> found = play(trouble.link, open.first, open.second)
        }
    }
    Sheet(gone) { leave ->
        page?.takeIf { found == null }?.let { address -> Hidden(address) { found = it } }
        val now = found
        val item = now?.getOrNull()
        when {
            now == null -> Finding { leave {} }
            item == null -> Problem(now.exceptionOrNull()!!, { tries++ }, { address, signIn ->
                if (signIn) BrowserActivity.signIn(context, address, address) else BrowserActivity.open(context, address)
                leave {}
            }) { leave {} }
            else -> Choose(item) { picked, wifi ->
                Downloads.start(context, item, picked, wifi)
                leave { started(!Connection.wifi && (wifi ?: Settings.onlyWifi)) }
            }
        }
    }
}

private suspend fun play(link: String, web: WebView, played: Played): Result<Found> {
    val title = web.title.orEmpty()
    val agent = web.settings.userAgentString
    return withContext(Dispatchers.IO) { runCatching { Engine.played(link, played, title, agent) } }
}

/** Plays the page out of sight. Pages stop when they have no size, so it gets one. */
@Composable
private fun Hidden(link: String, done: (Result<Found>) -> Unit) {
    val context = LocalContext.current
    val played = remember(link) { Played() }
    val web = remember(link) { Played.hidden(context, link, played) }
    LaunchedEffect(link) {
        Played.wait(played)
        done(play(link, web, played))
    }
    DisposableEffect(web) {
        onDispose {
            web.stopLoading()
            web.destroy()
        }
    }
    Box(Modifier.size(1.dp).clipToBounds().clearAndSetSemantics {}) { AndroidView({ web }, Modifier.requiredSize(400.dp, 700.dp)) }
}

@Composable
private fun Finding(cancel: () -> Unit) {
    Column(Modifier.padding(horizontal = 20.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.size(84.dp).clip(RoundedCornerShape(19.dp)).loading())
            Spacer(Modifier.width(14.dp))
            Column {
                Text("Finding it", style = Look.title)
                Note("This usually takes a few seconds", Modifier.padding(top = 4.dp))
            }
        }
        Spacer(Modifier.height(16.dp))
        repeat(3) { Box(Modifier.fillMaxWidth().padding(bottom = 8.dp).height(54.dp).clip(Look.control).loading()) }
        QuietButton("Cancel", press = cancel)
        Spacer(Modifier.height(12.dp))
    }
}

@Composable
private fun Problem(why: Throwable, again: () -> Unit, look: (address: String, signIn: Boolean) -> Unit, close: () -> Unit) {
    val c = Look.colours
    val trouble = why as? Engine.Trouble
    val page = trouble?.link
    Column(Modifier.padding(horizontal = 20.dp)) {
        Text(if (trouble?.signIn == true) "Sign in to download this" else "Can't download this", style = Look.title)
        Text(why.message ?: "Something went wrong.", Modifier.padding(vertical = 14.dp).fillMaxWidth().clip(Look.control).background(c.errBack).padding(14.dp), c.err)
        if (page != null && trouble.signIn) {
            BigButton("Sign in to ${Sites.name(page)}") { look(page, true) }
            QuietButton("Try again", press = again)
        } else {
            BigButton("Try again", press = again)
            if (page != null) QuietButton("Look at the page") { look(page, false) }
        }
        QuietButton("Close", press = close)
        Spacer(Modifier.height(12.dp))
    }
}

@Composable
private fun ColumnScope.Choose(found: Found, start: (Set<Int>, Boolean?) -> Unit) {
    val c = Look.colours
    var picked by remember(found) {
        mutableStateOf(
            when (found) {
                is Found.Video -> setOf(usual(found.choices))
                is Found.Photos -> List(found.parts.length()) { it }.toSet()
                is Found.Many -> found.items.indices.toSet()
                is Found.Torrent -> found.files.map { it.index }.toSet()
                is Found.Plain -> emptySet()
            },
        )
    }
    val flip = { i: Int -> picked = if (i in picked) picked - i else picked + i }
    LazyColumn(Modifier.weight(1f, fill = false).padding(horizontal = 20.dp)) {
        item { About(found) }
        when (found) {
            is Found.Video -> choices(found, picked.single()) { picked = setOf(it) }
            is Found.Photos -> photos(found, picked, flip)
            is Found.Many -> videos(found, picked, { picked = it }, flip)
            is Found.Torrent -> files(found, picked, flip)
            is Found.Plain -> {}
        }
    }
    val size = when (found) {
        is Found.Video -> found.choices[picked.single()].size
        is Found.Photos, is Found.Many -> 0
        is Found.Torrent -> found.files.filter { it.index in picked }.sumOf { it.size }
        is Found.Plain -> found.size
    }
    val what = when (found) {
        is Found.Video -> if (found.choices[picked.single()].lines < 0) "Download sound" else "Download video"
        is Found.Photos -> "Save ${count(picked.size, "picture")}"
        is Found.Many -> "Download ${count(picked.size, if (Settings.quality < 0) "audio file" else "video")}"
        is Found.Torrent -> "Download ${count(picked.size, "file")}"
        is Found.Plain -> "Download"
    }
    val none = picked.isEmpty() && found !is Found.Plain
    val held = !Connection.wifi && Settings.onlyWifi
    Column(Modifier.background(c.card).padding(start = 20.dp, end = 20.dp, top = 12.dp, bottom = 12.dp), Arrangement.spacedBy(4.dp)) {
        BigButton(
            when {
                none -> "Pick at least one"
                held -> "Download on Wi-Fi"
                size > 0 -> "$what, ${bytes(size)}"
                else -> what
            },
            !none,
        ) { start(picked, null) }
        // On Wi-Fi there is nothing to wait for.
        if (held) {
            QuietButton("Use mobile data now", enabled = !none) { start(picked, false) }
        } else if (!Connection.wifi) {
            QuietButton("Wait for Wi-Fi", enabled = !none) { start(picked, true) }
        }
    }
}

@Composable
private fun About(found: Found) {
    val (type, thumb, length, about) = when (found) {
        is Found.Video -> Quad(Type.Video, found.thumb, found.length, found.site)
        is Found.Photos -> Quad(Type.Picture, found.thumb, 0, "${found.site}, ${count(found.parts.length(), "picture")}")
        is Found.Many -> Quad(Type.Video, found.thumb, 0, "${found.site}, " + if (found.more) "the first ${found.items.size} videos" else count(found.items.size, "video"))
        is Found.Torrent -> Quad(Type.Torrent, "", 0, "Torrent, ${count(found.files.size, "file")}")
        is Found.Plain -> Quad(Type.of("file", found.name), "", 0, site(found.source) + if (found.resumable) ", can be paused" else "")
    }
    Row(Modifier.padding(bottom = 16.dp), verticalAlignment = Alignment.CenterVertically) {
        Tile(type, webPicture(thumb), length, 84.dp)
        Spacer(Modifier.width(14.dp))
        Column {
            Text(found.name, style = Look.title, maxLines = 2, overflow = TextOverflow.Ellipsis)
            Note(about, Modifier.padding(top = 4.dp))
        }
    }
}

private data class Quad(val type: Type, val thumb: String, val length: Int, val about: String)

private fun LazyListScope.choices(found: Found.Video, picked: Int, pick: (Int) -> Unit) = item {
    val c = Look.colours
    val videos = found.choices.filter { it.lines >= 0 }
    Column(Modifier.clip(Look.card).border(1.dp, c.line, Look.card).selectableGroup()) {
        found.choices.forEachIndexed { i, choice ->
            if (i > 0) HorizontalDivider(color = c.line)
            val note = when {
                choice.lines < 0 -> "For music and talks"
                choice === videos.first() && videos.size > 1 -> "Best picture"
                choice === videos.last() && videos.size > 1 -> "Smallest"
                choice.lines == 720 -> "Good on a phone"
                choice.lines == 480 -> "Saves data"
                else -> null
            }
            Row(
                Modifier.fillMaxWidth().background(if (i == picked) c.tint else Color.Transparent)
                    .selectable(i == picked, role = Role.RadioButton) { pick(i) }.defaultMinSize(minHeight = 54.dp).padding(horizontal = 16.dp, vertical = 6.dp),
                Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
            ) {
                Tick(i == picked)
                Column(Modifier.weight(1f)) {
                    Line(choice.label)
                    if (note != null) Note(note)
                }
                if (choice.size > 0) Text(bytes(choice.size), color = c.muted, style = Look.body.copy(fontSize = 14.sp))
            }
        }
    }
}

private fun LazyListScope.photos(found: Found.Photos, picked: Set<Int>, flip: (Int) -> Unit) {
    val rows = List(found.parts.length()) { it }.chunked(3)
    itemsIndexed(rows) { _, row ->
        Row(Modifier.padding(bottom = 8.dp), Arrangement.spacedBy(8.dp)) {
            for (i in row) {
                key(i) {
                    val on = i in picked
                    val picture = webPicture(found.parts.getJSONObject(i).getString("url"))
                    Box(
                        Modifier.weight(1f).aspectRatio(.75f).clip(Look.control).then(if (picture == null) Modifier.loading() else Modifier)
                            .toggleable(on, role = Role.Checkbox) { flip(i) }.semantics { contentDescription = "Picture ${i + 1}" },
                    ) {
                        if (picture != null) {
                            Image(picture.asImageBitmap(), null, Modifier.fillMaxSize().alpha(if (on) 1f else .45f), contentScale = ContentScale.Crop)
                        }
                        Box(Modifier.align(Alignment.TopEnd).padding(8.dp)) { Tick(on, onPicture = true) }
                    }
                }
            }
            repeat(3 - row.size) { Spacer(Modifier.weight(1f)) }
        }
    }
}

/** The quality for all of them, then what to tick. */
private fun LazyListScope.videos(found: Found.Many, picked: Set<Int>, set: (Set<Int>) -> Unit, flip: (Int) -> Unit) {
    item {
        val c = Look.colours
        Row(Modifier.horizontalScroll(rememberScrollState()).selectableGroup(), Arrangement.spacedBy(8.dp)) {
            for ((lines, name) in qualities()) {
                val on = lines == Settings.quality
                Box(
                    Modifier.clip(CircleShape).background(if (on) c.accent else c.sunk).selectable(on, role = Role.RadioButton) { Settings.quality = lines }
                        .height(44.dp).padding(horizontal = 16.dp),
                    Alignment.Center,
                ) { Text(name, color = if (on) c.onAccent else c.text, style = Look.strong) }
            }
        }
        val all = picked.size == found.items.size
        Row(
            Modifier.fillMaxWidth().padding(top = 8.dp).toggleable(all, role = Role.Checkbox) { set(if (all) emptySet() else found.items.indices.toSet()) }
                .defaultMinSize(minHeight = 54.dp).padding(horizontal = 16.dp),
            Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
        ) {
            Tick(all, square = true)
            Text("All", Modifier.weight(1f), style = Look.strong)
            Note("${picked.size} of ${found.items.size}")
        }
    }
    itemsIndexed(found.items) { i, video ->
        val c = Look.colours
        Row(
            Modifier.fillMaxWidth().clip(edge(i, found.items.size)).background(if (i in picked) c.tint else c.sunk)
                .toggleable(i in picked, role = Role.Checkbox) { flip(i) }.padding(horizontal = 16.dp, vertical = 8.dp),
            Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
        ) {
            Tick(i in picked, square = true)
            Tile(Type.Video, webPicture(video.thumb), video.length, 52.dp)
            Text(video.name, Modifier.weight(1f), style = Look.strong, maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
        if (i < found.items.lastIndex) HorizontalDivider(color = c.line)
    }
}

private fun LazyListScope.files(found: Found.Torrent, picked: Set<Int>, flip: (Int) -> Unit) = itemsIndexed(found.files) { i, file ->
    val c = Look.colours
    val shape = edge(i, found.files.size)
    Row(
        Modifier.fillMaxWidth().clip(shape).background(if (file.index in picked) c.tint else c.sunk)
            .toggleable(file.index in picked, role = Role.Checkbox) { flip(file.index) }.defaultMinSize(minHeight = 54.dp).padding(horizontal = 16.dp, vertical = 8.dp),
        Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
    ) {
        Tick(file.index in picked, square = true)
        Text(file.name, Modifier.weight(1f), style = Look.strong, maxLines = 4, overflow = TextOverflow.Ellipsis)
        Text(bytes(file.size), color = c.muted, style = Look.body.copy(fontSize = 14.sp))
    }
    if (i < found.files.lastIndex) HorizontalDivider(color = c.line)
}

/** Only the first and last of a group have round corners. */
fun edge(i: Int, count: Int): RoundedCornerShape {
    val top = if (i == 0) 20.dp else 0.dp
    val bottom = if (i == count - 1) 20.dp else 0.dp
    return RoundedCornerShape(top, top, bottom, bottom)
}

/** One download, up close. */
@Composable
fun JobSheet(job: Job, gone: () -> Unit) {
    val c = Look.colours
    val context = LocalContext.current
    val done = job.state == "done"
    val media = remember(job.id, job.path) { if (done) Files.playable(job) else emptyList() }
    var removing by remember { mutableStateOf(false) }
    Sheet(gone) { leave ->
        Column(Modifier.padding(horizontal = 20.dp)) {
            Row(Modifier.padding(bottom = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                JobTile(job, 84.dp)
                Spacer(Modifier.width(14.dp))
                Column {
                    Text(job.name, style = Look.title, maxLines = 3, overflow = TextOverflow.Ellipsis)
                    Note(job.from, Modifier.padding(top = 4.dp))
                }
            }
            if (removing) {
                Remove(job, { removing = false }) { files -> leave { Downloads.remove(context, listOf(job), files) } }
                return@Column
            }
            if (done) {
                Row(Modifier.padding(bottom = 14.dp), Arrangement.spacedBy(8.dp)) {
                    Act(if (media.isEmpty()) Icons.open else Icons.play, if (media.isEmpty()) "Open" else "Play") { Files.tap(context, job) }
                    if (media.isNotEmpty() && !Settings.playHere) {
                        Act(Icons.play, "Play here") { Files.playHere(context, job) }
                    } else if (media.size == 1) {
                        Act(Icons.open, "Open with") { Files.openWith(context, media.single()) }
                    }
                    Act(Icons.share, "Share") { Files.share(context, job) }
                    Act(Icons.delete, "Remove") { removing = true }
                }
            } else {
                Text(headline(job), style = Look.speed)
                Strip(job, Modifier.padding(top = 14.dp, bottom = 9.dp))
                Numbers(job)
                Spacer(Modifier.height(16.dp))
            }
            if (done) {
                Fact("Size", bytes(job.size))
                Fact("Finished", ago(job.finished))
            } else if (job.running) {
                Fact(if (job.kind == "torrent") "Peers" else "Connections", "${job.connections}")
            }
            Fact("Folder", folder(job))
            Spacer(Modifier.height(12.dp))
            if (done) {
                QuietButton("Close") { leave {} }
            } else {
                if (job.state != "merging") BigButton(toggleName(job)) { Downloads.toggle(context, job) }
                QuietButton("Remove download", c.err) { leave { Downloads.remove(context, listOf(job), true) } }
            }
            Spacer(Modifier.height(12.dp))
        }
    }
}

/** Only off the list, or off the phone too. */
@Composable
private fun Remove(job: Job, back: () -> Unit, remove: (files: Boolean) -> Unit) {
    val c = Look.colours
    val there = remember(job.id) { java.io.File(job.path).exists() }
    Column(Modifier.clip(Look.card).border(1.dp, c.line, Look.card)) {
        Way(Icons.close, "Remove from anydl only", if (there) "The file stays in ${folder(job)}" else "The file was already moved or deleted", c.text) { remove(false) }
        if (there) {
            HorizontalDivider(color = c.line)
            Way(Icons.delete, "Delete the file too", "Frees ${bytes(job.size)} on your phone", c.err) { remove(true) }
        }
    }
    Spacer(Modifier.height(8.dp))
    QuietButton("Cancel", press = back)
    Spacer(Modifier.height(12.dp))
}

@Composable
private fun Way(icon: ImageVector, name: String, about: String, colour: Color, press: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = press).defaultMinSize(minHeight = 66.dp).padding(horizontal = 16.dp, vertical = 10.dp),
        Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
    ) {
        Icon(icon, null, Modifier.size(22.dp), colour)
        Column {
            Text(name, color = colour, style = Look.strong)
            Note(about, lines = 2)
        }
    }
}

private fun folder(job: Job) = job.out.substringAfter("/storage/emulated/0/")

@Composable
private fun headline(job: Job): AnnotatedString = when (job.state) {
    "active" -> if (job.speed <= 0) {
        AnnotatedString(job.stage.ifEmpty { "Starting" })
    } else {
        val speed = bytes(job.speed)
        buildAnnotatedString {
            append(speed.substringBeforeLast(' '))
            withStyle(SpanStyle(Look.colours.muted, 16.sp, FontWeight.SemiBold)) { append(" ${speed.substringAfterLast(' ', "")}/s") }
        }
    }
    "merging" -> AnnotatedString("Finishing")
    "finding" -> AnnotatedString(if (job.id == Downloads.finding) "Finding it" else "Waiting")
    "waiting" -> AnnotatedString("Waiting")
    "paused" -> AnnotatedString("Paused")
    else -> AnnotatedString("Stopped")
}

@Composable
private fun androidx.compose.foundation.layout.RowScope.Act(icon: ImageVector, name: String, press: () -> Unit) {
    Column(
        Modifier.weight(1f).clip(Look.control).background(Look.colours.sunk).clickable(role = Role.Button, onClick = press).padding(vertical = 13.dp),
        Arrangement.spacedBy(5.dp), Alignment.CenterHorizontally,
    ) {
        Icon(icon, null, Modifier.size(22.dp), Look.colours.text)
        Text(name, style = Look.small.copy(fontWeight = FontWeight.SemiBold))
    }
}

@Composable
private fun Fact(name: String, value: String) {
    Row(Modifier.fillMaxWidth().padding(vertical = 5.dp), Arrangement.SpaceBetween) {
        Text(name, color = Look.colours.muted, style = Look.body.copy(fontSize = 14.sp))
        Text(value, style = Look.body.copy(fontSize = 14.sp))
    }
}
