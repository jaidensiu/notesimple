package com.jaidensiu.supernotes

import android.app.ActivityManager
import android.app.Application
import android.os.Build
import com.jaidensiu.supernotes.di.AppGraph
import com.jaidensiu.supernotes.di.AppPlatform
import com.jaidensiu.supernotes.di.createAppGraph
import java.io.File

class SupernotesApp : Application() {
    lateinit var graph: AppGraph
        private set

    override fun onCreate() {
        super.onCreate()
        // picker copies from a previous run; the library already holds its own copy of anything imported
        File(cacheDir, "import").deleteRecursively()
        File(cacheDir, "export").deleteRecursively()
        val am = getSystemService(ActivityManager::class.java)
        val platform = object : AppPlatform {
            override val libraryRoot = File(filesDir, "library").absolutePath
            // loaded by soname: libs stay uncompressed inside the APK, so there may be no file on disk
            override val pdfiumPath = "libpdfium.so"
            override val cacheDir = this@SupernotesApp.cacheDir.absolutePath
            override val deviceName = "${Build.MANUFACTURER} ${Build.MODEL}"
            override val tileCacheBytes = if (am.isLowRamDevice) 48L shl 20 else 128L shl 20
        }
        graph = createAppGraph(platform)
    }
}
