package io.github.udlhs.anydl

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.WindowInsets
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.FrameLayout

/** What anydl is made of. The pages are inside the app (mobile/android/licenses). */
class LicencesActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val pages = WebView(this)
        pages.webViewClient = object : WebViewClient() {
            override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                if (request.url.scheme == "file") return false
                runCatching { startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(request.url.toString()))) }
                return true
            }
        }
        val frame = FrameLayout(this)
        frame.setBackgroundColor(getColor(android.R.color.white))
        frame.addView(pages, MATCH_PARENT, MATCH_PARENT)
        frame.setOnApplyWindowInsetsListener { v: View, insets ->
            val bars = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
            v.setPadding(bars.left, bars.top, bars.right, bars.bottom)
            insets
        }
        setContentView(frame)
        window.insetsController?.setSystemBarsAppearance(LIGHT, LIGHT)
        pages.loadUrl("file:///android_asset/index.html")
    }

    private companion object {
        const val LIGHT = android.view.WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
    }
}
