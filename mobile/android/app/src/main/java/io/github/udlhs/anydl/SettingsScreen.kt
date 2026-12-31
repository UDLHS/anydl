package io.github.udlhs.anydl

import android.annotation.SuppressLint
import android.app.NotificationManager
import android.app.UiModeManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.PowerManager
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.LifecycleResumeEffect

val QUALITIES = listOf(1080 to "1080p", 720 to "720p", 480 to "480p", 360 to "360p", -1 to "Sound only")
private val SPEEDS = listOf(0 to "No limit", 5000 to "5 MB/s", 2000 to "2 MB/s", 1000 to "1 MB/s", 500 to "500 kB/s")
private val LOOKS = listOf(UiModeManager.MODE_NIGHT_AUTO to "Same as the phone", UiModeManager.MODE_NIGHT_NO to "Light", UiModeManager.MODE_NIGHT_YES to "Dark")
private val PLAYERS = listOf(1 to "Inside anydl", 0 to "The phone's player")

fun List<Pair<Int, String>>.name(value: Int) = firstOrNull { it.first == value }?.second ?: "${value}p"

/** With the last choice, which may be a size that few videos have. */
fun qualities() = (QUALITIES + (Settings.quality to QUALITIES.name(Settings.quality))).distinctBy { it.first }.sortedByDescending { it.first }

