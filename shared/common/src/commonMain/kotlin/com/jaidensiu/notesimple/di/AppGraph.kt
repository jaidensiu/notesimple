package com.jaidensiu.notesimple.di

import androidx.lifecycle.ViewModel
import com.jaidensiu.notesimple.core.Core
import dev.zacsweers.metro.AppScope
import dev.zacsweers.metro.ContributesBinding
import dev.zacsweers.metro.DependencyGraph
import dev.zacsweers.metro.Inject
import dev.zacsweers.metro.Provides
import dev.zacsweers.metro.SingleIn
import dev.zacsweers.metrox.viewmodel.ManualViewModelAssistedFactory
import dev.zacsweers.metrox.viewmodel.MetroViewModelFactory
import dev.zacsweers.metrox.viewmodel.ViewModelAssistedFactory
import dev.zacsweers.metrox.viewmodel.ViewModelGraph
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.IO
import kotlinx.coroutines.SupervisorJob
import kotlin.reflect.KClass

/** Provided by each app shell. */
interface AppPlatform {
    /** Directory holding the library (notebooks/, index.sqlite, ...). Must persist and be app-private. */
    val libraryRoot: String

    /** Absolute path of the PDFium shared library to load. */
    val pdfiumPath: String

    /** Scratch directory for exports and imports; may be wiped by the OS. */
    val cacheDir: String

    /** Shown in "opened on another device" warnings. */
    val deviceName: String

    /** Tile cache budget; scale with device memory. */
    val tileCacheBytes: Long
}

/** Work that must outlive a screen (closing a notebook after its ViewModel is cleared). */
class AppScopeHolder(val scope: CoroutineScope)

@DependencyGraph(AppScope::class)
interface AppGraph : ViewModelGraph {
    val core: Core

    @Provides
    @SingleIn(AppScope::class)
    fun provideIo(): CoroutineDispatcher = Dispatchers.IO

    @Provides
    @SingleIn(AppScope::class)
    fun provideCore(io: CoroutineDispatcher): Core = Core(io)

    @Provides
    @SingleIn(AppScope::class)
    fun provideAppScope(): AppScopeHolder = AppScopeHolder(CoroutineScope(SupervisorJob() + Dispatchers.Main))

    @DependencyGraph.Factory
    fun interface Factory {
        fun create(@Provides platform: AppPlatform): AppGraph
    }
}

@Inject
@SingleIn(AppScope::class)
@ContributesBinding(AppScope::class)
class AppViewModelFactory(
    override val viewModelProviders: Map<KClass<out ViewModel>, () -> ViewModel>,
    override val assistedFactoryProviders: Map<KClass<out ViewModel>, () -> ViewModelAssistedFactory>,
    override val manualAssistedFactoryProviders:
    Map<KClass<out ManualViewModelAssistedFactory>, () -> ManualViewModelAssistedFactory>,
) : MetroViewModelFactory()

/** Builds the graph here, where the Metro compiler plugin runs; app modules must not call createGraphFactory. */
fun createAppGraph(platform: AppPlatform): AppGraph =
    dev.zacsweers.metro.createGraphFactory<AppGraph.Factory>().create(platform)
