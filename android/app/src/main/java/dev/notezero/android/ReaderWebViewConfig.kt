package dev.notezero.android

import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import java.io.ByteArrayInputStream

/**
 * Hardened offline WebView configuration for rendering `core::reader_html` output.
 * Zero JavaScript, zero file/content URI access, zero network loads, and navigation locked down.
 */
object ReaderWebViewConfig {
    fun applyHardenedOfflineSettings(webView: WebView) {
        val settings: WebSettings = webView.settings
        settings.javaScriptEnabled = false
        settings.allowFileAccess = false
        settings.allowContentAccess = false
        settings.blockNetworkLoads = true
        settings.blockNetworkImage = true
        settings.domStorageEnabled = false
        settings.builtInZoomControls = true
        settings.displayZoomControls = false
        settings.loadWithOverviewMode = true
        settings.useWideViewPort = true

        webView.webViewClient = object : WebViewClient() {
            override fun shouldOverrideUrlLoading(
                view: WebView,
                request: WebResourceRequest,
            ): Boolean {
                val url = request.url
                // Permit only in-document #anchor jumps on about:blank; block all external/URI loads.
                return !(url.scheme == "about" && !url.fragment.isNullOrEmpty())
            }

            override fun shouldInterceptRequest(
                view: WebView,
                request: WebResourceRequest,
            ): WebResourceResponse = WebResourceResponse(
                "text/plain",
                "UTF-8",
                ByteArrayInputStream(ByteArray(0)),
            )
        }
    }
}
