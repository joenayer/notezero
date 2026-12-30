package dev.notezero.android

import android.content.ContentResolver
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.provider.OpenableColumns
import android.webkit.WebView
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.IntentCompat
import androidx.lifecycle.lifecycleScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.ByteArrayOutputStream

/**
 * Slice 1 minimal Jetpack Compose shell for NoteZero Android.
 * Opens files strictly via Storage Access Framework (`content://`) on Dispatchers.IO
 * with Secret Shield enabled by default and zero network access.
 */
class MainActivity : ComponentActivity() {
    companion object {
        private const val MAX_SAF_READ_BYTES = 16 * 1024 * 1024 + 1
    }

    private var renderedHtml by mutableStateOf<String?>(null)
    private var statusMessage by mutableStateOf("Tap Open File or share any document to NoteZero.")

    private val openDocumentLauncher =
        registerForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
            if (uri != null) {
                openContentUri(uri)
            }
        }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (savedInstanceState == null) {
            handleIncomingIntent(intent)
        }
        setContent {
            MaterialTheme {
                Scaffold { innerPadding ->
                    val html = renderedHtml
                    if (html != null) {
                        AndroidView(
                            modifier = Modifier
                                .fillMaxSize()
                                .padding(innerPadding),
                            factory = { ctx ->
                                WebView(ctx).apply {
                                    ReaderWebViewConfig.applyHardenedOfflineSettings(this)
                                }
                            },
                            update = { webView ->
                                if (webView.tag != html) {
                                    webView.tag = html
                                    webView.loadDataWithBaseURL(
                                        null,
                                        html,
                                        "text/html",
                                        "UTF-8",
                                        null,
                                    )
                                }
                            },
                            onRelease = { webView ->
                                webView.stopLoading()
                                webView.destroy()
                            },
                        )
                    } else {
                        Column(
                            modifier = Modifier
                                .fillMaxSize()
                                .padding(innerPadding)
                                .padding(24.dp),
                            verticalArrangement = Arrangement.Center,
                            horizontalAlignment = Alignment.CenterHorizontally,
                        ) {
                            Text(text = statusMessage)
                            Button(
                                modifier = Modifier.padding(top = 16.dp),
                                onClick = { openDocumentLauncher.launch(arrayOf("*/*")) },
                            ) {
                                Text("Open File")
                            }
                        }
                    }
                }
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        handleIncomingIntent(intent)
    }

    private fun handleIncomingIntent(incoming: Intent?) {
        if (incoming == null) return
        when (incoming.action) {
            Intent.ACTION_VIEW -> incoming.data?.let { openContentUri(it) }
            Intent.ACTION_SEND -> {
                val streamUri =
                    IntentCompat.getParcelableExtra(incoming, Intent.EXTRA_STREAM, Uri::class.java)
                if (streamUri != null) {
                    openContentUri(streamUri)
                    return
                }
                val sharedText = incoming.getStringExtra(Intent.EXTRA_TEXT)
                if (!sharedText.isNullOrEmpty()) {
                    lifecycleScope.launch {
                        val cleanedText = withContext(Dispatchers.IO) {
                            runCatching {
                                val raw = NoteZeroBridge.cleanAiOutputJson(sharedText)
                                if (raw != null) JSONObject(raw).optString("text", sharedText) else sharedText
                            }.getOrDefault(sharedText)
                        }
                        renderBytesAsync(cleanedText.toByteArray(Charsets.UTF_8), "shared.md")
                    }
                }
            }
        }
    }

    private fun openContentUri(uri: Uri) {
        if (uri.scheme != ContentResolver.SCHEME_CONTENT) {
            renderedHtml = null
            statusMessage = "Only content:// Storage Access Framework URIs are supported."
            return
        }
        lifecycleScope.launch {
            val loaded = withContext(Dispatchers.IO) {
                runCatching {
                    val filename = resolveDisplayName(uri)
                    val bytes = readBoundedBytes(uri)
                    filename to bytes
                }
            }
            loaded.onFailure {
                renderedHtml = null
                statusMessage = "Unable to read selected file via Storage Access Framework."
            }.onSuccess { (filename, bytes) ->
                if (bytes == null) {
                    renderedHtml = null
                    statusMessage = "Unable to open input stream for selected file."
                } else if (bytes.size >= MAX_SAF_READ_BYTES) {
                    renderedHtml = null
                    statusMessage = "File exceeds 16 MiB instant-render ceiling."
                } else {
                    renderBytesAsync(bytes, filename)
                }
            }
        }
    }

    private fun renderBytesAsync(bytes: ByteArray, filename: String?) {
        lifecycleScope.launch {
            val parsed = withContext(Dispatchers.IO) {
                runCatching {
                    val raw = NoteZeroBridge.openAndRenderJson(bytes, filename, "light", true)
                        ?: return@runCatching null
                    JSONObject(raw)
                }.getOrNull()
            }
            if (parsed == null) {
                renderedHtml = null
                statusMessage = "Unable to parse native renderer response."
            } else if (parsed.optBoolean("ok", false)) {
                renderedHtml = parsed.optString("html")
                statusMessage = "${filename ?: "Untitled"} (${parsed.optString("format", "TXT")})"
            } else {
                renderedHtml = null
                statusMessage = parsed.optString("error", "Unable to render document.")
            }
        }
    }

    private fun resolveDisplayName(uri: Uri): String? =
        runCatching {
            contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
                if (c.moveToFirst()) {
                    val idx = c.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                    if (idx >= 0) return@runCatching c.getString(idx)
                }
            }
            uri.lastPathSegment
        }.getOrNull()

    private fun readBoundedBytes(uri: Uri): ByteArray? =
        contentResolver.openInputStream(uri)?.use { stream ->
            val out = ByteArrayOutputStream()
            val buf = ByteArray(16 * 1024)
            var total = 0
            while (total < MAX_SAF_READ_BYTES) {
                val n = stream.read(buf, 0, minOf(buf.size, MAX_SAF_READ_BYTES - total))
                if (n <= 0) break
                out.write(buf, 0, n)
                total += n
            }
            out.toByteArray()
        }
}
