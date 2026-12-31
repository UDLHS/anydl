package io.github.udlhs.anydl

import android.content.Context
import android.content.SharedPreferences
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.mutableStateOf
import kotlin.properties.ReadWriteProperty
import kotlin.reflect.KProperty

/** The user's choices. Screens that read them update by themselves. */
object Settings {
    private lateinit var saved: SharedPreferences

    fun load(context: Context) {
        saved = context.getSharedPreferences("settings", Context.MODE_PRIVATE)
    }

    /** Lines of the usual quality; -1 is sound only. */
    var quality by Kept("quality", 1080, SharedPreferences::getInt, SharedPreferences.Editor::putInt)
    var onlyWifi by Kept("only_wifi", false, SharedPreferences::getBoolean, SharedPreferences.Editor::putBoolean)
    var connections by Kept("connections", 16, SharedPreferences::getInt, SharedPreferences.Editor::putInt)
    var atOnce by Kept("at_once", 3, SharedPreferences::getInt, SharedPreferences.Editor::putInt)
    /** Thousands of bytes per second, 0 = no limit. */
    var speedLimit by Kept("speed_limit", 0, SharedPreferences::getInt, SharedPreferences.Editor::putInt)
    /** Play inside anydl, not in the phone's own player. */
    var playHere by Kept("play_here", true, SharedPreferences::getBoolean, SharedPreferences.Editor::putBoolean)
    /** One of UiModeManager.MODE_NIGHT_…; Android itself remembers and applies it. */
    var look by Kept("look", 0, SharedPreferences::getInt, SharedPreferences.Editor::putInt)
    /** Addresses with a sign-in, one per line. */
    var sites by Kept("sites", "", { key, normal -> getString(key, normal)!! }, SharedPreferences.Editor::putString)
    var offerCopied by Kept("offer_copied", true, SharedPreferences::getBoolean, SharedPreferences.Editor::putBoolean)
    var tellWhenDone by Kept("tell_when_done", true, SharedPreferences::getBoolean, SharedPreferences.Editor::putBoolean)
    var askedToNotify by Kept("asked_to_notify", false, SharedPreferences::getBoolean, SharedPreferences.Editor::putBoolean)
    /** When yt-dlp was last checked for updates. */
    var checked by Kept("checked", 0L, SharedPreferences::getLong, SharedPreferences.Editor::putLong)
    var selfUpdate by Kept("self_update", true, SharedPreferences::getBoolean, SharedPreferences.Editor::putBoolean)
    /** When a newer anydl was last looked for. */
    var checkedSelf by Kept("checked_self", 0L, SharedPreferences::getLong, SharedPreferences.Editor::putLong)
    /** The newest version found, empty when it is this one. */
    var newestSelf by Kept("newest_self", "", { key, normal -> getString(key, normal)!! }, SharedPreferences.Editor::putString)
    /** Android asked the user although anydl may install its updates. */
    var asksToUpdate by Kept("asks_to_update", false, SharedPreferences::getBoolean, SharedPreferences.Editor::putBoolean)
    /** The user pressed Update now, so tell them when it is done. */
    var tellUpdated by Kept("tell_updated", false, SharedPreferences::getBoolean, SharedPreferences.Editor::putBoolean)
    /** The copied link that was used or dismissed, by the time it was copied. */
    var seenCopy by Kept("seen_copy", 0L, SharedPreferences::getLong, SharedPreferences.Editor::putLong)

    fun tellEngine() {
        Engine.ask("connections", "count" to connections)
        Engine.ask("at_once", "count" to atOnce)
        Engine.ask("speed_limit", "bytes" to speedLimit * 1000L)
    }

    private class Kept<T : Any>(
        val key: String,
        val normal: T,
        val read: SharedPreferences.(String, T) -> T,
        val write: SharedPreferences.Editor.(String, T) -> SharedPreferences.Editor,
    ) : ReadWriteProperty<Settings, T> {
        private var state: MutableState<T>? = null

        private fun state() = state ?: mutableStateOf(saved.read(key, normal)).also { state = it }

        override fun getValue(thisRef: Settings, property: KProperty<*>) = state().value

        override fun setValue(thisRef: Settings, property: KProperty<*>, value: T) {
            state().value = value
            saved.edit().write(key, value).apply()
        }
    }
}
