package io.github.udlhs.anydl

import android.net.Uri
import android.webkit.CookieManager
import android.webkit.WebStorage
import androidx.webkit.CookieManagerCompat
import androidx.webkit.WebViewFeature
import java.text.SimpleDateFormat
import java.util.Locale

/**
 * Sites the user signed in to. The passwords never reach anydl, and Android's
 * own web view keeps the sessions; only their addresses are saved here.
 */
object Sites {
    /** [cookie]: only there while signed in. */
    data class Site(val name: String, val host: String, val login: String, val cookie: String)

    val known = listOf(
        Site("Facebook", "facebook.com", "https://m.facebook.com/login/", "c_user"),
        Site("Instagram", "instagram.com", "https://www.instagram.com/accounts/login/", "sessionid"),
        Site("X", "x.com", "https://x.com/i/flow/login", "auth_token"),
        Site("TikTok", "tiktok.com", "https://www.tiktok.com/login", "sessionid"),
    )

    /** What the lookup gets: every sign-in as a cookies.txt. */
    @Volatile var text = ""
        private set

    private val jar get() = CookieManager.getInstance()

    fun host(link: String) = Uri.parse(link).host.orEmpty().lowercase().removePrefix("www.").removePrefix("m.")

    fun of(link: String) = host(link).let { host -> known.find { host == it.host || host.endsWith("." + it.host) } }

    fun name(link: String) = of(link)?.name ?: host(link)

    /** One address per site. */
    private val saved get() = Settings.sites.split('\n').filter { it.isNotEmpty() }

    val others get() = saved.filter { of(it) == null }

    fun has(site: Site) = saved.any { of(it) == site }

    /** The site's own sign, so nobody has to say when they are done. */
    fun signedIn(link: String) = of(link)?.let { site -> cookies(link).any { it.startsWith(site.cookie + "=") } } == true

    /** Uses the sign-in of this address from now on. False if there is none. */
    fun remember(link: String): Boolean {
        if (cookies(link).isEmpty()) return false
        val address = Uri.parse(link).buildUpon().clearQuery().fragment(null).build().toString()
        Settings.sites = (saved.filter { host(it) != host(link) } + address).joinToString("\n")
        jar.flush()
        tell()
        return true
    }

    fun signOut(link: String) {
        for (address in saved.filter { it == link || of(it) != null && of(it) == of(link) }) {
            for (cookie in cookies(address)) {
                // Only the same place clears it. "domain=" without a dot in front is
                // a cookie of one address, and naming it would make another cookie.
                val scope = cookie.split(';').drop(1).map { it.trim() }.filter { part ->
                    part.lowercase().let { it.startsWith("domain=.") || it.startsWith("path=") || it == "secure" || it == "partitioned" }
                }
                jar.setCookie(address, (listOf(cookie.substringBefore('=') + "=", "Max-Age=0") + scope).joinToString("; "))
            }
            Uri.parse(address).let { WebStorage.getInstance().deleteOrigin("${it.scheme}://${it.authority}") }
        }
        Settings.sites = saved.filter { host(it) != host(link) && (of(it) == null || of(it) != of(link)) }.joinToString("\n")
        // Sign-ins also leave traces at other addresses, such as a login page.
        if (saved.isEmpty()) jar.removeAllCookies(null)
        jar.flush()
        tell()
    }

    /** The cookies an address would get, as lines of a cookies.txt. */
    fun lines(link: String) = cookies(link).mapNotNull { line(it, Uri.parse(link).host.orEmpty()) }.joinToString("\n")

    /** Hands the sign-ins to the engine. */
    fun tell() {
        text = saved.flatMap { address -> cookies(address).mapNotNull { line(it, host = Uri.parse(address).host.orEmpty()) } }.distinct().joinToString("\n")
        Engine.ask("cookies", "text" to text)
    }

    /** Each like a Set-Cookie header, so it keeps the site it belongs to. */
    private fun cookies(link: String): List<String> = if (WebViewFeature.isFeatureSupported(WebViewFeature.GET_COOKIE_INFO)) {
        CookieManagerCompat.getCookieInfo(jar, link)
    } else {
        jar.getCookie(link)?.split("; ").orEmpty()
    }

    /** One line of a cookies.txt. */
    private fun line(cookie: String, host: String): String? {
        val parts = cookie.split(';').map { it.trim() }
        val name = parts[0].substringBefore('=')
        val value = parts[0].substringAfter('=', "")
        val about = parts.drop(1).associate { it.substringBefore('=').lowercase() to it.substringAfter('=', "") }
        if (name.isEmpty() || (name + value).any { it.isISOControl() }) return null
        val domain = about["domain"].orEmpty()
        val ends = about["expires"]?.let { runCatching { SimpleDateFormat("EEE, dd MMM yyyy HH:mm:ss zzz", Locale.US).parse(it)!!.time / 1000 }.getOrNull() } ?: 0
        return listOf(
            domain.ifEmpty { host }, if (domain.startsWith('.')) "TRUE" else "FALSE", about["path"]?.ifEmpty { "/" } ?: "/",
            if ("secure" in about) "TRUE" else "FALSE", ends, name, value,
        ).joinToString("\t")
    }
}