@Composable
fun SettingsScreen(back: () -> Unit) {
    val c = Look.colours
    val context = LocalContext.current
    var choosing by remember { mutableStateOf("") }
    // Changed outside the app: look again whenever the user comes back.
    var looked by remember { mutableIntStateOf(0) }
    LifecycleResumeEffect(Unit) {
        looked++
        Updates.show()
        onPauseOrDispose {}
    }
    val free = remember(looked) { context.getSystemService(PowerManager::class.java).isIgnoringBatteryOptimizations(context.packageName) }
    val heard = remember(looked) { context.getSystemService(NotificationManager::class.java).areNotificationsEnabled() }

    Box(Modifier.fillMaxSize().background(c.back)) {
        Column(Modifier.statusBarsPadding()) {
            Row(Modifier.padding(start = 6.dp, top = 8.dp, bottom = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                IconButton(Icons.back, "Back", press = back)
                Text("Settings", Modifier.padding(start = 6.dp).semantics { heading() }, style = Look.page)
            }
            Column(Modifier.verticalScroll(rememberScrollState()).padding(horizontal = 16.dp).windowInsetsPadding(WindowInsets.navigationBars).padding(bottom = 24.dp)) {
                Head("Saving and playing")
                Group(
                    { Choice("Video quality", "Chosen for you; your last choice is remembered", QUALITIES.name(Settings.quality)) { choosing = "quality" } },
                    { Choice("Play videos and music", "When you tap a finished one", if (Settings.playHere) "In anydl" else "Phone's player") { choosing = "player" } },
                    { Choice("Folder", "Tap to see your files", "Download/anydl") { Files.openFolder(context, Files.folder) } },
                )
                Head("Data and speed")
                Group(
                    {
                        Toggle("Only on Wi-Fi", "Downloads wait while you are on mobile data", Settings.onlyWifi) {
                            Settings.onlyWifi = it
                            runCatching { Connection.tell() }
                        }
                    },
                    { Choice("Speed limit", "Leaves some internet for other apps", SPEEDS.firstOrNull { it.first == Settings.speedLimit }?.second.orEmpty()) { choosing = "speed" } },
                    { Choice("Downloads at once", "The others wait for their turn", "${Settings.atOnce}") { choosing = "at once" } },
                    { Choice("Connections per file", "More can be faster on slow servers", "${Settings.connections}") { choosing = "connections" } },
                )
                Head("Sign-ins")
                Group(
                    *Sites.known.map { site ->
                        @Composable {
                            val on = Sites.has(site)
                            Choice(site.name, null, if (on) "Signed in" else "Sign in") { if (on) choosing = site.login else BrowserActivity.signIn(context, site.login) }
                        }
                    }.toTypedArray(),
                    *Sites.others.map { address -> @Composable { Choice(Sites.host(address), null, "Signed in") { choosing = address } } }.toTypedArray(),
                    { Choice("Another site", "Such as your university", "Add") { choosing = "site" } },
                )
                Note("For posts and files a site shows only to you. Your password goes to the site, not to anydl.", Modifier.padding(start = 4.dp, top = 8.dp), 3)
                Head("On this phone")
                Group(
                    { Choice("Never stop downloads", "Some phones stop them to save battery", if (free) "Allowed" else "Allow") { if (!free) allowBackground(context) else choosing = "background" } },
                    {
                        if (heard) {
                            Toggle("Tell me when it is done", "A notification with Open and Share", Settings.tellWhenDone) { Settings.tellWhenDone = it }
                        } else {
                            Choice("Tell me when it is done", "Notifications are blocked for anydl", "Allow") {
                                context.startActivity(
                                    Intent(android.provider.Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(android.provider.Settings.EXTRA_APP_PACKAGE, context.packageName),
                                )
                            }
                        }
                    },
                    { Toggle("Offer copied links", "When you open anydl with a link copied", Settings.offerCopied) { Settings.offerCopied = it } },
                    // Older phones can't set it for one app only.
                    if (Build.VERSION.SDK_INT >= 31) {
                        { Choice("Theme", null, LOOKS.name(Settings.look)) { choosing = "look" } }
                    } else {
                        null
                    },
                    { Choice("Video site support", "Updates itself, because sites change", if (Updates.busy) "Checking" else Updates.version.ifEmpty { "Check" }) { Updates.now() } },
                    { Toggle("Keep anydl up to date", "New versions come by themselves on Wi-Fi", Settings.selfUpdate) { Settings.selfUpdate = it } },
                    {
                        val new = AppUpdate.found
                        val now = if (AppUpdate.checking) "Checking" else if (AppUpdate.percent >= 0) "${AppUpdate.percent}%" else if (AppUpdate.installing) "Installing" else if (AppUpdate.wanted) "Waiting" else if (new != null) "Update" else "Check"
                        Choice("Version ${AppUpdate.version}", new?.let { "anydl ${it.version} is here" }, now) { AppUpdate.now(context) }
                    },
                    { Choice("Licences", "What anydl is made of", "Show") { context.startActivity(Intent(context, LicencesActivity::class.java)) } },
                    { Choice("Clear the finished list", "Your files stay on the phone", "Clear") { clear(context) } },
                )
                Note("Free and open source, MIT licence.", Modifier.padding(start = 4.dp, top = 18.dp), 2)
            }
        }
        Message(Modifier.align(Alignment.BottomCenter), above = 14)
    }

    val gone = { choosing = "" }
    fun tell(change: () -> Unit) = { change(); Settings.tellEngine() }
    when (choosing) {
        "" -> {}
        "quality" -> Pick("Video quality", qualities(), Settings.quality, gone) { Settings.quality = it }
        "player" -> Pick("Play videos and music", PLAYERS, if (Settings.playHere) 1 else 0, gone) { Settings.playHere = it == 1 }
        "speed" -> Pick("Speed limit", SPEEDS, Settings.speedLimit, gone) { tell { Settings.speedLimit = it }() }
        "at once" -> Pick("Downloads at once", (1..5).map { it to "$it" }, Settings.atOnce, gone) { tell { Settings.atOnce = it }() }
        "connections" -> Pick("Connections per file", listOf(1, 4, 8, 16, 32).map { it to "$it" }, Settings.connections, gone) { tell { Settings.connections = it }() }
        "look" -> Pick("Theme", LOOKS, Settings.look, gone) {
            Settings.look = it
            if (Build.VERSION.SDK_INT >= 31) context.getSystemService(UiModeManager::class.java).setApplicationNightMode(it)
        }
        "site" -> Address(gone) { BrowserActivity.signIn(context, it) }
        "background" -> Sheet(gone) { leave ->
            Column(Modifier.padding(horizontal = 20.dp).padding(bottom = 12.dp)) {
                Text("Downloads may run for hours", style = Look.title)
                Text("Android won't stop anydl to save battery. It only runs while something downloads.", Modifier.padding(vertical = 12.dp), c.muted)
                BigButton("OK") { leave {} }
                QuietButton("Change it in the phone's settings") {
                    leave { context.startActivity(Intent(android.provider.Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS)) }
                }
            }
        }
        else -> SignedIn(choosing, gone)
    }
}

/** Android asks the user; anydl can't allow it itself. */
@SuppressLint("BatteryLife") // Downloads that take hours are what this is for.
private fun allowBackground(context: Context) = context.startActivity(
    Intent(android.provider.Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:${context.packageName}")),
)

private fun clear(context: Context) {
    val done = Downloads.jobs.orEmpty().filter { it.state == "done" }
    if (done.isEmpty()) Downloads.say("The list is already empty") else Downloads.remove(context, done, files = false)
}

@Composable
private fun SignedIn(address: String, gone: () -> Unit) {
    val context = LocalContext.current
    val name = Sites.name(address)
    Sheet(gone) { leave ->
        Column(Modifier.padding(horizontal = 20.dp).padding(bottom = 12.dp)) {
            Text(name, style = Look.title)
            Text("anydl can download what you can see there. Open it to find a file, or share a link to anydl.", Modifier.padding(vertical = 12.dp), Look.colours.muted)
            BigButton("Open $name") { leave { BrowserActivity.open(context, Sites.of(address)?.let { "https://www.${it.host}/" } ?: address) } }
            QuietButton("Sign out", Look.colours.err) {
                Sites.signOut(address)
                Downloads.say("Signed out of $name")
                leave {}
            }
        }
    }
}

@Composable
private fun Address(gone: () -> Unit, open: (String) -> Unit) {
    val c = Look.colours
    var text by remember { mutableStateOf("") }
    Sheet(gone) { leave ->
        val go = {
            val typed = text.trim()
            if ('.' in typed || "://" in typed) leave { open(if ("://" in typed) typed else "https://$typed") }
        }
        Column(Modifier.padding(horizontal = 20.dp).padding(bottom = 12.dp).imePadding()) {
            Text("Sign in to another site", style = Look.title)
            Note("Its address, such as the page where you usually log in", Modifier.padding(top = 4.dp, bottom = 14.dp), 2)
            Box(Modifier.fillMaxWidth().background(c.sunk, Look.control).defaultMinSize(minHeight = 54.dp).padding(horizontal = 16.dp), Alignment.CenterStart) {
                if (text.isEmpty()) Text("example.edu", color = c.muted, style = Look.body.copy(fontSize = 16.sp))
                BasicTextField(
                    text, { text = it }, Modifier.fillMaxWidth().semantics { contentDescription = "Address" },
                    textStyle = Look.body.copy(color = c.text, fontSize = 16.sp), singleLine = true, cursorBrush = SolidColor(c.accent),
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, imeAction = ImeAction.Go),
                    keyboardActions = KeyboardActions(onGo = { go() }),
                )
            }
            Spacer(Modifier.height(14.dp))
            BigButton("Open it", '.' in text || "://" in text) { go() }
            QuietButton("Cancel") { leave {} }
        }
    }
}

@Composable
private fun Group(vararg rows: (@Composable () -> Unit)?) {
    val c = Look.colours
    Column(Modifier.clip(Look.card).background(c.card).border(1.dp, c.line, Look.card)) {
        rows.filterNotNull().forEachIndexed { i, row ->
            if (i > 0) HorizontalDivider(color = c.line)
            row()
        }
    }
}

@Composable
private fun Choice(title: String, about: String?, value: String, press: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().clickable(onClick = press).defaultMinSize(minHeight = 58.dp).padding(horizontal = 16.dp, vertical = 9.dp),
        Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Line(title)
            if (about != null) Note(about, lines = 3)
        }
        Text(value, color = Look.colours.accentInk, style = Look.strong.copy(fontSize = 14.sp))
    }
}

