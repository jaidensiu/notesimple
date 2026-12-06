package com.jaidensiu.notesimple.ui

import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import com.jaidensiu.notesimple.canvas.CanvasEngine

/** The native ink surface (Android View / UIKit UIView) hosting [engine]. */
@Composable
expect fun CanvasView(engine: CanvasEngine, modifier: Modifier = Modifier)

internal expect val LibraryBottomGestureInsets: WindowInsets
    @Composable get

/** A picked file, already copied to a readable local path. */
data class PickedFile(val path: String, val name: String)

/** Returns a launcher for the system PDF picker. [onPicked] runs on the main thread. */
@Composable
expect fun rememberPdfPicker(onPicked: (List<PickedFile>) -> Unit, onError: (String) -> Unit): () -> Unit

/** Returns a function that opens the system share sheet for a local file. */
@Composable
expect fun rememberFileSharer(): (path: String, mime: String) -> Unit

/** System back (Android). No-op where the platform has no back gesture for this screen. */
@Composable
expect fun PlatformBackHandler(enabled: Boolean, onBack: () -> Unit)
