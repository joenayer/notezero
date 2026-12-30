package dev.notezero.android

/**
 * JNI bridge to `crates/notezero-android-ffi` (`libnotezero_android.so`).
 * All parsing, Secret Shield masking, HTML rendering, and PDF 1.4 export execute
 * 100% offline in NoteZero's shared zero-crate, zero-unsafe Rust `src/core/`.
 */
object NoteZeroBridge {
    init {
        System.loadLibrary("notezero_android")
    }

    external fun openAndRenderJson(
        bytes: ByteArray,
        filename: String?,
        theme: String,
        maskSecrets: Boolean,
    ): String?

    external fun exportPdfBytes(
        bytes: ByteArray,
        filename: String?,
        maskSecrets: Boolean,
    ): ByteArray?

    external fun cleanAiOutputJson(input: String): String?

    external fun formatJsonPrettyJson(input: String): String?
}
