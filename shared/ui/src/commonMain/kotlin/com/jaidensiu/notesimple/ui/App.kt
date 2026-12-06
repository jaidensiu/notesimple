package com.jaidensiu.notesimple.ui

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.unit.IntOffset
import androidx.lifecycle.ViewModelStore
import androidx.lifecycle.ViewModelStoreOwner
import androidx.lifecycle.viewmodel.compose.LocalViewModelStoreOwner
import com.jaidensiu.notesimple.di.AppGraph
import com.jaidensiu.notesimple.library.LibraryViewModel
import dev.zacsweers.metrox.viewmodel.LocalMetroViewModelFactory
import dev.zacsweers.metrox.viewmodel.metroViewModel

@Composable
fun App(graph: AppGraph) {
    NotesimpleTheme {
        CompositionLocalProvider(LocalMetroViewModelFactory provides graph.metroViewModelFactory) {
            val library: LibraryViewModel = metroViewModel()
            var openId by rememberSaveable { mutableStateOf<String?>(null) }
            val id = openId
            val saved = rememberSaveableStateHolder()
            PlatformBackHandler(enabled = id != null) { openId = null }
            // Push / pop like a native navigation stack: the notebook slides in over the library, which drifts a
            // little to the left (parallax). Only slides on the notebook side: native canvas views follow position,
            // but not alpha, on every platform.
            AnimatedContent(
                targetState = id,
                contentKey = { it == null },
                transitionSpec = {
                    val push = targetState != null
                    val slide = spring<IntOffset>(dampingRatio = Spring.DampingRatioNoBouncy, stiffness = 420f)
                    val fade = tween<Float>(260)
                    val transform = if (push) {
                        slideInHorizontally(slide) { it } togetherWith
                            (slideOutHorizontally(slide) { -it / 4 } + fadeOut(fade, targetAlpha = 0.6f))
                    } else {
                        (slideInHorizontally(slide) { -it / 4 } + fadeIn(fade, initialAlpha = 0.6f)) togetherWith
                            slideOutHorizontally(slide) { it }
                    }
                    // the notebook stays on top both ways
                    transform.apply { targetContentZIndex = if (push) 1f else -1f }
                },
                label = "navigation",
            ) { shown ->
                // Library lives for the whole app; each open notebook gets its own store, cleared when it closes.
                if (shown == null) {
                    saved.SaveableStateProvider("library") {
                        LibraryScreen(vm = library, onOpen = {
                            if (it !in
                                library.state.value.savingNotebooks
                            ) {
                                openId = it
                            }
                        })
                    }
                } else {
                    ScopedViewModels(shown) {
                        NotebookScreen(
                            notebookId = shown,
                            onBack = { if (openId == shown) openId = null },
                            onSaving = { save -> library.notebookSaving(shown, save) },
                        )
                    }
                }
            }
        }
    }
}

/** Gives [content] a ViewModelStore that is cleared when [key] leaves composition (closing the notebook). */
@Composable
private fun ScopedViewModels(key: String, content: @Composable () -> Unit) {
    val owner = remember(key) {
        object : ViewModelStoreOwner {
            override val viewModelStore = ViewModelStore()
        }
    }
    DisposableEffect(owner) { onDispose { owner.viewModelStore.clear() } }
    CompositionLocalProvider(LocalViewModelStoreOwner provides owner) { content() }
}
