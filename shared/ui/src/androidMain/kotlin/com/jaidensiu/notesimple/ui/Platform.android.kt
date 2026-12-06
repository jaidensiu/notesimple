package com.jaidensiu.notesimple.ui

import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import android.widget.Toast
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.FileProvider
import com.jaidensiu.notesimple.canvas.CanvasEngine
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File

@Composable
actual fun CanvasView(engine: CanvasEngine, modifier: Modifier) {
    AndroidView(factory = { inkCanvas(it, engine) }, modifier = modifier, update = { })
}

internal actual val LibraryBottomGestureInsets: WindowInsets
    @Composable get() = WindowInsets()

@Composable
actual fun rememberPdfPicker(onPicked: (List<PickedFile>) -> Unit, onError: (String) -> Unit): () -> Unit {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val launcher =
        rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris: List<Uri> ->
            if (uris.isEmpty()) return@rememberLauncherForActivityResult
            scope.launch {
                // the core needs a real file path: copy each document into our cache (removed after import)
                val files = withContext(Dispatchers.IO) {
                    uris.mapNotNull { uri ->
                        runCatching {
                            val name =
                                context.contentResolver.query(
                                    uri,
                                    arrayOf(OpenableColumns.DISPLAY_NAME),
                                    null,
                                    null,
                                    null,
                                )?.use { c ->
                                    if (c.moveToFirst()) c.getString(0) else null
                                } ?: "Document.pdf"
                            val dir = File(context.cacheDir, "import").apply { mkdirs() }
                            val out = File(dir, "${System.nanoTime()}.pdf")
                            context.contentResolver.openInputStream(uri)?.use { input ->
                                out.outputStream().use { input.copyTo(it) }
                            }
                                ?: error("can't read $name")
                            PickedFile(out.absolutePath, name)
                        }.onFailure { e ->
                            withContext(Dispatchers.Main) { onError("Couldn't read the file: ${e.message}") }
                        }.getOrNull()
                    }
                }
                onPicked(files)
            }
        }
    return remember(launcher) { { launcher.launch(arrayOf("application/pdf")) } }
}

@Composable
actual fun rememberFileSharer(): (path: String, mime: String) -> Unit {
    val context = LocalContext.current
    return remember(context) {
        { path, mime ->
            val uri = FileProvider.getUriForFile(context, "${context.packageName}.files", File(path))
            val send = Intent(Intent.ACTION_SEND).apply {
                type = mime
                putExtra(Intent.EXTRA_STREAM, uri)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            try {
                context.startActivity(Intent.createChooser(send, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            } catch (_: ActivityNotFoundException) {
                Toast.makeText(context, "No app available to share with", Toast.LENGTH_LONG).show()
            }
        }
    }
}

@Composable
actual fun PlatformBackHandler(enabled: Boolean, onBack: () -> Unit) = BackHandler(enabled, onBack)
