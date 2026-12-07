package com.jaidensiu.notesimple.di

import com.jaidensiu.notesimple.core.Core
import com.jaidensiu.notesimple.core.CoreMethod
import com.jaidensiu.notesimple.core.InitInfo
import dev.zacsweers.metro.AppScope
import dev.zacsweers.metro.Inject
import dev.zacsweers.metro.SingleIn
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.serialization.json.put

/** Initializes the core once (library root, PDFium). A failure is retried on the next call, never cached. */
@Inject
@SingleIn(AppScope::class)
class CoreStartup(private val core: Core, private val platform: AppPlatform) {
    private val mutex = Mutex()
    private var info: InitInfo? = null

    suspend fun ready(): InitInfo = mutex.withLock {
        info ?: core.call<InitInfo>(CoreMethod.Init) {
            put("root", platform.libraryRoot)
            put("pdfium", platform.pdfiumPath)
            put("device", platform.deviceName)
        }.also { info = it }
    }
}