@Composable
private fun Toggle(title: String, about: String, on: Boolean, set: (Boolean) -> Unit) {
    val c = Look.colours
    Row(
        Modifier.fillMaxWidth().toggleable(on, role = Role.Switch, onValueChange = set).defaultMinSize(minHeight = 62.dp).padding(horizontal = 16.dp, vertical = 9.dp),
        Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Line(title)
            Note(about, lines = 3)
        }
        Switch(
            on, null,
            colors = SwitchDefaults.colors(
                checkedTrackColor = c.accent, checkedThumbColor = c.onAccent, checkedBorderColor = c.accent,
                uncheckedTrackColor = c.sunk, uncheckedThumbColor = c.muted, uncheckedBorderColor = c.muted,
            ),
        )
    }
}

@Composable
private fun Pick(title: String, options: List<Pair<Int, String>>, now: Int, gone: () -> Unit, set: (Int) -> Unit) {
    val c = Look.colours
    Sheet(gone) { leave ->
        Column(Modifier.padding(horizontal = 20.dp).padding(bottom = 20.dp)) {
            Text(title, Modifier.padding(bottom = 14.dp), style = Look.title)
            Group(
                *options.map { (value, name) ->
                    @Composable {
                        Row(
                            Modifier.fillMaxWidth().background(if (value == now) c.tint else Color.Transparent)
                                .selectable(value == now, role = Role.RadioButton) { leave { set(value) } }.height(54.dp).padding(horizontal = 16.dp),
                            Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
                        ) {
                            Tick(value == now)
                            Line(name)
                        }
                    }
                }.toTypedArray(),
            )
        }
    }
}
