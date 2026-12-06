package com.jaidensiu.notesimple.ui

import androidx.compose.ui.window.ComposeUIViewController
import com.jaidensiu.notesimple.di.AppGraph
import com.jaidensiu.notesimple.di.AppPlatform
import com.jaidensiu.notesimple.di.createAppGraph
import platform.Foundation.NSApplicationSupportDirectory
import platform.Foundation.NSBundle
import platform.Foundation.NSCachesDirectory
import platform.Foundation.NSFileManager
import platform.Foundation.NSProcessInfo
import platform.Foundation.NSSearchPathForDirectoriesInDomains
import platform.Foundation.NSUserDomainMask
import platform.UIKit.UIDevice
import platform.UIKit.UIViewController

private object IosPlatform : AppPlatform {
    private fun dir(kind: platform.Foundation.NSSearchPathDirectory) =
        NSSearchPathForDirectoriesInDomains(kind, NSUserDomainMask, true).first() as String

    override val libraryRoot = dir(NSApplicationSupportDirectory) + "/library"
    override val pdfiumPath = (NSBundle.mainBundle.privateFrameworksPath ?: "") + "/pdfium.framework/pdfium"
    override val cacheDir = dir(NSCachesDirectory)
    override val deviceName: String = UIDevice.currentDevice.name
    override val tileCacheBytes = if (NSProcessInfo.processInfo.physicalMemory >
        (4uL shl 30)
    ) {
        160L shl 20
    } else {
        96L shl 20
    }
}

private val graph: AppGraph by lazy {
    NSFileManager.defaultManager.createDirectoryAtPath(IosPlatform.libraryRoot, true, null, null)
    createAppGraph(IosPlatform)
}

/** Entry point for the SwiftUI shell. */
fun mainViewController(): UIViewController = ComposeUIViewController { App(graph) }
