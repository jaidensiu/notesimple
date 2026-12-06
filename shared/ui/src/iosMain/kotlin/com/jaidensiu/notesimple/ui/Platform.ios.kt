package com.jaidensiu.notesimple.ui

import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.mandatorySystemGestures
import androidx.compose.foundation.layout.only
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.viewinterop.UIKitInteropInteractionMode
import androidx.compose.ui.viewinterop.UIKitInteropProperties
import androidx.compose.ui.viewinterop.UIKitView
import com.jaidensiu.notesimple.canvas.CanvasEngine
import platform.CoreGraphics.CGRectMake
import platform.Foundation.NSURL
import platform.UIKit.UIActivityViewController
import platform.UIKit.UIApplication
import platform.UIKit.UIDocumentPickerDelegateProtocol
import platform.UIKit.UIDocumentPickerViewController
import platform.UIKit.UIViewController
import platform.UIKit.UIWindow
import platform.UIKit.UIWindowScene
import platform.UIKit.popoverPresentationController
import platform.UniformTypeIdentifiers.UTTypePDF
import platform.darwin.NSObject

@Composable
actual fun CanvasView(engine: CanvasEngine, modifier: Modifier) {
    UIKitView(
        factory = { InkCanvasUIView(engine) },
        modifier = modifier,
        onRelease = { it.dispose() },
        // touches go straight to the canvas: no cooperative delay, Compose never scrolls it
        properties = UIKitInteropProperties(
            interactionMode = UIKitInteropInteractionMode.NonCooperative,
            isNativeAccessibilityEnabled = false,
        ),
    )
}

internal actual val LibraryBottomGestureInsets: WindowInsets
    @Composable get() = WindowInsets.mandatorySystemGestures.only(WindowInsetsSides.Bottom)

internal fun topViewController(): UIViewController? {
    val window = UIApplication.sharedApplication.connectedScenes
        .mapNotNull { (it as? UIWindowScene)?.windows }
        .flatten()
        .filterIsInstance<UIWindow>()
        .firstOrNull { it.isKeyWindow() }
    var vc = window?.rootViewController
    while (vc?.presentedViewController != null) vc = vc.presentedViewController
    return vc
}

private class PickerDelegate(val onPicked: (List<PickedFile>) -> Unit) :
    NSObject(),
    UIDocumentPickerDelegateProtocol {
    override fun documentPicker(controller: UIDocumentPickerViewController, didPickDocumentsAtURLs: List<*>) {
        // asCopy = true: these are private copies in our tmp/ Inbox, readable without security scopes
        onPicked(
            didPickDocumentsAtURLs.mapNotNull {
                (it as? NSURL)?.let { u ->
                    u.path?.let { p ->
                        PickedFile(
                            p,
                            u.lastPathComponent ?: "Document.pdf",
                        )
                    }
                }
            },
        )
    }
}

@Composable
actual fun rememberPdfPicker(onPicked: (List<PickedFile>) -> Unit, onError: (String) -> Unit): () -> Unit {
    val holder = remember { arrayOfNulls<PickerDelegate>(1) }
    return remember {
        {
            val vc = topViewController()
            if (vc == null) {
                onError("Couldn't open the file picker")
            } else {
                val picker = UIDocumentPickerViewController(forOpeningContentTypes = listOf(UTTypePDF), asCopy = true)
                picker.allowsMultipleSelection = true
                val d = PickerDelegate(onPicked)
                holder[0] = d // the picker holds its delegate weakly
                picker.delegate = d
                vc.presentViewController(picker, animated = true, completion = null)
            }
        }
    }
}

@Composable
actual fun rememberFileSharer(): (path: String, mime: String) -> Unit = remember {
    { path, _ ->
        val vc = topViewController()
        if (vc != null) {
            val sheet =
                UIActivityViewController(
                    activityItems = listOf(NSURL.fileURLWithPath(path)),
                    applicationActivities = null,
                )
            // iPad presents share sheets as popovers and crashes without an anchor
            sheet.popoverPresentationController?.let { pop ->
                pop.sourceView = vc.view
                pop.sourceRect = CGRectMake(0.0, 0.0, 1.0, 1.0)
            }
            vc.presentViewController(sheet, animated = true, completion = null)
        }
    }
}

@Composable
actual fun PlatformBackHandler(enabled: Boolean, onBack: () -> Unit) {
    // iOS navigates with the toolbar back button
}
